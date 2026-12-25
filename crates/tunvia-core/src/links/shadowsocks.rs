// SPDX-License-Identifier: GPL-3.0-or-later
use super::{decode_base64, decode_percent, Parts};
use crate::node::{Invalid, Node, Protocol, Transport};

pub fn parse(rest: &str) -> Result<Node, Invalid> {
    let (body, name) = rest.split_once('#').unwrap_or((rest, ""));
    // Old form: everything before the name is one base64 text.
    let whole;
    let (body, old_form) = if body.contains('@') {
        (body, false)
    } else {
        let encoded = body.split(['?', '/']).next().unwrap_or_default();
        let bytes = decode_base64(&decode_percent(encoded)).ok_or(Invalid::BadEncoding)?;
        whole = String::from_utf8(bytes).map_err(|_| Invalid::BadEncoding)?;
        (whole.as_str(), true)
    };
    let (user, server) = body.rsplit_once('@').ok_or(Invalid::BadCredential)?;
    let user = if old_form {
        user.to_owned()
    } else {
        let plain = decode_percent(user);
        // New form: base64 user info, or plain "method:password" for the 2022 methods.
        match decode_base64(&plain).and_then(|b| String::from_utf8(b).ok()) {
            Some(d) if d.contains(':') && !plain.contains(':') => d,
            _ => plain,
        }
    };
    let (method, password) = user.split_once(':').ok_or(Invalid::BadCredential)?;
    let p = Parts::parse(&format!("x@{server}"))?;
    if p.query.get("plugin").is_some() {
        return Err(Invalid::UnsupportedPlugin);
    }
    let method = match method.to_ascii_lowercase().as_str() {
        "chacha20-poly1305" => "chacha20-ietf-poly1305".to_owned(),
        "xchacha20-poly1305" => "xchacha20-ietf-poly1305".to_owned(),
        "plain" => "none".to_owned(),
        m => m.to_owned(),
    };
    let protocol = Protocol::Shadowsocks { method, password: password.to_owned() };
    Node::new(&decode_percent(name), &p.host, p.port()?, protocol, None, Transport::Tcp {})
}
