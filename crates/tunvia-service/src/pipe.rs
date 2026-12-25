// SPDX-License-Identifier: GPL-3.0-or-later
//! The named pipe (SPEC 7, rules 3 to 5).
use crate::supervisor::{Command, Handle};
use crate::win::{self, Descriptor};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::{broadcast, mpsc, Semaphore};
use tokio::time::timeout;
use tunvia_core::ipc::{body_len, decode_request, encode, Event, Request, PROTOCOL};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CLIENTS: usize = 8;

/// SYSTEM has full access. The interactive user may read and write but not create another
/// instance of the pipe (0x12019F without FILE_CREATE_PIPE_INSTANCE). Network logons are refused.
const PIPE_SDDL: &str = "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;0x12019b;;;IU)";

pub struct Config {
    pub name: String,
    /// Only these programs may connect.
    pub clients: Vec<PathBuf>,
    pub sddl: String,
}

impl Config {
    pub fn installed() -> io::Result<Self> {
        let dir = win::install_dir()?;
        let mut clients = vec![dir.join("tunvia.exe")];
        if cfg!(feature = "test-client") {
            clients.push(dir.join("tunvia-testclient.exe"));
        }
        Ok(Self { name: tunvia_core::ipc::PIPE_NAME.into(), clients, sddl: PIPE_SDDL.into() })
    }
}

fn instance(config: &Config, first: bool) -> io::Result<NamedPipeServer> {
    let descriptor = Descriptor::from_sddl(&config.sddl)?;
    let mut attributes = descriptor.attributes();
    let mut options = ServerOptions::new();
    options.first_pipe_instance(first).reject_remote_clients(true);
    // SAFETY: the attributes and the descriptor outlive this call.
    unsafe { options.create_with_security_attributes_raw(&config.name, (&raw mut attributes).cast()) }
}

/// Fails at once when another process already owns the name.
pub async fn serve(config: Config, handle: Handle) -> io::Result<()> {
    let mut server = instance(&config, true)?;
    let slots = Arc::new(Semaphore::new(MAX_CLIENTS));
    loop {
        server.connect().await?;
        let next = instance(&config, false)?;
        let client = std::mem::replace(&mut server, next);
        if !allowed(&config, &client) {
            handle.log("refused a program that is not Tunvia");
            continue;
        }
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
        let handle = handle.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let _ = talk(client, handle).await;
        });
    }
}

fn allowed(config: &Config, pipe: &NamedPipeServer) -> bool {
    let mut pid = 0;
    // SAFETY: the pipe handle is open and `pid` is a valid output.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle() as HANDLE, &mut pid) } == 0 {
        return false;
    }
    win::process_path(pid).is_ok_and(|p| config.clients.iter().any(|c| win::same_path(c, &p)))
}

async fn read_request(pipe: &mut (impl AsyncReadExt + Unpin)) -> io::Result<Request> {
    let mut header = [0u8; 4];
    // Waiting for the next message has no limit. Once one has started, it must finish quickly.
    pipe.read_exact(&mut header[..1]).await?;
    let rest = async {
        pipe.read_exact(&mut header[1..]).await?;
        let len = body_len(header).map_err(|e| io::Error::other(format!("{e:?}")))?;
        let mut body = vec![0u8; len];
        pipe.read_exact(&mut body).await?;
        decode_request(&body).map_err(|e| io::Error::other(format!("{e:?}")))
    };
    timeout(READ_TIMEOUT, rest).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

async fn write_event(pipe: &mut (impl AsyncWriteExt + Unpin), event: &Event) -> io::Result<()> {
    let bytes = encode(event).map_err(|e| io::Error::other(format!("{e:?}")))?;
    timeout(READ_TIMEOUT, pipe.write_all(&bytes)).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

/// Any invalid message ends the conversation.
async fn talk(pipe: NamedPipeServer, handle: Handle) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(pipe);
    let hello = timeout(READ_TIMEOUT, read_request(&mut reader)).await.map_err(|_| io::ErrorKind::TimedOut)??;
    let Request::Hello { protocol } = hello else { return Err(io::ErrorKind::InvalidData.into()) };
    write_event(&mut writer, &Event::Hello { protocol: PROTOCOL }).await?;
    if protocol != PROTOCOL {
        return Ok(());
    }
    let (first, mut events) = handle.subscribe();
    let (own_tx, mut own_rx) = mpsc::unbounded_channel::<Event>();

    let sending = async {
        for event in &first {
            write_event(&mut writer, event).await?;
        }
        loop {
            let event = tokio::select! {
                Some(e) = own_rx.recv() => e,
                e = events.recv() => match e {
                    Ok(e) => e,
                    // A slow client missed something, so it gets the current state again.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        for event in &handle.subscribe().0 {
                            write_event(&mut writer, event).await?;
                        }
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Ok::<(), io::Error>(()),
                },
            };
            write_event(&mut writer, &event).await?;
        }
    };
    let receiving = async {
        loop {
            match read_request(&mut reader).await {
                Ok(Request::Hello { .. }) => {}
                Ok(Request::Connect { nodes, selected, options }) => {
                    handle.send(Command::Connect { nodes, selected, options });
                }
                Ok(Request::Disconnect {}) => handle.send(Command::Disconnect),
                Ok(Request::Select { node_id }) => handle.send(Command::Select(node_id)),
                Ok(Request::TestLatency { nodes }) => handle.send(Command::TestLatency(nodes)),
                Ok(Request::TestNode { node }) => handle.send(Command::TestNode(node)),
                Ok(Request::Diagnostics {}) => {
                    let _ = own_tx.send(Event::Diagnostics { text: handle.diagnostics().await });
                }
                Err(e) => return Err::<(), io::Error>(e),
            }
        }
    };
    tokio::select! { r = sending => r, r = receiving => r }
}
