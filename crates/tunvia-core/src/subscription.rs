// SPDX-License-Identifier: GPL-3.0-or-later
//! Subscription bodies and response headers (SPEC 8).
use crate::links::{self, decode_base64, looks_like_link, parse_link};
use crate::node::{Congestion, Invalid, Node, PortRange, Protocol, Reality, Tls, Transport, UdpRelay};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const MAX_SERVERS: usize = 2000;

#[derive(Debug, Default)]
pub struct Parsed {
    pub nodes: Vec<Node>,
    /// One reason for each entry that could not be used.
    pub skipped: Vec<Invalid>,
}

impl Parsed {
    fn add(&mut self, seen: &mut HashSet<String>, result: Result<Node, Invalid>) {
        match result {
            Err(e) => self.skipped.push(e),
            Ok(_) if self.nodes.len() >= MAX_SERVERS => self.skipped.push(Invalid::BadField),
            Ok(mut node) => {
                if seen.contains(&node.id) {
                    // Same address and credential, different path or SNI: still another server.
                    node.id = node.detailed_id();
                    let twin = |n: &Node| {
                        n.tls == node.tls
                            && n.transport == node.transport
                            && n.protocol == node.protocol
                            && n.server == node.server
                            && n.port == node.port
                    };
                    if self.nodes.iter().any(twin) || seen.contains(&node.id) {
                        return;
                    }
                }
                seen.insert(node.id.clone());
                self.nodes.push(node);
            }
        }
    }
}

/// Works out the format from the content: sing-box JSON, base64 list or plain list.
pub fn parse(body: &[u8]) -> Parsed {
    let text = String::from_utf8_lossy(body);
    let text = text.trim_start_matches('\u{FEFF}').trim();
    if text.starts_with('{') {
        return parse_sing_box(text);
    }
    if !text.lines().any(looks_like_link) {
        if let Some(decoded) = decode_base64(text) {
            return parse_lines(&String::from_utf8_lossy(&decoded));
        }
    }
    parse_lines(text)
}

fn parse_lines(text: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut seen = HashSet::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        out.add(&mut seen, parse_link(line));
    }
    out
}

/// Reads `outbounds` only. Every other section is ignored.
fn parse_sing_box(text: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut seen = HashSet::new();
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        out.skipped.push(Invalid::BadEncoding);
        return out;
    };
    for item in root.get("outbounds").and_then(Value::as_array).into_iter().flatten() {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        if matches!(kind, "selector" | "urltest" | "direct" | "block" | "dns") {
            continue;
        }
        out.add(&mut seen, outbound(kind, item));
    }
    out
}

/// sing-box accepts a single value wherever it accepts a list.
fn list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        _ => vec![],
    }
}

fn outbound(kind: &str, o: &Value) -> Result<Node, Invalid> {
    let text = |key: &str| o.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    // Chained proxies are out of scope, and a half-understood server would fail oddly.
    if !text("detour").is_empty() {
        return Err(Invalid::UnsupportedTransport);
    }
    let uuid = || links::parse_uuid(&text("uuid"));
    let mut ranges = Vec::new();
    for r in list(o.get("server_ports")) {
        let (a, b) = r.split_once(':').ok_or(Invalid::BadPort)?;
        let port = |t: &str, d: u16| if t.is_empty() { Ok(d) } else { t.parse().map_err(|_| Invalid::BadPort) };
        ranges.push(PortRange { from: port(a, 1)?, to: port(b, u16::MAX)? });
    }
    let port = o.get("server_port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok());
    let port = port.or(ranges.first().map(|r| r.from)).ok_or(Invalid::BadPort)?;
    let protocol = match kind {
        "vless" => Protocol::Vless {
            uuid: uuid()?,
            vision: match text("flow").as_str() {
                "" => false,
                "xtls-rprx-vision" => true,
                _ => return Err(Invalid::BadField),
            },
            encryption: None,
        },
        "vmess" => Protocol::Vmess {
            uuid: uuid()?,
            alter_id: o
                .get("alter_id")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .try_into()
                .map_err(|_| Invalid::BadField)?,
            security: Some(text("security")).filter(|s| !s.is_empty()).unwrap_or_else(|| "auto".into()),
        },
        "trojan" => Protocol::Trojan { password: text("password") },
        "shadowsocks" => {
            if !text("plugin").is_empty() {
                return Err(Invalid::UnsupportedPlugin);
            }
            Protocol::Shadowsocks { method: text("method"), password: text("password") }
        }
        "hysteria2" => {
            let obfs = o.get("obfs");
            let field = |k: &str| obfs.and_then(|v| v.get(k)).and_then(Value::as_str).unwrap_or_default();
            Protocol::Hysteria2 {
                password: text("password"),
                obfs_password: match field("type") {
                    "" => None,
                    "salamander" => Some(field("password").to_owned()),
                    _ => return Err(Invalid::BadField),
                },
                port_ranges: ranges,
            }
        }
        "tuic" => Protocol::Tuic {
            uuid: uuid()?,
            password: text("password"),
            congestion_control: match text("congestion_control").as_str() {
                "bbr" => Congestion::Bbr,
                "new_reno" => Congestion::NewReno,
                _ => Congestion::Cubic,
            },
            udp_relay_mode: if text("udp_relay_mode") == "quic" { UdpRelay::Quic } else { UdpRelay::Native },
        },
        _ => return Err(Invalid::UnsupportedProtocol),
    };
    let tls = o.get("tls").filter(|t| t.get("enabled").and_then(Value::as_bool) == Some(true));
    let tls = tls.map(outbound_tls).transpose()?;
    Node::new(&text("tag"), &text("server"), port, protocol, tls, outbound_transport(o.get("transport"))?)
}

fn outbound_tls(t: &Value) -> Result<Tls, Invalid> {
    let on = |v: &Value| v.get("enabled").and_then(Value::as_bool) == Some(true);
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    // Settings that name a file or carry a certificate are not supported.
    if t.as_object().into_iter().flatten().any(|(k, _)| k.contains("certificate") || k.contains("_path")) {
        return Err(Invalid::BadField);
    }
    let sni = Some(text(t, "server_name")).filter(|s| !s.is_empty());
    let reality = t.get("reality").filter(|r| on(r)).map(|r| Reality {
        public_key: text(r, "public_key").trim_end_matches('=').to_owned(),
        short_id: text(r, "short_id").to_ascii_lowercase(),
    });
    Ok(Tls {
        sni: links::link_sni(sni.as_deref())?,
        alpn: list(t.get("alpn")),
        insecure: reality.is_none() && t.get("insecure").and_then(Value::as_bool) == Some(true),
        fingerprint: links::link_fingerprint(
            t.get("utls").filter(|u| on(u)).map(|u| text(u, "fingerprint")).filter(|f| !f.is_empty()).as_deref(),
        ),
        reality,
    })
}

fn outbound_transport(t: Option<&Value>) -> Result<Transport, Invalid> {
    let Some(t) = t else { return Ok(Transport::Tcp {}) };
    let text = |key: &str| t.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let path = || {
        let p = text("path");
        if p.starts_with('/') {
            p
        } else {
            format!("/{p}")
        }
    };
    // Header names are case-insensitive. Other headers cannot be expressed in a Node.
    let mut header_host = None;
    for (k, v) in t.get("headers").and_then(Value::as_object).into_iter().flatten() {
        if k.eq_ignore_ascii_case("host") {
            header_host = list(Some(v)).into_iter().next();
        }
    }
    Ok(match text("type").as_str() {
        "" => Transport::Tcp {},
        "ws" => Transport::Ws {
            path: path(),
            host: header_host,
            early_data: t
                .get("max_early_data")
                .and_then(Value::as_u64)
                .and_then(|n| n.try_into().ok())
                .filter(|n| *n > 0),
        },
        "grpc" => Transport::Grpc { service_name: text("service_name") },
        "http" => Transport::Http { path: path(), hosts: list(t.get("host")) },
        "httpupgrade" => {
            Transport::HttpUpgrade { path: path(), host: Some(text("host")).filter(|h| !h.is_empty()).or(header_host) }
        }
        _ => return Err(Invalid::UnsupportedTransport),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub used: u64,
    pub total: Option<u64>,
    pub expire: Option<i64>,
}

impl Usage {
    /// `subscription-userinfo: upload=…; download=…; total=…; expire=…`
    pub fn parse(header: &str) -> Option<Self> {
        let mut usage = Self::default();
        let mut any = false;
        for (key, value) in header.split(';').filter_map(|p| p.split_once('=')) {
            // Some providers send "1.5e10" or a fraction.
            let Some(n) = value.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0) else { continue };
            any = true;
            match key.trim().to_ascii_lowercase().as_str() {
                "upload" | "download" => usage.used = usage.used.saturating_add(n as u64),
                // Zero means "no limit" for both of these.
                "total" => usage.total = Some(n as u64).filter(|n| *n > 0),
                "expire" => usage.expire = Some(n as i64).filter(|n| *n > 0),
                _ => {}
            }
        }
        any.then_some(usage)
    }

    pub fn is_over(&self, now_unix: i64) -> bool {
        self.expire.is_some_and(|e| e <= now_unix) || self.total.is_some_and(|t| self.used >= t)
    }
}

pub fn parse_title(header: &str) -> Option<String> {
    let title = match header.trim().strip_prefix("base64:") {
        Some(b) => String::from_utf8(decode_base64(b)?).ok()?,
        None => header.trim().to_owned(),
    };
    Some(crate::node::clean_name(&title, "")).filter(|t| !t.is_empty())
}

pub const DEFAULT_UPDATE_HOURS: u32 = 12;

pub fn parse_update_hours(header: Option<&str>) -> u32 {
    let hours = header.and_then(|h| h.trim().parse::<f64>().ok()).filter(|h| *h > 0.0);
    hours.map_or(DEFAULT_UPDATE_HOURS, |h| (h.ceil() as u32).clamp(1, 24 * 30))
}
