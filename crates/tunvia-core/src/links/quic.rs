// SPDX-License-Identifier: GPL-3.0-or-later
//! Hysteria2 and TUIC links.
use super::stream::{alpn, sni};
use super::{decode_percent, parse_uuid, Parts};
use crate::node::{Congestion, Invalid, Node, PortRange, Protocol, Tls, Transport, UdpRelay};

fn tls(p: &Parts) -> Result<Option<Tls>, Invalid> {
    let q = &p.query;
    Ok(Some(Tls {
        sni: sni(q.any(&["sni", "peer"]))?,
        alpn: alpn(q.get("alpn")),
        insecure: q.flag(&["insecure", "allowinsecure", "allow_insecure"]),
        fingerprint: None,
        reality: None,
    }))
}

/// `443,5000-6000` → the first port, plus every range when there is more than one port.
fn ports(text: &str) -> Result<(u16, Vec<PortRange>), Invalid> {
    let one = |t: &str| t.trim().parse::<u16>().ok().filter(|p| *p != 0).ok_or(Invalid::BadPort);
    let mut ranges = Vec::new();
    for part in text.split(',') {
        let (from, to) = match part.split_once('-') {
            Some((a, b)) => (one(a)?, one(b)?),
            None => (one(part)?, one(part)?),
        };
        ranges.push(PortRange { from, to });
    }
    let first = ranges.first().ok_or(Invalid::BadPort)?.from;
    if ranges.len() == 1 && ranges[0].from == ranges[0].to {
        ranges.clear();
    }
    Ok((first, ranges))
}

pub fn hysteria2(rest: &str) -> Result<Node, Invalid> {
    // The password is optional, so "hy2://host:443" is valid.
    let head = rest.split(['?', '#', '/']).next().unwrap_or_default();
    let with_user;
    let rest = if head.contains('@') {
        rest
    } else {
        with_user = format!("@{rest}");
        &with_user
    };
    let p = Parts::parse(rest)?;
    let (port, mut port_ranges) = ports(if p.port.is_empty() { "443" } else { &p.port })?;
    if let Some(extra) = p.query.get("mport") {
        port_ranges = ports(extra)?.1;
    }
    let obfs_password = match p.query.get("obfs") {
        None | Some("none") => None,
        Some("salamander") => {
            Some(p.query.any(&["obfs-password", "obfs_password"]).ok_or(Invalid::BadCredential)?.to_owned())
        }
        Some(_) => return Err(Invalid::BadField),
    };
    if p.query.get("pinsha256").is_some() {
        // A pin made for another client's format cannot be honoured, and dropping a
        // security setting silently would be wrong.
        return Err(Invalid::BadField);
    }
    let protocol = Protocol::Hysteria2 { password: decode_percent(&p.user), obfs_password, port_ranges };
    Node::new(&p.name, &p.host, port, protocol, tls(&p)?, Transport::Tcp {})
}

pub fn tuic(rest: &str) -> Result<Node, Invalid> {
    let p = Parts::parse(rest)?;
    let user = decode_percent(&p.user);
    let (id, password) = user.split_once(':').ok_or(Invalid::BadCredential)?;
    if p.query.any(&["version", "v"]).is_some_and(|v| v != "5") {
        return Err(Invalid::UnsupportedProtocol);
    }
    let protocol = Protocol::Tuic {
        uuid: parse_uuid(id)?,
        password: password.to_owned(),
        congestion_control: match p.query.any(&["congestion_control", "congestion-control"]) {
            Some("bbr") => Congestion::Bbr,
            Some("new_reno") => Congestion::NewReno,
            _ => Congestion::Cubic,
        },
        udp_relay_mode: match p.query.any(&["udp_relay_mode", "udp-relay-mode"]) {
            Some("quic") => UdpRelay::Quic,
            _ => UdpRelay::Native,
        },
    };
    Node::new(&p.name, &p.host, p.port()?, protocol, tls(&p)?, Transport::Tcp {})
}
