// SPDX-License-Identifier: GPL-3.0-or-later
//! Host name validation and the custom SNI / host rules (SPEC 6.6).
use crate::node::{Node, Protocol, Transport};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::net::{IpAddr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    Empty,
    TooLong,
    NotAHost,
    /// The text contains a usable host, for example inside a URL.
    Suggest(String),
    SniIsIp,
}

/// Returns the normalised host: lower case, punycode, IPv6 without brackets.
pub fn normalize_host(input: &str) -> Result<String, HostError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(HostError::Empty);
    }
    if let Some(host) = strict_host(text) {
        return if host.len() > 253 { Err(HostError::TooLong) } else { Ok(host) };
    }
    match suggest_host(text) {
        Some(host) => Err(HostError::Suggest(host)),
        None if text.len() > 253 => Err(HostError::TooLong),
        None => Err(HostError::NotAHost),
    }
}

pub fn normalize_sni(input: &str) -> Result<String, HostError> {
    let host = normalize_host(input)?;
    if host.parse::<IpAddr>().is_ok() {
        return Err(HostError::SniIsIp);
    }
    Ok(host)
}

fn strict_host(text: &str) -> Option<String> {
    let unbracketed = text.strip_prefix('[').and_then(|t| t.strip_suffix(']'));
    if let Some(inner) = unbracketed {
        return inner.parse::<Ipv6Addr>().ok().map(|ip| ip.to_string());
    }
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    // Characters that can never be in a host, checked before IDNA maps anything.
    if text.chars().any(|c| c.is_control() || c.is_whitespace() || "/:@?#[]\\%".contains(c)) {
        return None;
    }
    let ascii = idna::domain_to_ascii(text).ok()?;
    let name = ascii.strip_suffix('.').unwrap_or(&ascii);
    let good_label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if !name.split('.').all(good_label) {
        return None;
    }
    // "1.2.3" or "999.1.1.1" is a mistyped address, not a name.
    if name.rsplit('.').next().is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Some(name.to_ascii_lowercase())
}

fn suggest_host(text: &str) -> Option<String> {
    let rest = text.split_once("://").map_or(text, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next()?;
    let rest = rest.rsplit('@').next()?;
    let host = if rest.starts_with('[') { &rest[..=rest.find(']')?] } else { rest.split(':').next()? };
    strict_host(host.trim()).filter(|h| h.len() <= 253)
}

/// A SHA-256 value, written as hex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sha256Value(pub [u8; 32]);

impl Sha256Value {
    /// Accepts hex (with or without colons) or base64.
    pub fn parse(text: &str) -> Option<Self> {
        let compact: String = text.trim().chars().filter(|c| *c != ':' && !c.is_whitespace()).collect();
        let bytes =
            hex::decode(&compact).ok().filter(|b| b.len() == 32).or_else(|| crate::links::decode_base64(&compact))?;
        Some(Self(bytes.try_into().ok()?))
    }
    pub fn to_hex(self) -> String {
        hex::encode(self.0)
    }
    pub fn to_base64(self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(self.0)
    }
}

impl Serialize for Sha256Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Sha256Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("expected a SHA-256 value"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trust {
    /// The certificate must match. For XHTTP it is checked against the original name.
    #[default]
    Normal,
    /// SHA-256 of the certificate's public key (sing-box servers).
    Pinned { sha256: Sha256Value },
    /// SHA-256 of the whole certificate (XHTTP servers, which run on Xray).
    PinnedCertificate { sha256: Sha256Value },
    /// Accepts any certificate. Needs explicit consent. Not possible for XHTTP.
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostOverride {
    #[serde(default)]
    pub sni: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub trust: Trust,
}

impl HostOverride {
    pub fn is_empty(&self) -> bool {
        self.sni.is_none() && self.host.is_none() && self.address.is_none() && self.trust == Trust::Normal
    }

    /// Normalises user input. Blank fields mean "keep the server's own value".
    pub fn normalized(&self) -> Result<Self, (Field, HostError)> {
        let clean = |v: &Option<String>, field: Field| -> Result<Option<String>, (Field, HostError)> {
            match v.as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(t) if field == Field::Sni => normalize_sni(t).map(Some).map_err(|e| (field, e)),
                Some(t) => normalize_host(t).map(Some).map_err(|e| (field, e)),
            }
        };
        Ok(Self {
            sni: clean(&self.sni, Field::Sni)?,
            host: clean(&self.host, Field::Host)?,
            address: clean(&self.address, Field::Address)?,
            trust: self.trust,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Sni,
    Host,
    Address,
}

/// Which of the three values make sense for a server ("What works with what").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Applies {
    pub sni: bool,
    pub host: bool,
    pub address: bool,
    /// Reality servers accept only the names on their own list.
    pub sni_warning: bool,
    pub can_skip_verification: bool,
}

pub fn applies(node: &Node) -> Applies {
    let reality = node.tls.as_ref().is_some_and(|t| t.reality.is_some());
    let tls = node.tls.is_some();
    let http_like = matches!(
        node.transport,
        Transport::Ws { .. } | Transport::Http { .. } | Transport::HttpUpgrade { .. } | Transport::Xhttp { .. }
    );
    let quic = matches!(node.protocol, Protocol::Hysteria2 { .. } | Protocol::Tuic { .. });
    Applies {
        sni: tls,
        host: http_like && !quic && !reality,
        address: true,
        sni_warning: reality,
        can_skip_verification: tls && !reality && !matches!(node.transport, Transport::Xhttp { .. }),
    }
}

/// Server's own override → subscription's profile → original link.
pub fn pick_override<'a>(
    own: Option<&'a HostOverride>,
    subscription: Option<&'a HostOverride>,
) -> Option<&'a HostOverride> {
    own.filter(|o| !o.is_empty()).or(subscription.filter(|o| !o.is_empty()))
}

/// Whether applying `value` would change anything on this server.
pub fn can_apply(node: &Node, value: &HostOverride) -> bool {
    let a = applies(node);
    (value.sni.is_some() && a.sni) || (value.host.is_some() && a.host) || (value.address.is_some() && a.address)
}

/// The values that are really used, after applying the override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    pub server: String,
    pub server_name: Option<String>,
    pub host: Option<String>,
    /// The name the certificate was issued for, when a different one is sent.
    pub original_name: String,
    pub custom_sni: bool,
    pub trust: Trust,
}

pub fn effective(node: &Node) -> Effective {
    let a = applies(node);
    let empty = HostOverride::default();
    let o = node.host_override.as_ref().unwrap_or(&empty);
    let own_sni = node.tls.as_ref().and_then(|t| t.sni.clone());
    let original_name = own_sni.unwrap_or_else(|| node.server.clone());
    let sni = o.sni.clone().filter(|_| a.sni);
    let address = o.address.clone();
    let host = if a.host { o.host.clone() } else { None }.or_else(|| node.transport.host()).or_else(|| {
        // The core would otherwise fall back to the *new* address or SNI.
        (a.host && (sni.is_some() || address.is_some())).then(|| original_name.clone())
    });
    Effective {
        server: address.unwrap_or_else(|| node.server.clone()),
        custom_sni: sni.as_ref().is_some_and(|s| *s != original_name),
        server_name: node.tls.as_ref().map(|_| sni.unwrap_or_else(|| original_name.clone())),
        host,
        original_name,
        trust: if a.sni { o.trust } else { Trust::Normal },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(normalize_host(" Example.COM ").unwrap(), "example.com");
        assert_eq!(normalize_host("[2001:DB8::1]").unwrap(), "2001:db8::1");
        assert_eq!(normalize_host("bücher.example").unwrap(), "xn--bcher-kva.example");
        assert!(normalize_host("ලංකා.example").unwrap().starts_with("xn--"));
        for bad in ["a b", "exa\u{0}mple.com", "-a.com", "1.2.3", "300.1.1.1", "..", "a..b"] {
            assert!(normalize_host(bad).is_err(), "{bad:?}");
        }
        assert_eq!(normalize_host(""), Err(HostError::Empty));
        assert_eq!(normalize_host(&format!("{}com", "abcdefgh.".repeat(40))), Err(HostError::TooLong));
    }

    #[test]
    fn suggestions() {
        let want = Err(HostError::Suggest("example.com".into()));
        for text in ["https://example.com/x", "example.com:443", "example.com/path", "http://u:p@example.com:80/?a"] {
            assert_eq!(normalize_host(text), want, "{text}");
        }
        assert_eq!(normalize_host("https://[2001:db8::1]:443/"), Err(HostError::Suggest("2001:db8::1".into())));
    }

    #[test]
    fn sni_is_never_an_ip() {
        assert_eq!(normalize_sni("192.0.2.1"), Err(HostError::SniIsIp));
        assert_eq!(normalize_sni("2001:db8::1"), Err(HostError::SniIsIp));
    }

    #[test]
    fn sha256_forms() {
        let v = Sha256Value([7; 32]);
        assert_eq!(Sha256Value::parse(&v.to_hex()), Some(v));
        assert_eq!(Sha256Value::parse(&v.to_base64()), Some(v));
        let colons = v
            .to_hex()
            .as_bytes()
            .chunks(2)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join(":");
        assert_eq!(Sha256Value::parse(&colons), Some(v));
        assert_eq!(Sha256Value::parse("abcd"), None);
    }

    #[test]
    fn precedence() {
        let own = HostOverride { sni: Some("a.example".into()), ..Default::default() };
        let sub = HostOverride { sni: Some("b.example".into()), ..Default::default() };
        let blank = HostOverride::default();
        assert_eq!(pick_override(Some(&own), Some(&sub)), Some(&own));
        assert_eq!(pick_override(Some(&blank), Some(&sub)), Some(&sub));
        assert_eq!(pick_override(None, None), None);
    }
}
