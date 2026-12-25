// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app itself downloads: subscriptions, and one certificate check for pinning.
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::time::timeout;
use tunvia_core::host::{Sha256Value, Trust};
use tunvia_core::node::Node;
use tunvia_core::subscription::{self, parse_title, parse_update_hours, Parsed, Usage};

const MAX_BODY: usize = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);

pub struct Subscription {
    pub parsed: Parsed,
    pub usage: Option<Usage>,
    pub title: Option<String>,
    pub update_hours: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    Failed,
    TooLarge,
}

/// SPEC 7, rule 9. Errors never carry the address, which is a secret.
pub async fn fetch(url: &str) -> Result<Subscription, FetchError> {
    let secure = url.trim_start().to_ascii_lowercase().starts_with("https://");
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > 5 || (secure && attempt.url().scheme() != "https") {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let client = reqwest::Client::builder()
        .user_agent(concat!("Tunvia/", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .timeout(TIMEOUT)
        .build()
        .map_err(|_| FetchError::Failed)?;
    let mut response = client.get(url).send().await.map_err(|_| FetchError::Failed)?;
    if !response.status().is_success() {
        return Err(FetchError::Failed);
    }
    let header = |name: &str| response.headers().get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
    let usage = header("subscription-userinfo").and_then(|h| Usage::parse(&h));
    let title = header("profile-title").and_then(|h| parse_title(&h));
    let update_hours = parse_update_hours(header("profile-update-interval").as_deref());
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| FetchError::Failed)? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Subscription { parsed: subscription::parse(&body), usage, title, update_hours })
}

/// Connects to the original address with the original name and full certificate checking, and
/// returns a pin of the public key. None when any part of that fails.
pub async fn capture_pin(node: &Node) -> Option<Trust> {
    if node.protocol.is_quic() {
        return None; // There is no TLS over TCP to ask.
    }
    let name = node.tls.as_ref()?.sni.clone().unwrap_or_else(|| node.server.clone());
    let (server, port) = (node.server.clone(), node.port);
    let work = tokio::task::spawn_blocking(move || {
        use std::net::{TcpStream, ToSocketAddrs};
        let limit = Duration::from_secs(5);
        let address = (server.as_str(), port).to_socket_addrs().ok()?.next()?;
        let tcp = TcpStream::connect_timeout(&address, limit).ok()?;
        tcp.set_read_timeout(Some(limit)).ok()?;
        tcp.set_write_timeout(Some(limit)).ok()?;
        let tls = native_tls::TlsConnector::new().ok()?.connect(&name, tcp).ok()?;
        key_pin(&tls.peer_certificate().ok()??.to_der().ok()?)
    });
    timeout(Duration::from_secs(12), work).await.ok()?.ok()?
}

fn key_pin(certificate: &[u8]) -> Option<Trust> {
    let (_, parsed) = x509_parser::parse_x509_certificate(certificate).ok()?;
    Some(Trust::Pinned { sha256: Sha256Value(Sha256::digest(parsed.public_key().raw).into()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn serve(response: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buffer = [0; 2048];
                let _ = s.read(&mut buffer).await;
                let _ = s.write_all(&response).await;
            }
        });
        format!("http://{address}/")
    }

    #[tokio::test]
    async fn reads_body_and_headers() {
        let url = serve(
            b"HTTP/1.1 200 OK\r\nConnection: close\r\nsubscription-userinfo: upload=1; download=2; total=10\r\nprofile-title: Mine\r\nprofile-update-interval: 3\r\n\r\ntrojan://password@a.example.com:443\nbad://x\n"
                .to_vec(),
        )
        .await;
        let s = fetch(&url).await.unwrap();
        assert_eq!((s.parsed.nodes.len(), s.parsed.skipped.len()), (1, 1));
        assert_eq!((s.usage.unwrap().used, s.title.as_deref(), s.update_hours), (3, Some("Mine"), 3));
    }

    #[tokio::test]
    async fn refuses_large_and_failed_answers() {
        let mut big = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        big.resize(MAX_BODY + 1000, b'a');
        assert_eq!(fetch(&serve(big).await).await.err(), Some(FetchError::TooLarge));
        let url =
            serve(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\ntrojan://p@a.example.com:443".to_vec()).await;
        assert_eq!(fetch(&url).await.err(), Some(FetchError::Failed));
        // Redirects end after five.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        assert_eq!(fetch(&url).await.err(), Some(FetchError::Failed));
    }

    /// Needs the internet, so it is run by hand: cargo test -p tunvia -- --ignored
    #[tokio::test]
    #[ignore]
    async fn captures_only_after_a_full_check() {
        let node = |host: &str| tunvia_core::links::parse_link(&format!("trojan://p@{host}:443")).unwrap();
        assert!(matches!(capture_pin(&node("www.cloudflare.com")).await, Some(Trust::Pinned { .. })));
        assert_eq!(capture_pin(&node("wrong.host.badssl.com")).await, None);
        assert_eq!(capture_pin(&node("self-signed.badssl.com")).await, None);
    }
}
