// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's end of the pipe. Reconnects for as long as the app runs.
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tunvia_core::ipc::{body_len, decode_event, encode, Event, Request, PIPE_NAME, PROTOCOL};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

pub enum Incoming {
    Connected,
    Event(Event),
    /// The helper is missing, stopped, not ours, or from another version.
    Missing,
}

/// Exactly the rights a normal user has on the pipe: read and write, but not "create instance".
const ACCESS: u32 = 0x0012_019B;

const DEV: bool = cfg!(feature = "dev-service");

fn open() -> io::Result<NamedPipeClient> {
    let name = if DEV { r"\\.\pipe\tunvia-ipc-dev" } else { PIPE_NAME };
    let file = std::fs::OpenOptions::new()
        .access_mode(ACCESS)
        // The server may see who we are but not act as us.
        .custom_flags(FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .open(name)?;
    let mut pid = 0;
    // SAFETY: the handle is open and `pid` is a valid output.
    let known = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid) } != 0;
    // SPEC 7, rule 4: another program could have created a pipe with this name.
    if !DEV && (!known || crate::os::service_pid() != Some(pid)) {
        return Err(io::Error::other("the pipe does not belong to our service"));
    }
    // SAFETY: a new overlapped pipe handle, whose ownership moves to tokio.
    unsafe { NamedPipeClient::from_raw_handle(file.into_raw_handle()) }
}

async fn read_event(pipe: &mut (impl AsyncReadExt + Unpin)) -> io::Result<Event> {
    let mut header = [0; 4];
    pipe.read_exact(&mut header).await?;
    let bad = |_| io::Error::from(io::ErrorKind::InvalidData);
    let mut body = vec![0; body_len(header).map_err(bad)?];
    pipe.read_exact(&mut body).await?;
    decode_event(&body).map_err(bad)
}

async fn talk(rx: &mut mpsc::UnboundedReceiver<Request>, each: &impl Fn(Incoming)) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(open()?);
    let bytes = |r: &Request| encode(r).map_err(|_| io::Error::from(io::ErrorKind::InvalidData));
    writer.write_all(&bytes(&Request::Hello { protocol: PROTOCOL })?).await?;
    match timeout(Duration::from_secs(5), read_event(&mut reader)).await {
        Ok(Ok(Event::Hello { protocol: PROTOCOL })) => {}
        _ => return Err(io::ErrorKind::InvalidData.into()),
    }
    // Requests made while there was no helper are out of date.
    while rx.try_recv().is_ok() {}
    each(Incoming::Connected);
    let receiving = async {
        loop {
            each(Incoming::Event(read_event(&mut reader).await?));
        }
    };
    let sending = async {
        while let Some(request) = rx.recv().await {
            writer.write_all(&bytes(&request)?).await?;
        }
        Ok(())
    };
    tokio::select! { r = receiving => r, r = sending => r }
}

pub async fn run(mut rx: mpsc::UnboundedReceiver<Request>, each: impl Fn(Incoming)) {
    let mut failures = 0u32;
    loop {
        let connected = AtomicBool::new(false);
        let _ = talk(&mut rx, &|i| {
            connected.store(true, Ordering::Relaxed);
            each(i);
        })
        .await;
        failures = if connected.load(Ordering::Relaxed) { 1 } else { failures + 1 };
        // Right after Windows starts, or during a restart, the helper needs a moment.
        if failures == 4 {
            each(Incoming::Missing);
        }
        sleep(Duration::from_millis(if failures < 4 { 700 } else { 2000 })).await;
    }
}
