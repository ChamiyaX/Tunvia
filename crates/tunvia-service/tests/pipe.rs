// SPDX-License-Identifier: GPL-3.0-or-later
//! SPEC 7, rules 1 and 3 to 5, against a real pipe owned by this test process.
#![cfg(windows)]
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tunvia_core::ipc::{body_len, decode_event, encode, Event, Request, State, MAX_MESSAGE, PROTOCOL};
use tunvia_service::cores::Env;
use tunvia_service::{pipe, supervisor, win};

fn setup(name: &str, clients: Vec<PathBuf>) -> (String, tokio::task::JoinHandle<std::io::Result<()>>) {
    let dir = std::env::temp_dir().join(format!("tunvia-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let env = Env {
        core_dir: dir.clone(),
        data_dir: dir,
        sing_box_sha256: String::new(),
        xray_sha256: String::new(),
        tun: false,
    };
    let name = format!(r"\\.\pipe\tunvia-test-{}-{name}", std::process::id());
    let installed = pipe::Config::installed().unwrap();
    let config = pipe::Config { name: name.clone(), clients, sddl: test_sddl(installed.sddl) };
    (name, tokio::spawn(pipe::serve(config, supervisor::start(env))))
}

/// The real rules allow SYSTEM to create instances. The test server is the current user, so
/// that one right is moved to the owner; what a client may do stays the same.
fn test_sddl(real: String) -> String {
    let me = win::owner_of(&std::env::current_exe().unwrap()).unwrap();
    format!("{real}(A;;0x12019f;;;{me})")
}

fn me() -> Vec<PathBuf> {
    vec![std::env::current_exe().unwrap()]
}

async fn open(name: &str) -> NamedPipeClient {
    for _ in 0..100 {
        if let Ok(p) = win::open_pipe(name) {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("cannot open the pipe: {:?}", win::open_pipe(name).err());
}

async fn read(p: &mut NamedPipeClient) -> Option<Event> {
    let mut header = [0; 4];
    p.read_exact(&mut header).await.ok()?;
    let mut body = vec![0; body_len(header).ok()?];
    p.read_exact(&mut body).await.ok()?;
    decode_event(&body).ok()
}

async fn hello(name: &str) -> NamedPipeClient {
    let mut p = open(name).await;
    p.write_all(&encode(&Request::Hello { protocol: PROTOCOL }).unwrap()).await.unwrap();
    assert_eq!(read(&mut p).await, Some(Event::Hello { protocol: PROTOCOL }));
    assert_eq!(read(&mut p).await, Some(Event::State { state: State::Off, attempt: 0 }));
    p
}

/// The service must close the pipe without doing anything.
async fn assert_closed(mut p: NamedPipeClient) {
    let closed = tokio::time::timeout(Duration::from_secs(7), read(&mut p)).await;
    assert_eq!(closed.expect("the service kept the pipe open"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn accepts_the_app_and_answers() {
    let (name, _server) = setup("ok", me());
    let mut p = hello(&name).await;
    p.write_all(&encode(&Request::Diagnostics {}).unwrap()).await.unwrap();
    assert!(matches!(read(&mut p).await, Some(Event::Diagnostics { text }) if text.contains("Tunvia service")));
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_other_programs() {
    let (name, _server) = setup("other", vec![PathBuf::from(r"C:\Program Files\Tunvia\tunvia.exe")]);
    let mut p = open(&name).await;
    let _ = p.write_all(&encode(&Request::Hello { protocol: PROTOCOL }).unwrap()).await;
    assert_closed(p).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_bad_messages() {
    let (name, _server) = setup("bad", me());
    let framed = |body: &str| [&(body.len() as u32).to_le_bytes(), body.as_bytes()].concat();
    for bytes in [
        framed(r#"{"type":"Disconnect","path":"C:\\evil.exe"}"#),
        framed(r#"{"type":"Run","command":"evil"}"#),
        framed("not json"),
        (MAX_MESSAGE as u32 + 1).to_le_bytes().to_vec(),
        vec![200, 0, 0, 0, b'{'], // never finished: ends after the read timeout
    ] {
        let mut p = hello(&name).await;
        p.write_all(&bytes).await.unwrap();
        assert_closed(p).await;
    }
    // A request before Hello, and an app with another protocol number.
    let mut p = open(&name).await;
    p.write_all(&encode(&Request::Disconnect {}).unwrap()).await.unwrap();
    assert_closed(p).await;
    let mut p = open(&name).await;
    p.write_all(&encode(&Request::Hello { protocol: PROTOCOL + 1 }).unwrap()).await.unwrap();
    assert_eq!(read(&mut p).await, Some(Event::Hello { protocol: PROTOCOL }));
    assert_closed(p).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_name_that_is_taken() {
    let (name, _server) = setup("taken", me());
    drop(open(&name).await);
    let config = pipe::Config { name, clients: me(), sddl: test_sddl(pipe::Config::installed().unwrap().sddl) };
    let env = Env {
        core_dir: "x".into(),
        data_dir: "x".into(),
        sing_box_sha256: String::new(),
        xray_sha256: String::new(),
        tun: false,
    };
    let second = tokio::time::timeout(Duration::from_secs(2), pipe::serve(config, supervisor::start(env))).await;
    assert!(second.expect("must fail at once").is_err());
}
