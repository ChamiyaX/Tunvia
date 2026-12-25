// SPDX-License-Identifier: GPL-3.0-or-later
//! Server link parsers (SPEC 8). Unknown parameters are ignored; nothing here may panic.
mod quic;
mod shadowsocks;
mod stream;
mod vmess;

use crate::node::{Invalid, Node};
use base64::alphabet;
use base64::engine::{DecodePaddingMode, Engine, GeneralPurpose, GeneralPurposeConfig};
use percent_encoding::percent_decode_str;
use std::collections::HashMap;

pub const MAX_LINK: usize = 64 * 1024;
pub const SCHEMES: &[&str] = &["vless://", "vmess://", "trojan://", "ss://", "hysteria2://", "hy2://", "tuic://"];

pub fn looks_like_link(text: &str) -> bool {
    let t = text.trim_start();
    SCHEMES.iter().any(|s| t.get(..s.len()).is_some_and(|p| p.eq_ignore_ascii_case(s)))
}

pub fn parse_link(link: &str) -> Result<Node, Invalid> {
    let link = link.trim().trim_start_matches('\u{FEFF}');
    if link.len() > MAX_LINK {
        return Err(Invalid::BadField);
    }
    let (scheme, rest) = link.split_once("://").ok_or(Invalid::NotALink)?;
    match scheme.to_ascii_lowercase().as_str() {
        "vless" => stream::vless(rest),
        "trojan" => stream::trojan(rest),
        "vmess" => vmess::parse(rest),
        "ss" => shadowsocks::parse(rest),
        "hysteria2" | "hy2" => quic::hysteria2(rest),
        "tuic" => quic::tuic(rest),
        _ => Err(Invalid::UnknownScheme),
    }
}

/// Standard or URL-safe base64, with or without padding or line breaks.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const CONFIG: GeneralPurposeConfig = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    const STD: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, CONFIG);
    let clean: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    if clean.is_empty() {
        return None;
    }
    STD.decode(clean.trim_end_matches('=')).ok()
}

pub(crate) fn decode_percent(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// The parts of `user@host:port/path?query#name`.
pub(crate) struct Parts {
    pub user: String,
    pub host: String,
    /// Kept as text because Hysteria2 allows ranges here.
    pub port: String,
    pub query: Query,
    pub name: String,
}

impl Parts {
    pub fn parse(rest: &str) -> Result<Self, Invalid> {
        let (rest, name) = rest.split_once('#').unwrap_or((rest, ""));
        let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (user, address) = rest.rsplit_once('@').ok_or(Invalid::BadCredential)?;
        let (host, port) = split_host_port(address)?;
        Ok(Self { user: user.to_owned(), host, port, query: Query::parse(query), name: decode_percent(name) })
    }

    pub fn port(&self) -> Result<u16, Invalid> {
        self.port.parse().ok().filter(|p| *p != 0).ok_or(Invalid::BadPort)
    }
}

pub(crate) fn split_host_port(address: &str) -> Result<(String, String), Invalid> {
    let address = address.split('/').next().unwrap_or_default();
    let (host, port) = if let Some(inner) = address.strip_prefix('[') {
        let (host, after) = inner.split_once(']').ok_or(Invalid::BadHost)?;
        (host, after.strip_prefix(':').unwrap_or_default())
    } else {
        address.rsplit_once(':').unwrap_or((address, ""))
    };
    if host.is_empty() {
        return Err(Invalid::BadHost);
    }
    Ok((decode_percent(host), port.to_owned()))
}

pub(crate) struct Query(HashMap<String, String>);

impl Query {
    fn parse(text: &str) -> Self {
        let pairs = text.split('&').filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((decode_percent(k).to_ascii_lowercase(), decode_percent(v)))
        });
        Self(pairs.collect())
    }

    /// A value that is present and not blank. Keys are matched in lower case.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(|v| v.trim()).filter(|v| !v.is_empty())
    }

    pub fn any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|k| self.get(k))
    }

    pub fn flag(&self, keys: &[&str]) -> bool {
        self.any(keys).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    }
}

/// Standard UUIDs, plus the short IDs that Xray and sing-box both map to a version 5 UUID.
pub(crate) fn parse_uuid(text: &str) -> Result<String, Invalid> {
    let text = text.trim();
    if let Ok(id) = uuid::Uuid::try_parse(text) {
        return Ok(id.to_string());
    }
    if text.is_empty() || text.len() > 30 || text.chars().any(char::is_control) {
        return Err(Invalid::BadCredential);
    }
    Ok(uuid::Uuid::new_v5(&uuid::Uuid::nil(), text.as_bytes()).to_string())
}

pub(crate) use stream::{fingerprint as link_fingerprint, sni as link_sni};
