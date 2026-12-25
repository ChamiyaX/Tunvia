// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests that run without a connection: short-lived cores with no TUN inbound.
use crate::core_api::{client, Api};
use crate::cores::{clean, Env, Kind, RawLog, Running};
use crate::logbuf::LogBuf;
use futures_util::{stream, StreamExt};
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::Duration;
use tokio::time::{timeout, Instant};
use tunvia_core::config::{tag, DELAY_URL, MAX_XHTTP};
use tunvia_core::host::effective;
use tunvia_core::ipc::NodeTestResult;
use tunvia_core::node::{engine, Engine, Node};

const TEST_TIMEOUT: Duration = Duration::from_secs(8);
const AT_ONCE: usize = 10;

/// A private folder that disappears with the test, even when the test is cancelled.
struct Folder(PathBuf);

impl Folder {
    fn new(env: &Env) -> std::io::Result<Self> {
        let path = env.data_dir.join(format!("probe-{}", crate::win::random_hex(8)?));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        clean(&self.0);
        let path = std::mem::take(&mut self.0);
        // A core that has just ended can hold its folder for a moment longer.
        std::thread::spawn(move || {
            for _ in 0..50 {
                match std::fs::remove_dir_all(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    _ => return,
                }
            }
        });
    }
}

/// Tests servers through a running core, ten at a time.
pub async fn latencies(api: &Api, tags: Vec<(String, String)>, mut each: impl FnMut(String, Option<u32>)) {
    let mut results =
        stream::iter(tags).map(|(tag, id)| async move { (id, api.delay(&tag, 5000).await) }).buffer_unordered(AT_ONCE);
    while let Some((id, ms)) = results.next().await {
        each(id, ms);
    }
}

/// Tests servers while disconnected. XHTTP servers go in groups that respect the limit.
pub async fn latencies_offline(
    env: &Env,
    nodes: Vec<Node>,
    log: &LogBuf,
    each: &mut (dyn FnMut(String, Option<u32>) + Send),
) {
    let (xhttp, normal): (Vec<Node>, Vec<Node>) = nodes.into_iter().partition(|n| engine(n) == Engine::Xray);
    let groups = std::iter::once(normal.as_slice()).chain(xhttp.chunks(MAX_XHTTP)).filter(|g| !g.is_empty());
    for group in groups {
        let folder = Folder::new(env);
        let started = match &folder {
            Ok(f) => Running::start(env, &f.0, group, None, Kind::Probe, log, None).await.ok(),
            Err(_) => None,
        };
        let Some(core) = started else {
            group.iter().for_each(|n| each(n.id.clone(), None));
            continue;
        };
        let tags = group.iter().enumerate().map(|(i, n)| (tag(i), n.id.clone())).collect();
        latencies(&core.api, tags, &mut *each).await;
        core.stop().await;
    }
}

/// The Test button (SPEC 6.6): reports the first step that failed.
pub async fn test_node(env: &Env, node: &Node, log: &LogBuf) -> NodeTestResult {
    let real = effective(node);
    if !node.protocol.is_quic() {
        // A failed lookup and a refused connection look the same to the user.
        let dial = tokio::net::TcpStream::connect((real.server.as_str(), node.port));
        if !matches!(timeout(Duration::from_secs(5), dial).await, Ok(Ok(_))) {
            return NodeTestResult::AddressNotReached;
        }
    }
    let Ok(folder) = Folder::new(env) else { return NodeTestResult::NoAnswer };
    let raw = RawLog::default();
    let nodes = std::slice::from_ref(node);
    let started = Running::start(env, &folder.0, nodes, Some(&node.id), Kind::Probe, log, Some(raw.clone())).await;
    let Ok(core) = started else { return NodeTestResult::NoAnswer };
    let ms = request_through(&core).await;
    // Give the core's last log line time to arrive.
    if ms.is_none() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    core.stop().await;
    match ms {
        Some(ms) => NodeTestResult::Works { ms },
        None => {
            let lines = raw.lock().unwrap_or_else(PoisonError::into_inner);
            classify(&lines, node.protocol.is_quic())
        }
    }
}

/// One real request through the core. Unlike the delay API, a failure here is logged with its cause.
async fn request_through(core: &Running) -> Option<u32> {
    let inbound = core.inbound.as_ref()?;
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{}", inbound.port)).ok()?;
    let proxy = proxy.basic_auth(&inbound.user, &inbound.password);
    // The first request pays for the handshakes; the second one measures the server.
    let http = client().proxy(proxy).timeout(TEST_TIMEOUT).build().ok()?;
    let ask = || async { http.get(DELAY_URL).send().await.ok().filter(|r| r.status().as_u16() < 400) };
    ask().await?;
    let start = Instant::now();
    ask().await?;
    Some((start.elapsed().as_millis() as u32).max(1))
}

/// Finds the first known failure in the core's log.
pub fn classify(lines: &[String], quic: bool) -> NodeTestResult {
    let any = |words: &[&str]| lines.iter().any(|l| words.iter().any(|w| l.to_lowercase().contains(w)));
    if any(&["x509:", "certificate", "public key", "verifypeercert", "pinned"]) {
        return NodeTestResult::CertificateMismatch;
    }
    if any(&["unexpected http response status", "unexpected status", "bad handshake", "bad status", "http status"]) {
        return NodeTestResult::HostRefused;
    }
    if any(&["tls:", "handshake", "reality", "unrecognized name", "crypto_error"]) {
        return NodeTestResult::TlsFailed;
    }
    if quic || any(&["no such host", "connection refused", "actively refused", "i/o timeout", "unreachable"]) {
        return NodeTestResult::AddressNotReached;
    }
    NodeTestResult::NoAnswer
}

/// Test folders that an interrupted service left behind. They hold server details.
pub fn remove_leftovers(data_dir: &std::path::Path) {
    for entry in std::fs::read_dir(data_dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("probe-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
