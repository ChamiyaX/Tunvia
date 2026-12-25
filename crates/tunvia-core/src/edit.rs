// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing a saved server by hand (SPEC 6.8). A `Draft` is what the edit screen works with.
//! IDs and passwords only travel towards the server: an empty secret means "keep the old one".
use crate::host::normalize_host;
use crate::node::{Invalid, Node, Protocol, Reality, Tls, Transport, XhttpExtra, XhttpMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    Tcp,
    Ws,
    Grpc,
    Http,
    HttpUpgrade,
    Xhttp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    None,
    Tls,
    Reality,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub name: String,
    pub server: String,
    pub port: u32,
    /// Always empty when it comes from [`Draft::of`].
    pub uuid: String,
    /// Always empty when it comes from [`Draft::of`].
    pub password: String,
    /// Shadowsocks and VMess encryption.
    pub method: String,
    pub vision: bool,
    pub network: Network,
    pub path: String,
    pub host: String,
    pub security: Security,
    pub sni: String,
    /// Separated by commas.
    pub alpn: String,
    pub fingerprint: String,
    pub public_key: String,
    pub short_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftField {
    Server,
    Port,
    Uuid,
    Password,
    Method,
    Network,
    Path,
    Host,
    Security,
    Sni,
    Alpn,
    Fingerprint,
    PublicKey,
    ShortId,
}

fn list(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn some(text: &str) -> Option<String> {
    Some(text.trim()).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// Keeps the old secret when nothing was typed.
fn replace(secret: &mut String, typed: &str) {
    if let Some(new) = some(typed) {
        *secret = new;
    }
}

impl Draft {
    pub fn of(node: &Node) -> Self {
        let (network, path) = match &node.transport {
            Transport::Tcp {} => (Network::Tcp, String::new()),
            Transport::Ws { path, .. } => (Network::Ws, path.clone()),
            Transport::Grpc { service_name } => (Network::Grpc, service_name.clone()),
            Transport::Http { path, .. } => (Network::Http, path.clone()),
            Transport::HttpUpgrade { path, .. } => (Network::HttpUpgrade, path.clone()),
            Transport::Xhttp { path, .. } => (Network::Xhttp, path.clone()),
        };
        let host = match &node.transport {
            Transport::Http { hosts, .. } => hosts.join(", "),
            t => t.host().unwrap_or_default(),
        };
        let tls = node.tls.clone().unwrap_or_default();
        let (public_key, short_id) = tls.reality.map(|r| (r.public_key, r.short_id)).unwrap_or_default();
        Self {
            name: node.name.clone(),
            server: node.server.clone(),
            port: node.port.into(),
            uuid: String::new(),
            password: String::new(),
            method: match &node.protocol {
                Protocol::Shadowsocks { method, .. } => method.clone(),
                Protocol::Vmess { security, .. } => security.clone(),
                _ => String::new(),
            },
            vision: matches!(node.protocol, Protocol::Vless { vision: true, .. }),
            network,
            path,
            host,
            security: match &node.tls {
                None => Security::None,
                Some(_) if !public_key.is_empty() => Security::Reality,
                Some(_) => Security::Tls,
            },
            sni: tls.sni.unwrap_or_default(),
            alpn: tls.alpn.join(", "),
            fingerprint: tls.fingerprint.unwrap_or_default(),
            public_key,
            short_id,
        }
    }

    /// Applies the draft to `old`. The protocol stays, and so do settings the screen does not
    /// show. The ID also stays, so the choice, a custom host and later updates still find it.
    pub fn apply(&self, old: &Node) -> Result<Node, DraftField> {
        let server = normalize_host(&self.server).map_err(|_| DraftField::Server)?;
        let port = u16::try_from(self.port).ok().filter(|p| *p > 0).ok_or(DraftField::Port)?;
        let transport = self.transport(old);
        let tls = self.tls(old)?;
        let plain_tcp = matches!(transport, Transport::Tcp {});
        let mut protocol = old.protocol.clone();
        match &mut protocol {
            Protocol::Vless { uuid, vision, .. } => {
                replace(uuid, &self.uuid);
                // Vision only exists on plain TCP with TLS or Reality.
                *vision = self.vision && plain_tcp && tls.is_some();
            }
            Protocol::Vmess { uuid, security, .. } => {
                replace(uuid, &self.uuid);
                *security = self.method.clone();
            }
            Protocol::Trojan { password } | Protocol::Hysteria2 { password, .. } => replace(password, &self.password),
            Protocol::Shadowsocks { method, password } => {
                *method = self.method.clone();
                replace(password, &self.password);
            }
            Protocol::Tuic { uuid, password, .. } => {
                replace(uuid, &self.uuid);
                replace(password, &self.password);
            }
        }
        let has_uuid = matches!(protocol, Protocol::Vless { .. } | Protocol::Vmess { .. })
            || matches!(&protocol, Protocol::Tuic { uuid, .. } if uuid::Uuid::try_parse(uuid).is_err());
        let node = Node::new(&self.name, &server, port, protocol, tls, transport).map_err(|e| match e {
            Invalid::BadHost => DraftField::Sni,
            Invalid::BadPort => DraftField::Port,
            Invalid::BadCredential if has_uuid => DraftField::Uuid,
            Invalid::BadCredential => DraftField::Password,
            Invalid::BadCipher => DraftField::Method,
            Invalid::BadReality => DraftField::PublicKey,
            Invalid::UnsupportedTransport => DraftField::Network,
            Invalid::NeedsTls => DraftField::Security,
            _ if self.host_is_bad() => DraftField::Host,
            _ if !list(&self.alpn).iter().all(|a| a.len() <= 32) || list(&self.alpn).len() > 8 => DraftField::Alpn,
            _ if !plain_tcp => DraftField::Path,
            _ => DraftField::Fingerprint,
        })?;
        Ok(Node { id: old.id.clone(), host_override: old.host_override.clone(), ..node })
    }

    fn host_is_bad(&self) -> bool {
        let bad = |h: &String| h.len() > 260 || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:[]".contains(&b));
        let hosts = list(&self.host);
        !matches!(self.network, Network::Tcp | Network::Grpc) && (hosts.len() > 16 || hosts.iter().any(bad))
    }

    fn transport(&self, old: &Node) -> Transport {
        if old.protocol.is_quic() || matches!(old.protocol, Protocol::Shadowsocks { .. }) {
            return Transport::Tcp {};
        }
        let typed = self.path.trim();
        let path = if typed.starts_with('/') { typed.to_owned() } else { format!("/{typed}") };
        let host = some(&self.host);
        match self.network {
            Network::Tcp => Transport::Tcp {},
            Network::Grpc => Transport::Grpc { service_name: typed.to_owned() },
            Network::Http => Transport::Http { path, hosts: list(&self.host) },
            Network::HttpUpgrade => Transport::HttpUpgrade { path, host },
            Network::Ws => {
                let early_data = match old.transport {
                    Transport::Ws { early_data, .. } => early_data,
                    _ => None,
                };
                Transport::Ws { path, host, early_data }
            }
            Network::Xhttp => {
                let (mode, extra) = match &old.transport {
                    Transport::Xhttp { mode, extra, .. } => (*mode, extra.clone()),
                    _ => (XhttpMode::default(), Box::<XhttpExtra>::default()),
                };
                Transport::Xhttp { path, host, mode, extra }
            }
        }
    }

    fn tls(&self, old: &Node) -> Result<Option<Tls>, DraftField> {
        let security = match old.protocol {
            Protocol::Shadowsocks { .. } => Security::None,
            // QUIC always uses TLS, and never Reality.
            _ if old.protocol.is_quic() => Security::Tls,
            _ => self.security,
        };
        if security == Security::None {
            return Ok(None);
        }
        let sni = match some(&self.sni) {
            Some(s) => Some(normalize_host(&s).map_err(|_| DraftField::Sni)?),
            None => None,
        };
        let reality = match security {
            Security::Reality => {
                let short_id = self.short_id.trim().to_owned();
                if short_id.len() > 16 || hex::decode(&short_id).is_err() {
                    return Err(DraftField::ShortId);
                }
                Some(Reality { public_key: self.public_key.trim().to_owned(), short_id })
            }
            _ => None,
        };
        // Skipping the check is never turned on here: it is only kept while TLS stays TLS.
        let insecure = reality.is_none() && old.tls.as_ref().is_some_and(|t| t.insecure && t.reality.is_none());
        Ok(Some(Tls { sni, alpn: list(&self.alpn), insecure, fingerprint: some(&self.fingerprint), reality }))
    }
}

/// What the edit screen may show for this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Shows {
    pub uuid: bool,
    pub password: bool,
    pub method: bool,
    pub vision: bool,
    pub network: bool,
    pub security: bool,
    /// Hysteria2 and TUIC always use TLS.
    pub quic: bool,
}

pub fn shows(node: &Node) -> Shows {
    let p = &node.protocol;
    let network = matches!(p, Protocol::Vless { .. } | Protocol::Vmess { .. } | Protocol::Trojan { .. });
    Shows {
        uuid: matches!(p, Protocol::Vless { .. } | Protocol::Vmess { .. } | Protocol::Tuic { .. }),
        password: !matches!(p, Protocol::Vless { .. } | Protocol::Vmess { .. }),
        method: matches!(p, Protocol::Shadowsocks { .. } | Protocol::Vmess { .. }),
        vision: matches!(p, Protocol::Vless { .. }),
        network,
        security: network,
        quic: p.is_quic(),
    }
}
