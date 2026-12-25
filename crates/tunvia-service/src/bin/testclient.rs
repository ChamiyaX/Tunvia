// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 3 test client. Put it in the install folder of a service built with
//! `--features test-client`. Reads links from stdin, connects, prints events, and
//! disconnects after the given number of seconds (default 30).
use std::io::Read;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tunvia_core::ipc::{body_len, decode_event, encode, Options, Request, PIPE_NAME, PROTOCOL};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let nodes = tunvia_core::subscription::parse(text.as_bytes()).nodes;
    println!("{} servers", nodes.len());
    let pipe = tunvia_service::win::open_pipe(PIPE_NAME)?;
    let (mut reader, mut writer) = tokio::io::split(pipe);
    let send = |r: Request| encode(&r).map_err(|e| format!("{e:?}"));
    writer.write_all(&send(Request::Hello { protocol: PROTOCOL })?).await?;
    writer.write_all(&send(Request::Connect { nodes, selected: None, options: Options::default() })?).await?;
    let events = tokio::spawn(async move {
        loop {
            let mut header = [0u8; 4];
            if reader.read_exact(&mut header).await.is_err() {
                return;
            }
            let Ok(len) = body_len(header) else { return };
            let mut body = vec![0u8; len];
            if reader.read_exact(&mut body).await.is_err() {
                return;
            }
            println!("{:?}", decode_event(&body));
        }
    });
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    writer.write_all(&send(Request::Disconnect {})?).await?;
    tokio::time::sleep(Duration::from_secs(5)).await;
    events.abort();
    Ok(())
}
