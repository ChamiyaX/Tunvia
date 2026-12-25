// SPDX-License-Identifier: GPL-3.0-or-later
use super::stream::{alpn, fingerprint, sni, transport, RawTransport};
use super::{decode_base64, parse_uuid};
use crate::node::{Invalid, Node, Protocol, Tls};
use serde_json::{Map, Value};

/// Providers write numbers as strings and the other way round.
fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
    let s = match map.get(key)? {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    (!s.is_empty()).then_some(s)
}

pub fn parse(rest: &str) -> Result<Node, Invalid> {
    let body = rest.split('#').next().unwrap_or_default();
    let bytes = decode_base64(body).ok_or(Invalid::BadEncoding)?;
    let json = String::from_utf8_lossy(&bytes);
    let map: Map<String, Value> = serde_json::from_str(json.trim()).map_err(|_| Invalid::BadEncoding)?;
    let get = |key: &str| text(&map, key);

    let net = get("net").unwrap_or_else(|| "tcp".into());
    let kind = get("type");
    let xhttp = matches!(net.as_str(), "xhttp" | "splithttp");
    let (path, host, extra) = (get("path"), get("host"), get("extra"));
    let extra = extra.or_else(|| map.get("extra").filter(|e| e.is_object()).map(Value::to_string));
    let transport = transport(&RawTransport {
        kind: &net,
        header_type: if matches!(net.as_str(), "tcp" | "raw") { kind.as_deref() } else { None },
        path: path.as_deref(),
        host: host.as_deref(),
        service_name: None,
        mode: if xhttp { get("mode").or(kind.clone()).filter(|m| m != "none") } else { None }.as_deref(),
        extra: extra.as_deref(),
    })?;

    let tls = match get("tls").as_deref() {
        Some("tls" | "true" | "1") => Some(Tls {
            sni: sni(get("sni").as_deref())?,
            alpn: alpn(get("alpn").as_deref()),
            insecure: ["allowInsecure", "insecure", "skip-cert-verify"]
                .iter()
                .any(|k| matches!(get(k).as_deref(), Some("1" | "true"))),
            fingerprint: fingerprint(get("fp").as_deref()),
            reality: None,
        }),
        None | Some("none" | "false" | "0") => None,
        Some(_) => return Err(Invalid::BadField),
    };
    let protocol = Protocol::Vmess {
        uuid: parse_uuid(&get("id").ok_or(Invalid::BadCredential)?)?,
        alter_id: get("aid").map_or(Ok(0), |a| a.parse()).map_err(|_| Invalid::BadField)?,
        security: get("scy").or(get("security")).unwrap_or_else(|| "auto".into()).to_ascii_lowercase(),
    };
    let port = get("port").and_then(|p| p.parse().ok()).ok_or(Invalid::BadPort)?;
    let server = get("add").ok_or(Invalid::BadHost)?;
    Node::new(&get("ps").unwrap_or_default(), &server, port, protocol, tls, transport)
}
