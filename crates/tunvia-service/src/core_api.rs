// SPDX-License-Identifier: GPL-3.0-or-later
//! The core's control API. Only the service talks to it; the secret never leaves this process.
use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde_json::Value;
use std::net::IpAddr;
use std::time::Duration;
use tunvia_core::config::DELAY_URL;

#[derive(Clone)]
pub struct Api {
    client: Client,
    base: String,
    secret: String,
}

pub fn client() -> reqwest::ClientBuilder {
    // The system proxy must never be used for our own checks.
    Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
}

impl Api {
    pub fn new(port: u16, secret: String) -> reqwest::Result<Self> {
        Ok(Self { client: client().build()?, base: format!("http://127.0.0.1:{port}"), secret })
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.get(format!("{}{path}", self.base)).bearer_auth(&self.secret)
    }

    pub async fn ready(&self) -> bool {
        let sent = self.get("/version").timeout(Duration::from_secs(1)).send().await;
        sent.is_ok_and(|r| r.status().is_success())
    }

    /// Milliseconds, or None when the server does not answer in time.
    pub async fn delay(&self, tag: &str, timeout_ms: u32) -> Option<u32> {
        let r = self
            .get(&format!("/proxies/{tag}/delay"))
            .query(&[("url", DELAY_URL), ("timeout", &timeout_ms.to_string())])
            .timeout(Duration::from_millis(u64::from(timeout_ms) + 2000))
            .send()
            .await
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        let v: Value = r.json().await.ok()?;
        v.get("delay")?.as_u64().map(|d| (d as u32).max(1))
    }

    /// Tests the whole group, so automatic choice starts with a server that works.
    pub async fn test_group(&self, tag: &str, timeout_ms: u32) {
        let _ = self
            .get(&format!("/group/{tag}/delay"))
            .query(&[("url", DELAY_URL), ("timeout", &timeout_ms.to_string())])
            .timeout(Duration::from_millis(u64::from(timeout_ms) + 1000))
            .send()
            .await;
    }

    pub async fn select(&self, tag: &str) -> bool {
        let sent = self
            .client
            .put(format!("{}/proxies/proxy", self.base))
            .bearer_auth(&self.secret)
            .json(&serde_json::json!({ "name": tag }))
            .timeout(Duration::from_secs(3))
            .send()
            .await;
        sent.is_ok_and(|r| r.status() == StatusCode::NO_CONTENT || r.status().is_success())
    }

    /// The tag in use now, and its last measured delay.
    pub async fn active(&self) -> Option<(String, Option<u32>)> {
        let r = self.get("/proxies").timeout(Duration::from_secs(5)).send().await.ok()?;
        let v: Value = r.json().await.ok()?;
        let proxies = v.get("proxies")?;
        let now = |tag: &str| proxies.get(tag)?.get("now")?.as_str().map(str::to_owned);
        let mut tag = now("proxy")?;
        if tag == "auto" {
            tag = now("auto").filter(|t| !t.is_empty())?;
        }
        let delay = proxies.get(&tag).and_then(|p| p.get("history")?.as_array()?.last()?.get("delay")?.as_u64());
        Some((tag, delay.filter(|d| *d > 0).map(|d| d as u32)))
    }

    /// Whether the core is carrying a connection to this host or address.
    pub async fn carries(&self, host: &str, ip: Option<IpAddr>) -> bool {
        let Ok(r) = self.get("/connections").timeout(Duration::from_secs(3)).send().await else { return false };
        let Ok(v) = r.json::<Value>().await else { return false };
        let list = v.get("connections").and_then(Value::as_array);
        list.into_iter().flatten().any(|c| {
            let field = |k: &str| c.get("metadata").and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or_default();
            field("host") == host || ip.is_some_and(|ip| field("destinationIP").parse() == Ok(ip))
        })
    }

    /// Calls `each` with (up, down) bytes per second, once a second, until the core stops.
    pub async fn traffic(&self, mut each: impl FnMut(u64, u64)) {
        let Ok(r) = self.get("/traffic").send().await else { return };
        let mut stream = r.bytes_stream();
        let mut buffer = Vec::new();
        while let Some(Ok(chunk)) = stream.next().await {
            buffer.extend_from_slice(&chunk);
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
                    each(n("up"), n("down"));
                }
            }
            if buffer.len() > 65_536 {
                return;
            }
        }
    }
}
