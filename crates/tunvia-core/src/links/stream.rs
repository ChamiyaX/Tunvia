// SPDX-License-Identifier: GPL-3.0-or-later
//! VLESS and Trojan links, and the TLS and transport fields they share with VMess.
use super::{decode_percent, parse_uuid, Parts};
use crate::host::normalize_host;
use crate::node::{
    Invalid, Node, NumRange, Protocol, Reality, Tls, Transport, XhttpExtra, XhttpMode, Xmux, FINGERPRINTS,
};
use serde_json::{Map, Value};

/// The raw transport fields, whichever link type they came from.
#[derive(Default)]
pub struct RawTransport<'a> {
    pub kind: &'a str,
    pub header_type: Option<&'a str>,
    pub path: Option<&'a str>,
    pub host: Option<&'a str>,
    pub service_name: Option<&'a str>,
    pub mode: Option<&'a str>,
    pub extra: Option<&'a str>,
}

pub fn transport(raw: &RawTransport) -> Result<Transport, Invalid> {
    let hosts: Vec<String> = raw
        .host
        .unwrap_or_default()
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    let host = hosts.first().cloned();
    let slash = |p: &str| if p.starts_with('/') { p.to_owned() } else { format!("/{p}") };
    let path = slash(raw.path.unwrap_or("/"));
    Ok(match raw.kind.to_ascii_lowercase().as_str() {
        "" | "tcp" | "raw" => {
            if !matches!(raw.header_type, None | Some("" | "none")) {
                return Err(Invalid::UnsupportedTransport);
            }
            Transport::Tcp {}
        }
        "ws" | "websocket" => {
            let (path, early_data) = split_early_data(&path);
            Transport::Ws { path, host, early_data }
        }
        "grpc" => Transport::Grpc { service_name: raw.service_name.or(raw.path).unwrap_or_default().to_owned() },
        "http" | "h2" => Transport::Http { path, hosts },
        "httpupgrade" => Transport::HttpUpgrade { path: split_early_data(&path).0, host },
        "xhttp" | "splithttp" => Transport::Xhttp {
            path,
            host,
            mode: match raw.mode.unwrap_or("auto") {
                "auto" => XhttpMode::Auto,
                "packet-up" => XhttpMode::PacketUp,
                "stream-up" => XhttpMode::StreamUp,
                "stream-one" => XhttpMode::StreamOne,
                _ => return Err(Invalid::AdvancedXhttp),
            },
            extra: Box::new(raw.extra.map(xhttp_extra).transpose()?.unwrap_or_default()),
        },
        _ => return Err(Invalid::UnsupportedTransport),
    })
}

/// `/path?ed=2048` asks for WebSocket early data; it is not part of the real path.
fn split_early_data(path: &str) -> (String, Option<u32>) {
    let Some((base, query)) = path.split_once('?') else {
        return (path.to_owned(), None);
    };
    let mut early = None;
    let rest: Vec<&str> = query
        .split('&')
        .filter(|p| match p.strip_prefix("ed=").and_then(|v| v.parse::<u32>().ok()) {
            Some(n) => {
                early = Some(n.min(65_535)).filter(|n| *n > 0);
                false
            }
            None => true,
        })
        .collect();
    let path = if rest.is_empty() { base.to_owned() } else { format!("{base}?{}", rest.join("&")) };
    (path, early)
}

/// Copies only known fields with the right types. Anything else is an error, because a
/// silently dropped field gives a connection that fails for no visible reason.
pub fn xhttp_extra(text: &str) -> Result<XhttpExtra, Invalid> {
    const BAD: Invalid = Invalid::AdvancedXhttp;
    fn range(v: &Value) -> Result<NumRange, Invalid> {
        let (from, to) = match v {
            Value::Number(n) => {
                let n = n.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or(BAD)?;
                (n, n)
            }
            Value::String(s) => {
                let (a, b) = s.split_once('-').unwrap_or((s, s));
                (a.trim().parse().map_err(|_| BAD)?, b.trim().parse().map_err(|_| BAD)?)
            }
            _ => return Err(BAD),
        };
        if from < 0 || to < from {
            return Err(BAD);
        }
        Ok(NumRange { from, to })
    }
    fn xmux(map: &Map<String, Value>) -> Result<Xmux, Invalid> {
        let mut x = Xmux::default();
        for (key, v) in map {
            match key.as_str() {
                "maxConcurrency" => x.max_concurrency = Some(range(v)?),
                "maxConnections" => x.max_connections = Some(range(v)?),
                "cMaxReuseTimes" => x.c_max_reuse_times = Some(range(v)?),
                "hMaxRequestTimes" => x.h_max_request_times = Some(range(v)?),
                "hMaxReusableSecs" => x.h_max_reusable_secs = Some(range(v)?),
                "hKeepAlivePeriod" => {
                    x.h_keep_alive_period = Some(v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or(BAD)?)
                }
                _ => return Err(BAD),
            }
        }
        // Xray refuses a config with both of these set.
        let set = |r: Option<NumRange>| r.is_some_and(|r| r.to > 0);
        if set(x.max_concurrency) && set(x.max_connections) {
            return Err(BAD);
        }
        Ok(x)
    }
    let map: Map<String, Value> = serde_json::from_str(text).map_err(|_| BAD)?;
    let mut extra = XhttpExtra::default();
    for (key, v) in &map {
        match key.as_str() {
            "xPaddingBytes" => {
                // Xray refuses a padding of zero.
                extra.x_padding_bytes = Some(range(v)?).filter(|r| r.from > 0).ok_or(BAD)?.into()
            }
            "noGRPCHeader" => extra.no_grpc_header = Some(v.as_bool().ok_or(BAD)?),
            "noSSEHeader" => extra.no_sse_header = Some(v.as_bool().ok_or(BAD)?),
            "scMaxEachPostBytes" => extra.sc_max_each_post_bytes = Some(range(v)?),
            "scMinPostsIntervalMs" => extra.sc_min_posts_interval_ms = Some(range(v)?),
            "xmux" => extra.xmux = Some(xmux(v.as_object().ok_or(BAD)?)?),
            _ => return Err(BAD),
        }
    }
    Ok(extra)
}

pub fn alpn(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default().split(',').map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()).collect()
}

pub fn fingerprint(text: Option<&str>) -> Option<String> {
    let f = text?.to_ascii_lowercase();
    // Unknown browser names fall back to the most common one.
    Some(if FINGERPRINTS.contains(&f.as_str()) { f } else { "chrome".into() })
}

/// An SNI that is an address is dropped: it is never sent, and the server address is used instead.
pub fn sni(text: Option<&str>) -> Result<Option<String>, Invalid> {
    text.map(normalize_host).transpose().map_err(|_| Invalid::BadHost)
}

fn tls(p: &Parts, default: &str) -> Result<Option<Tls>, Invalid> {
    let q = &p.query;
    let security = q.get("security").unwrap_or(default).to_ascii_lowercase();
    let reality = match security.as_str() {
        "none" => return Ok(None),
        "tls" | "xtls" => None,
        "reality" => Some(Reality {
            public_key: q.get("pbk").ok_or(Invalid::BadReality)?.trim_end_matches('=').to_owned(),
            short_id: q.get("sid").unwrap_or_default().to_ascii_lowercase(),
        }),
        _ => return Err(Invalid::BadField),
    };
    Ok(Some(Tls {
        sni: sni(q.any(&["sni", "peer"]))?,
        alpn: alpn(q.get("alpn")),
        insecure: reality.is_none() && q.flag(&["allowinsecure", "insecure"]),
        fingerprint: fingerprint(q.get("fp")),
        reality,
    }))
}

fn link_transport(p: &Parts) -> Result<Transport, Invalid> {
    let q = &p.query;
    transport(&RawTransport {
        kind: q.get("type").unwrap_or("tcp"),
        header_type: q.get("headertype"),
        path: q.get("path"),
        host: q.get("host"),
        service_name: q.get("servicename"),
        mode: q.get("mode"),
        extra: q.get("extra"),
    })
}

pub fn vless(rest: &str) -> Result<Node, Invalid> {
    let p = Parts::parse(rest)?;
    let transport = link_transport(&p)?;
    let vision = match p.query.get("flow") {
        // "flow" only means something on plain TCP.
        Some(f) if matches!(transport, Transport::Tcp {}) => match f {
            "xtls-rprx-vision" | "xtls-rprx-vision-udp443" => true,
            _ => return Err(Invalid::BadField),
        },
        _ => false,
    };
    let protocol = Protocol::Vless {
        uuid: parse_uuid(&decode_percent(&p.user))?,
        vision,
        encryption: p.query.get("encryption").filter(|e| *e != "none").map(str::to_owned),
    };
    Node::new(&p.name, &p.host, p.port()?, protocol, tls(&p, "none")?, transport)
}

pub fn trojan(rest: &str) -> Result<Node, Invalid> {
    let p = Parts::parse(rest)?;
    let protocol = Protocol::Trojan { password: decode_percent(&p.user) };
    Node::new(&p.name, &p.host, p.port()?, protocol, tls(&p, "tls")?, link_transport(&p)?)
}
