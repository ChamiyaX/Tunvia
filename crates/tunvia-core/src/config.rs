// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds the sing-box 1.14 and Xray configs (SPEC 6.2, 6.6 and 6.7).
use crate::host::{effective, Effective, Trust};
use crate::ipc::{ConnectionMode, Dns, Options, RouteMode, Stack};
use crate::node::{
    engine, Congestion, Engine, Node, NumRange, Protocol, Tls, Transport, UdpRelay, XhttpExtra, XhttpMode,
};
use crate::rules::{app_pattern, AppsMode};
use serde_json::{json, Map, Value};
use std::net::IpAddr;

pub const MAX_XHTTP: usize = 50;
pub const TUN_NAME: &str = "Tunvia";
pub const DELAY_URL: &str = "https://www.gstatic.com/generate_204";

/// A loopback listener with its own random credentials.
#[derive(Debug, Clone)]
pub struct Loopback {
    pub port: u16,
    pub user: String,
    pub password: String,
}

pub enum Mode<'a> {
    /// The real connection. `core_paths` are the installed core programs.
    Tun { options: Options, core_paths: &'a [String] },
    /// A real connection without a TUN: a local HTTP and SOCKS proxy on `options.proxy_port`.
    Proxy { options: Options },
    /// A short-lived core for tests: no TUN, only a local SOCKS port.
    Probe { inbound: &'a Loopback },
}

impl<'a> Mode<'a> {
    pub fn connection(options: Options, core_paths: &'a [String]) -> Self {
        match options.mode {
            ConnectionMode::Vpn => Self::Tun { options, core_paths },
            ConnectionMode::SystemProxy | ConnectionMode::Proxy => Self::Proxy { options },
        }
    }
}

pub struct Input<'a> {
    pub nodes: &'a [Node],
    /// None = automatic.
    pub selected: Option<&'a str>,
    pub mode: Mode<'a>,
    pub api_port: u16,
    pub api_secret: &'a str,
    /// One per XHTTP server that is kept; see [`choose`].
    pub xhttp: &'a [Loopback],
}

#[derive(Debug)]
pub struct Built {
    pub sing_box: Value,
    /// Present only when an XHTTP server is in use.
    pub xray: Option<Value>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BuildError {
    NoServers,
    /// `xhttp` has fewer entries than there are XHTTP servers.
    MissingPorts,
}

pub fn tag(index: usize) -> String {
    format!("n-{}", index + 1)
}

/// Applies the limit on XHTTP servers, always keeping the selected one.
/// Returns the servers to use and how many were left out.
pub fn choose(nodes: &[Node], selected: Option<&str>) -> (Vec<Node>, usize) {
    let is_xhttp = |n: &Node| engine(n) == Engine::Xray;
    let selected_is_xhttp = nodes.iter().any(|n| is_xhttp(n) && Some(n.id.as_str()) == selected);
    let mut room = if selected_is_xhttp { MAX_XHTTP - 1 } else { MAX_XHTTP };
    let kept: Vec<Node> = nodes
        .iter()
        .filter(|n| {
            if !is_xhttp(n) || Some(n.id.as_str()) == selected {
                return true;
            }
            let keep = room > 0;
            room = room.saturating_sub(1);
            keep
        })
        .cloned()
        .collect();
    let left_out = nodes.len() - kept.len();
    (kept, left_out)
}

pub fn xhttp_count(nodes: &[Node]) -> usize {
    nodes.iter().filter(|n| engine(n) == Engine::Xray).count()
}

pub fn build(input: &Input) -> Result<Built, BuildError> {
    if input.nodes.is_empty() {
        return Err(BuildError::NoServers);
    }
    let mut ports = input.xhttp.iter();
    let mut servers = Vec::new();
    let mut xray_in = Vec::new();
    let mut xray_out = Vec::new();
    let mut xray_rules = Vec::new();
    let mut xhttp_names: Vec<String> = Vec::new();

    for (i, node) in input.nodes.iter().enumerate() {
        let real = effective(node);
        match engine(node) {
            Engine::SingBox => servers.push(outbound(node, &real, &tag(i))),
            Engine::Xray => {
                let port = ports.next().ok_or(BuildError::MissingPorts)?;
                let (inbound, out) = (format!("in-{}", i + 1), format!("out-{}", i + 1));
                servers.push(json!({
                    "type": "socks", "tag": tag(i), "version": "5",
                    "server": "127.0.0.1", "server_port": port.port,
                    "username": port.user, "password": port.password
                }));
                xray_in.push(json!({
                    "tag": inbound, "listen": "127.0.0.1", "port": port.port, "protocol": "socks",
                    "settings": {
                        "auth": "password", "udp": true, "ip": "127.0.0.1",
                        "users": [{ "user": port.user, "pass": port.password }]
                    }
                }));
                xray_out.push(xray_outbound(node, &real, &out));
                xray_rules.push(json!({ "inboundTag": [inbound], "outboundTag": out }));
                if real.server.parse::<IpAddr>().is_err() && !xhttp_names.contains(&real.server) {
                    xhttp_names.push(real.server);
                }
            }
        }
    }

    let tags: Vec<String> = (0..input.nodes.len()).map(tag).collect();
    let default = input
        .selected
        .and_then(|id| input.nodes.iter().position(|n| n.id == id))
        .map_or_else(|| "auto".to_owned(), tag);
    let mut choices = vec!["auto".to_owned()];
    choices.extend(tags.iter().cloned());

    let mut outbounds = vec![
        json!({
            "type": "selector", "tag": "proxy", "outbounds": choices, "default": default,
            "interrupt_exist_connections": true
        }),
        json!({
            "type": "urltest", "tag": "auto", "outbounds": tags,
            "url": DELAY_URL, "interval": "5m", "tolerance": 50
        }),
    ];
    outbounds.extend(servers);
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));

    let mut root = match &input.mode {
        Mode::Tun { options, core_paths } => connection_sections(options, true, core_paths, &xhttp_names),
        Mode::Proxy { options } => connection_sections(options, false, &[], &xhttp_names),
        Mode::Probe { inbound } => probe_sections(inbound),
    };
    root.insert("outbounds".into(), Value::Array(outbounds));
    root.insert(
        "experimental".into(),
        json!({
            "cache_file": { "enabled": true, "path": "cache.db" },
            "clash_api": {
                "external_controller": format!("127.0.0.1:{}", input.api_port),
                "secret": input.api_secret,
                "access_control_allow_origin": ["http://127.0.0.1"]
            }
        }),
    );
    if matches!(input.mode, Mode::Probe { .. }) {
        // Two cores must never share one cache file.
        if let Some(e) = root.get_mut("experimental").and_then(Value::as_object_mut) {
            e.remove("cache_file");
        }
    }

    // At "warning" Xray does not say why a connection failed, and the Test button needs that.
    let level = if matches!(input.mode, Mode::Probe { .. }) { "info" } else { "warning" };
    let xray = (!xray_in.is_empty()).then(|| {
        json!({
            "log": { "logLevel": level, "access": "none" },
            "inbounds": xray_in,
            "outbounds": xray_out,
            "routing": { "rules": xray_rules }
        })
    });
    Ok(Built { sing_box: Value::Object(root), xray })
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn connection_sections(o: &Options, tun: bool, core_paths: &[String], xhttp_names: &[String]) -> Map<String, Value> {
    let smart = o.route == RouteMode::Smart;
    let mut dns_rules = Vec::new();
    if !xhttp_names.is_empty() {
        dns_rules.push(json!({ "domain": xhttp_names, "action": "route", "server": "dns-local" }));
    }
    // A site and everything under it, but not other names that only end the same.
    let sites = |list: &[String]| {
        let under: Vec<String> = list.iter().map(|s| format!(".{s}")).collect();
        json!({ "domain": list, "domain_suffix": under })
    };
    let with = |mut rule: Value, action: Value| {
        if let (Some(rule), Value::Object(action)) = (rule.as_object_mut(), action) {
            rule.extend(action);
        }
        rule
    };
    if !o.rules.blocked.is_empty() {
        dns_rules.push(with(sites(&o.rules.blocked), json!({ "action": "reject" })));
    }
    if !o.rules.direct.is_empty() {
        dns_rules.push(with(sites(&o.rules.direct), json!({ "action": "route", "server": "dns-local" })));
    }
    let mut rules = Vec::new();
    if !core_paths.is_empty() {
        // First, or Xray's own traffic goes back into the TUN and loops for ever. sing-box.exe
        // is listed too, so a short-lived test core reaches its server directly.
        rules.push(json!({ "process_path": core_paths, "action": "route", "outbound": "direct" }));
    }
    rules.push(json!({ "action": "sniff" }));
    if tun {
        rules.push(json!({ "protocol": "dns", "action": "hijack-dns" }));
    }
    rules.push(json!({ "ip_is_private": true, "action": "route", "outbound": "direct" }));
    if !o.rules.blocked.is_empty() {
        rules.push(with(sites(&o.rules.blocked), json!({ "action": "reject" })));
    }
    let mut sets = Vec::new();
    let set = |tag: &str, file: &str| json!({ "type": "local", "tag": tag, "format": "binary", "path": format!("rules/{file}") });
    if o.block_ads {
        rules.push(json!({ "rule_set": ["ads"], "action": "reject" }));
        sets.push(set("ads", "geosite-category-ads-all.srs"));
    }
    if !o.rules.direct.is_empty() {
        rules.push(with(sites(&o.rules.direct), json!({ "action": "route", "outbound": "direct" })));
    }
    if tun && o.rules.apps_in_use() != AppsMode::All {
        let only = o.rules.apps_in_use() == AppsMode::Only;
        let mut apps: Vec<String> = o.rules.apps.iter().map(|a| app_pattern(a)).collect();
        if only {
            // The helper's own check has to travel the same way as the chosen apps.
            apps.push(app_pattern("tunvia-service.exe"));
        }
        let mut rule = json!({ "process_path_regex": apps, "action": "route", "outbound": "direct" });
        if only {
            rule["invert"] = json!(true);
        }
        rules.push(rule);
    }
    if smart {
        dns_rules.push(json!({ "domain_suffix": [".lk"], "action": "route", "server": "dns-local" }));
        rules.push(json!({ "domain_suffix": [".lk"], "action": "route", "outbound": "direct" }));
        if !tun {
            // A proxy is given names, and the next rule needs addresses.
            rules.push(json!({ "action": "resolve" }));
        }
        rules.push(json!({ "rule_set": ["geoip-lk"], "action": "route", "outbound": "direct" }));
        sets.push(set("geoip-lk", "geoip-lk.srs"));
    }
    let inbound = if tun {
        json!({
            "type": "tun", "tag": "tun-in", "interface_name": TUN_NAME,
            "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
            "mtu": 1500, "auto_route": true, "strict_route": o.strict_route,
            "stack": match o.stack { Stack::Mixed => "mixed", Stack::Gvisor => "gvisor" }
        })
    } else {
        // Loopback only, or other people on the network could use the connection.
        json!({ "type": "mixed", "tag": "proxy-in", "listen": "127.0.0.1", "listen_port": o.proxy_port })
    };
    object(json!({
        "log": { "level": "info", "timestamp": true },
        "dns": {
            "servers": [
                dns_remote(o.dns),
                { "type": "local", "tag": "dns-local" }
            ],
            "rules": dns_rules,
            "final": "dns-remote",
            "strategy": "ipv4_only"
        },
        "inbounds": [inbound],
        "route": {
            "rules": rules, "rule_set": sets, "final": "proxy",
            "auto_detect_interface": true, "default_domain_resolver": "dns-local"
        }
    }))
}

/// Named by address, so that no other lookup is needed first.
fn dns_remote(dns: Dns) -> Value {
    let server = match dns {
        Dns::Cloudflare => "1.1.1.1",
        Dns::Google => "8.8.8.8",
        Dns::Quad9 => "9.9.9.9",
        Dns::Adguard => "94.140.14.14",
    };
    json!({ "type": "https", "tag": "dns-remote", "server": server, "detour": "proxy" })
}

fn probe_sections(inbound: &Loopback) -> Map<String, Value> {
    object(json!({
        "log": { "level": "debug", "timestamp": true },
        "dns": { "servers": [{ "type": "local", "tag": "dns-local" }], "strategy": "ipv4_only" },
        "inbounds": [{
            "type": "socks", "tag": "probe-in", "listen": "127.0.0.1", "listen_port": inbound.port,
            "users": [{ "username": inbound.user, "password": inbound.password }]
        }],
        "route": { "final": "proxy", "auto_detect_interface": true, "default_domain_resolver": "dns-local" }
    }))
}

fn outbound(node: &Node, real: &Effective, tag: &str) -> Value {
    let mut o = object(json!({
        "type": node.protocol.tag(), "tag": tag, "server": real.server, "server_port": node.port
    }));
    let mut set = |k: &str, v: Value| {
        o.insert(k.into(), v);
    };
    match &node.protocol {
        Protocol::Vless { uuid, vision, .. } => {
            set("uuid", json!(uuid));
            if *vision {
                set("flow", json!("xtls-rprx-vision"));
            }
        }
        Protocol::Vmess { uuid, alter_id, security } => {
            set("uuid", json!(uuid));
            set("security", json!(security));
            set("alter_id", json!(alter_id));
        }
        Protocol::Trojan { password } => set("password", json!(password)),
        Protocol::Shadowsocks { method, password } => {
            set("method", json!(method));
            set("password", json!(password));
        }
        Protocol::Hysteria2 { password, obfs_password, port_ranges } => {
            set("password", json!(password));
            if let Some(p) = obfs_password {
                set("obfs", json!({ "type": "salamander", "password": p }));
            }
            if !port_ranges.is_empty() {
                let ports: Vec<String> = port_ranges.iter().map(|r| format!("{}:{}", r.from, r.to)).collect();
                set("server_ports", json!(ports));
            }
        }
        Protocol::Tuic { uuid, password, congestion_control, udp_relay_mode } => {
            set("uuid", json!(uuid));
            set("password", json!(password));
            let cc = match congestion_control {
                Congestion::Cubic => "cubic",
                Congestion::NewReno => "new_reno",
                Congestion::Bbr => "bbr",
            };
            set("congestion_control", json!(cc));
            set(
                "udp_relay_mode",
                json!(match udp_relay_mode {
                    UdpRelay::Native => "native",
                    UdpRelay::Quic => "quic",
                }),
            );
        }
    }
    if let Some(t) = &node.tls {
        set("tls", tls(node, t, real));
    }
    if let Some(t) = transport(&node.transport, real) {
        set("transport", t);
    }
    Value::Object(o)
}

fn tls(node: &Node, t: &Tls, real: &Effective) -> Value {
    let mut o = object(json!({ "enabled": true, "server_name": real.server_name }));
    let upgrade = matches!(node.transport, Transport::Ws { .. } | Transport::HttpUpgrade { .. });
    // An HTTP upgrade only exists in HTTP/1.1; offering h2 here breaks the connection.
    let alpn: Vec<&str> =
        t.alpn.iter().map(String::as_str).filter(|a| !upgrade || !matches!(*a, "h2" | "h3")).collect();
    if !alpn.is_empty() {
        o.insert("alpn".into(), json!(alpn));
    } else if matches!(node.protocol, Protocol::Tuic { .. }) {
        o.insert("alpn".into(), json!(["h3"]));
    }
    if let Some(r) = &t.reality {
        // Reality checks the server with its own key, so pins do not apply.
        o.insert("reality".into(), json!({ "enabled": true, "public_key": r.public_key, "short_id": r.short_id }));
    } else {
        match real.trust {
            Trust::Pinned { sha256 } => {
                o.insert("certificate_public_key_sha256".into(), json!([sha256.to_base64()]));
            }
            Trust::Unverified => {
                o.insert("insecure".into(), json!(true));
            }
            Trust::Normal | Trust::PinnedCertificate { .. } => {
                if t.insecure {
                    o.insert("insecure".into(), json!(true));
                }
            }
        }
    }
    if !node.protocol.is_quic() {
        let f = t.fingerprint.as_deref().unwrap_or("chrome");
        o.insert("utls".into(), json!({ "enabled": true, "fingerprint": f }));
    }
    Value::Object(o)
}

fn transport(t: &Transport, real: &Effective) -> Option<Value> {
    let host = real.host.as_deref();
    Some(match t {
        Transport::Tcp {} | Transport::Xhttp { .. } => return None,
        Transport::Ws { path, early_data, .. } => {
            let mut o = object(json!({ "type": "ws", "path": path }));
            if let Some(h) = host {
                o.insert("headers".into(), json!({ "Host": h }));
            }
            if let Some(n) = early_data {
                o.insert("max_early_data".into(), json!(n));
                o.insert("early_data_header_name".into(), json!("Sec-WebSocket-Protocol"));
            }
            Value::Object(o)
        }
        Transport::Grpc { service_name } => json!({ "type": "grpc", "service_name": service_name }),
        Transport::Http { path, hosts } => {
            // A link may list several hosts; an override replaces them all.
            let hosts: Vec<&str> = match host {
                Some(h) if hosts.first().map(String::as_str) != Some(h) => vec![h],
                _ => hosts.iter().map(String::as_str).collect(),
            };
            json!({ "type": "http", "path": path, "host": hosts })
        }
        Transport::HttpUpgrade { path, .. } => {
            let mut o = object(json!({ "type": "httpupgrade", "path": path }));
            if let Some(h) = host {
                o.insert("host".into(), json!(h));
            }
            Value::Object(o)
        }
    })
}

fn xray_outbound(node: &Node, real: &Effective, tag: &str) -> Value {
    let (protocol, settings) = match &node.protocol {
        Protocol::Vless { uuid, encryption, .. } => (
            "vless",
            json!({ "address": real.server, "port": node.port, "id": uuid,
                    "encryption": encryption.as_deref().unwrap_or("none") }),
        ),
        Protocol::Vmess { uuid, security, .. } => {
            ("vmess", json!({ "address": real.server, "port": node.port, "id": uuid, "security": security }))
        }
        Protocol::Trojan { password } => {
            ("trojan", json!({ "address": real.server, "port": node.port, "password": password }))
        }
        // validate() refuses XHTTP for every other protocol.
        _ => ("blackhole", json!({})),
    };
    let mut stream = object(json!({ "network": "xhttp" }));
    if let Some(t) = &node.tls {
        let fingerprint = t.fingerprint.as_deref().unwrap_or("chrome");
        if let Some(r) = &t.reality {
            stream.insert("security".into(), json!("reality"));
            stream.insert(
                "realitySettings".into(),
                json!({ "serverName": real.server_name, "fingerprint": fingerprint,
                        "publicKey": r.public_key, "shortId": r.short_id }),
            );
        } else {
            let mut o = object(json!({ "serverName": real.server_name, "fingerprint": fingerprint }));
            if !t.alpn.is_empty() {
                o.insert("alpn".into(), json!(t.alpn));
            }
            match real.trust {
                Trust::PinnedCertificate { sha256 } => {
                    o.insert("pinnedPeerCertSha256".into(), json!(sha256.to_hex()));
                }
                // Still a full check, against the name the certificate was issued for.
                _ if real.custom_sni => {
                    o.insert("verifyPeerCertByName".into(), json!(real.original_name));
                }
                _ => {}
            }
            stream.insert("security".into(), json!("tls"));
            stream.insert("tlsSettings".into(), Value::Object(o));
        }
    } else {
        stream.insert("security".into(), json!("none"));
    }
    if let Transport::Xhttp { path, mode, extra, .. } = &node.transport {
        let mut o = xhttp_extra(extra);
        o.insert("path".into(), json!(path));
        if let Some(h) = &real.host {
            o.insert("host".into(), json!(h));
        }
        let mode = match mode {
            XhttpMode::Auto => "auto",
            XhttpMode::PacketUp => "packet-up",
            XhttpMode::StreamUp => "stream-up",
            XhttpMode::StreamOne => "stream-one",
        };
        o.insert("mode".into(), json!(mode));
        stream.insert("xhttpSettings".into(), Value::Object(o));
    }
    json!({ "tag": tag, "protocol": protocol, "settings": settings, "streamSettings": stream })
}

fn xhttp_extra(e: &XhttpExtra) -> Map<String, Value> {
    fn put(o: &mut Map<String, Value>, key: &str, r: Option<NumRange>) {
        if let Some(r) = r {
            o.insert(key.into(), json!(format!("{}-{}", r.from, r.to)));
        }
    }
    let mut o = Map::new();
    put(&mut o, "xPaddingBytes", e.x_padding_bytes);
    put(&mut o, "scMaxEachPostBytes", e.sc_max_each_post_bytes);
    put(&mut o, "scMinPostsIntervalMs", e.sc_min_posts_interval_ms);
    if let Some(b) = e.no_grpc_header {
        o.insert("noGRPCHeader".into(), json!(b));
    }
    if let Some(b) = e.no_sse_header {
        o.insert("noSSEHeader".into(), json!(b));
    }
    if let Some(x) = &e.xmux {
        let mut m = Map::new();
        put(&mut m, "maxConcurrency", x.max_concurrency);
        put(&mut m, "maxConnections", x.max_connections);
        put(&mut m, "cMaxReuseTimes", x.c_max_reuse_times);
        put(&mut m, "hMaxRequestTimes", x.h_max_request_times);
        put(&mut m, "hMaxReusableSecs", x.h_max_reusable_secs);
        if let Some(n) = x.h_keep_alive_period {
            m.insert("hKeepAlivePeriod".into(), json!(n));
        }
        o.insert("xmux".into(), Value::Object(m));
    }
    o
}
