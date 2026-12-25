// SPDX-License-Identifier: GPL-3.0-or-later
//! The only server description that crosses the pipe (SPEC 6.1).
//! No field may ever hold a file path, a command or raw JSON.
use crate::host::{normalize_host, normalize_sni, HostOverride, Trust};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_NAME: usize = 80;
const MAX_TEXT: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub server: String,
    pub port: u16,
    pub protocol: Protocol,
    pub tls: Option<Tls>,
    pub transport: Transport,
    #[serde(default)]
    pub host_override: Option<HostOverride>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Protocol {
    Vless { uuid: String, vision: bool, encryption: Option<String> },
    Vmess { uuid: String, alter_id: u16, security: String },
    Trojan { password: String },
    Shadowsocks { method: String, password: String },
    Hysteria2 { password: String, obfs_password: Option<String>, port_ranges: Vec<PortRange> },
    Tuic { uuid: String, password: String, congestion_control: Congestion, udp_relay_mode: UdpRelay },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortRange {
    pub from: u16,
    pub to: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Congestion {
    #[default]
    Cubic,
    NewReno,
    Bbr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UdpRelay {
    #[default]
    Native,
    Quic,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    pub sni: Option<String>,
    pub alpn: Vec<String>,
    pub insecure: bool,
    pub fingerprint: Option<String>,
    pub reality: Option<Reality>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reality {
    pub public_key: String,
    pub short_id: String,
}

// The empty braces matter: serde ignores unknown fields on unit variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Transport {
    Tcp {},
    Ws { path: String, host: Option<String>, early_data: Option<u32> },
    Grpc { service_name: String },
    Http { path: String, hosts: Vec<String> },
    HttpUpgrade { path: String, host: Option<String> },
    Xhttp { path: String, host: Option<String>, mode: XhttpMode, extra: Box<XhttpExtra> },
}

impl Transport {
    pub fn host(&self) -> Option<String> {
        match self {
            Self::Ws { host, .. } | Self::HttpUpgrade { host, .. } | Self::Xhttp { host, .. } => host.clone(),
            Self::Http { hosts, .. } => hosts.first().cloned(),
            Self::Tcp {} | Self::Grpc { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum XhttpMode {
    #[default]
    Auto,
    PacketUp,
    StreamUp,
    StreamOne,
}

/// A number or a "from-to" range, as Xray writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumRange {
    pub from: i32,
    pub to: i32,
}

/// The allow-list for `extra` (SPEC 6.7). Anything else makes the server unsupported.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct XhttpExtra {
    pub x_padding_bytes: Option<NumRange>,
    pub no_grpc_header: Option<bool>,
    pub no_sse_header: Option<bool>,
    pub sc_max_each_post_bytes: Option<NumRange>,
    pub sc_min_posts_interval_ms: Option<NumRange>,
    pub xmux: Option<Xmux>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Xmux {
    pub max_concurrency: Option<NumRange>,
    pub max_connections: Option<NumRange>,
    pub c_max_reuse_times: Option<NumRange>,
    pub h_max_request_times: Option<NumRange>,
    pub h_max_reusable_secs: Option<NumRange>,
    pub h_keep_alive_period: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    SingBox,
    Xray,
}

pub fn engine(node: &Node) -> Engine {
    match node.transport {
        Transport::Xhttp { .. } => Engine::Xray,
        _ => Engine::SingBox,
    }
}

pub const SS_METHODS: &[&str] = &[
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
    "none",
    "aes-128-gcm",
    "aes-192-gcm",
    "aes-256-gcm",
    "chacha20-ietf-poly1305",
    "xchacha20-ietf-poly1305",
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "rc4-md5",
    "chacha20-ietf",
    "xchacha20",
];
pub const VMESS_SECURITY: &[&str] = &["auto", "none", "zero", "aes-128-gcm", "chacha20-poly1305"];
pub const FINGERPRINTS: &[&str] =
    &["chrome", "firefox", "edge", "safari", "360", "qq", "ios", "android", "random", "randomized"];

/// Why a server cannot be used. Carries no server details, so it is safe to log and show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Invalid {
    NotALink,
    UnknownScheme,
    BadEncoding,
    BadHost,
    BadPort,
    BadCredential,
    BadCipher,
    BadReality,
    UnsupportedTransport,
    UnsupportedPlugin,
    UnsupportedProtocol,
    AdvancedXhttp,
    NeedsTls,
    BadField,
}

impl Invalid {
    pub fn reason(self) -> &'static str {
        match self {
            Self::NotALink => "not a server link",
            Self::UnknownScheme => "unknown link type",
            Self::BadEncoding => "damaged link",
            Self::BadHost => "invalid server address",
            Self::BadPort => "invalid port",
            Self::BadCredential => "invalid ID or password",
            Self::BadCipher => "unsupported encryption method",
            Self::BadReality => "incomplete Reality settings",
            Self::UnsupportedTransport => "unsupported connection type",
            Self::UnsupportedPlugin => "uses a plugin",
            Self::UnsupportedProtocol => "unsupported protocol",
            Self::AdvancedXhttp => "uses advanced XHTTP options",
            Self::NeedsTls => "needs TLS",
            Self::BadField => "invalid setting",
        }
    }
}

impl Protocol {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Vless { .. } => "vless",
            Self::Vmess { .. } => "vmess",
            Self::Trojan { .. } => "trojan",
            Self::Shadowsocks { .. } => "shadowsocks",
            Self::Hysteria2 { .. } => "hysteria2",
            Self::Tuic { .. } => "tuic",
        }
    }

    fn credential(&self) -> String {
        match self {
            Self::Vless { uuid, .. } | Self::Vmess { uuid, .. } => uuid.clone(),
            Self::Trojan { password } | Self::Hysteria2 { password, .. } => password.clone(),
            Self::Shadowsocks { method, password } => format!("{method}\0{password}"),
            Self::Tuic { uuid, password, .. } => format!("{uuid}\0{password}"),
        }
    }

    pub fn is_quic(&self) -> bool {
        matches!(self, Self::Hysteria2 { .. } | Self::Tuic { .. })
    }
}

pub fn clean_name(raw: &str, fallback: &str) -> String {
    let hidden = |c: char| {
        // Control characters and the marks that can reorder or hide text. ZWJ (200D) is
        // kept: Sinhala and emoji need it.
        c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
    };
    let name: String = raw.chars().filter(|c| !hidden(*c)).collect();
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        fallback.chars().take(MAX_NAME).collect()
    } else {
        name
    }
}

fn digest_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(&h.finalize()[..16])
}

/// A bounded text with no control characters.
fn text_ok(s: &str) -> bool {
    s.len() <= MAX_TEXT && !s.chars().any(char::is_control)
}

impl Node {
    /// Builds a node, fills in the ID and name and validates everything.
    pub fn new(
        name: &str,
        server: &str,
        port: u16,
        protocol: Protocol,
        tls: Option<Tls>,
        transport: Transport,
    ) -> Result<Self, Invalid> {
        let server = normalize_host(server).map_err(|_| Invalid::BadHost)?;
        let id = digest_id(&[protocol.tag(), &server, &port.to_string(), &protocol.credential()]);
        let node =
            Self { id, name: clean_name(name, &server), server, port, protocol, tls, transport, host_override: None };
        node.validate()?;
        Ok(node)
    }

    /// Used when two servers share protocol, address and credential but differ elsewhere.
    pub fn detailed_id(&self) -> String {
        let rest = serde_json::to_string(&(&self.tls, &self.transport)).unwrap_or_default();
        digest_id(&[&self.id, &rest])
    }

    /// True when the certificate is not checked for this server.
    pub fn not_verified(&self) -> bool {
        if !crate::host::applies(self).can_skip_verification {
            return false;
        }
        match self.host_override.as_ref().map(|o| o.trust) {
            Some(Trust::Unverified) => true,
            Some(Trust::Pinned { .. }) => false,
            _ => self.tls.as_ref().is_some_and(|t| t.insecure),
        }
    }

    /// Run by the parser and again by the service, which trusts nothing it receives.
    pub fn validate(&self) -> Result<(), Invalid> {
        let host_ok = |h: &str| normalize_host(h).as_deref() == Ok(h);
        if self.id.is_empty() || self.id.len() > 64 || !self.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Invalid::BadField);
        }
        if self.name.chars().count() > MAX_NAME || self.name.chars().any(char::is_control) {
            return Err(Invalid::BadField);
        }
        if !host_ok(&self.server) {
            return Err(Invalid::BadHost);
        }
        if self.port == 0 {
            return Err(Invalid::BadPort);
        }
        self.validate_protocol()?;
        self.validate_transport()?;
        if let Some(tls) = &self.tls {
            if let Some(sni) = &tls.sni {
                if !host_ok(sni) {
                    return Err(Invalid::BadHost);
                }
            }
            if tls.alpn.len() > 8 || tls.alpn.iter().any(|a| a.is_empty() || a.len() > 32 || !text_ok(a)) {
                return Err(Invalid::BadField);
            }
            if tls.fingerprint.as_deref().is_some_and(|f| !FINGERPRINTS.contains(&f)) {
                return Err(Invalid::BadField);
            }
            if let Some(r) = &tls.reality {
                let key_ok = r.public_key.len() == 43
                    && crate::links::decode_base64(&r.public_key).is_some_and(|k| k.len() == 32);
                let sid_ok = r.short_id.len() <= 16 && hex::decode(&r.short_id).is_ok();
                if !key_ok || !sid_ok || self.protocol.is_quic() {
                    return Err(Invalid::BadReality);
                }
            }
        }
        if let Some(o) = &self.host_override {
            if o.sni.as_deref().is_some_and(|s| normalize_sni(s).as_deref() != Ok(s))
                || o.host.as_deref().is_some_and(|h| !host_ok(h))
                || o.address.as_deref().is_some_and(|a| !host_ok(a))
            {
                return Err(Invalid::BadHost);
            }
        }
        Ok(())
    }

    fn validate_protocol(&self) -> Result<(), Invalid> {
        let uuid_ok = |u: &str| u.len() == 36 && uuid::Uuid::try_parse(u).is_ok();
        let secret_ok = |s: &str| !s.is_empty() && s.len() <= 1024 && text_ok(s);
        let xhttp = matches!(self.transport, Transport::Xhttp { .. });
        let plain_tcp = matches!(self.transport, Transport::Tcp {});
        match &self.protocol {
            Protocol::Vless { uuid, vision, encryption } => {
                if !uuid_ok(uuid) {
                    return Err(Invalid::BadCredential);
                }
                if *vision && (!plain_tcp || self.tls.is_none()) {
                    return Err(Invalid::BadField);
                }
                if let Some(e) = encryption {
                    // Only Xray understands VLESS encryption.
                    if !xhttp {
                        return Err(Invalid::BadCipher);
                    }
                    let good = e.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
                    if e.is_empty() || !good || !text_ok(e) {
                        return Err(Invalid::BadCipher);
                    }
                }
                if xhttp && self.tls.is_none() && encryption.is_none() {
                    return Err(Invalid::NeedsTls);
                }
            }
            Protocol::Vmess { uuid, security, .. } => {
                if !uuid_ok(uuid) {
                    return Err(Invalid::BadCredential);
                }
                if !VMESS_SECURITY.contains(&security.as_str()) {
                    return Err(Invalid::BadCipher);
                }
            }
            Protocol::Trojan { password } => {
                if !secret_ok(password) {
                    return Err(Invalid::BadCredential);
                }
                if xhttp && self.tls.is_none() {
                    return Err(Invalid::NeedsTls);
                }
            }
            Protocol::Shadowsocks { method, password } => {
                if !SS_METHODS.contains(&method.as_str()) {
                    return Err(Invalid::BadCipher);
                }
                if method != "none" && !secret_ok(password) {
                    return Err(Invalid::BadCredential);
                }
                if method.starts_with("2022-") {
                    let size = if method.contains("aes-128") { 16 } else { 32 };
                    use base64::Engine;
                    let std = &base64::engine::general_purpose::STANDARD;
                    if !password.split(':').all(|k| std.decode(k).is_ok_and(|b| b.len() == size)) {
                        return Err(Invalid::BadCredential);
                    }
                }
                if !plain_tcp || self.tls.is_some() {
                    return Err(Invalid::UnsupportedTransport);
                }
            }
            Protocol::Hysteria2 { password, obfs_password, port_ranges } => {
                if !(password.is_empty() || secret_ok(password))
                    || obfs_password.as_deref().is_some_and(|p| !secret_ok(p))
                {
                    return Err(Invalid::BadCredential);
                }
                if port_ranges.len() > 64 || port_ranges.iter().any(|r| r.from == 0 || r.from > r.to) {
                    return Err(Invalid::BadPort);
                }
            }
            Protocol::Tuic { uuid, password, .. } => {
                if !uuid_ok(uuid) || !(password.is_empty() || secret_ok(password)) {
                    return Err(Invalid::BadCredential);
                }
            }
        }
        if self.protocol.is_quic() {
            if self.tls.is_none() {
                return Err(Invalid::NeedsTls);
            }
            if !plain_tcp {
                return Err(Invalid::UnsupportedTransport);
            }
        }
        Ok(())
    }

    fn validate_transport(&self) -> Result<(), Invalid> {
        let path_ok = |p: &str| p.starts_with('/') && text_ok(p);
        // A Host header may carry a port, so it is looser than a server address.
        let header_ok = |h: &str| {
            !h.is_empty() && h.len() <= 260 && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:[]".contains(&b))
        };
        let ok = match &self.transport {
            Transport::Tcp {} => true,
            Transport::Ws { path, host, .. } | Transport::HttpUpgrade { path, host } => {
                path_ok(path) && host.as_deref().is_none_or(header_ok)
            }
            Transport::Grpc { service_name } => text_ok(service_name),
            Transport::Http { path, hosts } => path_ok(path) && hosts.len() <= 16 && hosts.iter().all(|h| header_ok(h)),
            Transport::Xhttp { path, host, .. } => path_ok(path) && host.as_deref().is_none_or(header_ok),
        };
        if ok {
            Ok(())
        } else {
            Err(Invalid::BadField)
        }
    }
}
