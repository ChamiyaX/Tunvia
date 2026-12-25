// SPDX-License-Identifier: GPL-3.0-or-later
use proptest::prelude::*;
use std::collections::HashMap;
use tunvia_core::host::{applies, can_apply, HostOverride};
use tunvia_core::ipc::{body_len, decode_request, encode, MessageError, Options, Request, MAX_MESSAGE};
use tunvia_core::links::parse_link;
use tunvia_core::node::{engine, Engine, Invalid, Node, Protocol, Transport, XhttpMode};
use tunvia_core::subscription::{self, parse_title, parse_update_hours, Usage};

const NAME: &str = "ශ්\u{200d}රී ලංකා 🇱🇰";

fn fixture(path: &str) -> String {
    std::fs::read_to_string(format!("{}/../../fixtures/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn links(kind: &str) -> HashMap<String, String> {
    serde_json::from_str(&fixture(&format!("links/{kind}.json"))).unwrap()
}

fn node(kind: &str, case: &str) -> Node {
    parse_link(&links(kind)[case]).unwrap_or_else(|e| panic!("{kind}/{case}: {e:?}"))
}

#[test]
fn every_kind_has_the_required_cases() {
    for kind in ["vless", "vmess", "trojan", "ss", "hysteria2", "tuic", "xhttp"] {
        let all = links(kind);
        for case in ["normal", "minimal", "ipv6", "unicode"] {
            let n = node(kind, case);
            n.validate().unwrap();
            assert!(!n.name.is_empty());
            let json = serde_json::to_string(&n).unwrap();
            assert_eq!(serde_json::from_str::<Node>(&json).unwrap(), n);
        }
        assert!(node(kind, "ipv6").server.starts_with("2001:db8::"));
        assert_eq!(node(kind, "unicode").name, NAME, "{kind}");
        assert!(parse_link(&all["broken"]).is_err(), "{kind}");
    }
}

#[test]
fn vless_fields() {
    let n = node("vless", "normal");
    assert_eq!((n.name.as_str(), n.server.as_str(), n.port), ("Singapore 1", "server.example.com", 443));
    assert_eq!(
        n.transport,
        Transport::Ws { path: "/ws".into(), host: Some("cdn.example.com".into()), early_data: Some(2048) }
    );
    let n = node("vless", "unicode");
    assert!(matches!(n.protocol, Protocol::Vless { vision: true, .. }));
    assert_eq!(n.tls.unwrap().reality.unwrap().short_id, "6ba85179e30d4fc2");
    assert!(node("vless", "minimal").tls.is_none());
}

#[test]
fn other_fields() {
    assert!(matches!(node("trojan", "normal").protocol, Protocol::Trojan { password } if password == "p@ss/word"));
    assert!(node("trojan", "minimal").tls.is_some());
    assert!(node("trojan", "unicode").not_verified());
    assert!(matches!(node("ss", "normal").protocol, Protocol::Shadowsocks { password, .. } if password == "pass:word"));
    match node("hysteria2", "normal").protocol {
        Protocol::Hysteria2 { port_ranges, obfs_password, .. } => {
            assert_eq!(port_ranges.len(), 2);
            assert_eq!(obfs_password.as_deref(), Some("hidden"));
        }
        p => panic!("{p:?}"),
    }
    assert_eq!(node("hysteria2", "minimal").port, 443);
    assert_eq!(node("vmess", "minimal").port, 80);
}

#[test]
fn xhttp_fields() {
    let n = node("xhttp", "normal");
    assert_eq!(engine(&n), Engine::Xray);
    let Transport::Xhttp { mode, extra, path, .. } = n.transport else { panic!() };
    assert_eq!((mode, path.as_str()), (XhttpMode::Auto, "/x"));
    assert_eq!(extra.x_padding_bytes.unwrap().to, 1000);
    assert_eq!(extra.xmux.unwrap().max_concurrency.unwrap().from, 16);
    let all = links("xhttp");
    for case in ["download_settings", "unknown_extra"] {
        assert_eq!(parse_link(&all[case]), Err(Invalid::AdvancedXhttp), "{case}");
    }
    assert_eq!(parse_link(&all["broken"]), Err(Invalid::NeedsTls));
}

#[test]
fn id_uses_original_values_only() {
    let a = node("vless", "normal");
    let mut b = a.clone();
    b.host_override = Some(HostOverride { sni: Some("custom.example.net".into()), ..Default::default() });
    assert_eq!(a.id, b.id);
    let renamed = links("vless")["normal"].replace("Singapore", "Other");
    assert_eq!(parse_link(&renamed).unwrap().id, a.id);
}

#[test]
fn one_broken_line_still_gives_nineteen_servers() {
    for file in ["plain.txt", "base64.txt"] {
        let parsed = subscription::parse(fixture(&format!("subscriptions/{file}")).as_bytes());
        assert_eq!((parsed.nodes.len(), parsed.skipped.len()), (19, 1), "{file}");
    }
}

#[test]
fn sing_box_json_reads_outbounds_only() {
    let parsed = subscription::parse(fixture("subscriptions/sing-box.json").as_bytes());
    assert_eq!((parsed.nodes.len(), parsed.skipped.len()), (3, 2));
    let text = serde_json::to_string(&parsed.nodes).unwrap();
    assert!(!text.contains("evil") && !text.contains("C:"));
}

#[test]
fn same_address_with_different_paths_stays_two_servers() {
    let line = |p: &str| format!("trojan://password@a.example.com:443?type=ws&path=%2F{p}");
    let body = [line("a"), line("b"), line("a")].join("\n");
    let parsed = subscription::parse(body.as_bytes());
    assert_eq!(parsed.nodes.len(), 2);
    assert_ne!(parsed.nodes[0].id, parsed.nodes[1].id);
}

#[test]
fn headers() {
    let u = Usage::parse("upload=100; download=200; total=1000; expire=2000000000").unwrap();
    assert_eq!((u.used, u.total, u.expire), (300, Some(1000), Some(2_000_000_000)));
    assert!(!u.is_over(1_900_000_000));
    assert!(u.is_over(2_000_000_000));
    assert!(Usage::parse("upload=5;download=5;total=10").unwrap().is_over(0));
    assert!(!Usage::parse("upload=5; download=5; total=0; expire=0").unwrap().is_over(i64::MAX));
    assert!(Usage::parse("nonsense").is_none());
    assert_eq!(parse_title("base64:4La94LaC4Laa4LeP").as_deref(), Some("ලංකා"));
    assert_eq!(parse_title(" Plain ").as_deref(), Some("Plain"));
    assert_eq!(parse_update_hours(None), 12);
    assert_eq!(parse_update_hours(Some("0.5")), 1);
    assert_eq!(parse_update_hours(Some("-1")), 12);
}

#[test]
fn override_applicability() {
    let any = HostOverride { sni: Some("a.example".into()), ..Default::default() };
    assert!(!can_apply(&node("ss", "normal"), &any));
    assert!(can_apply(&node("vless", "normal"), &any));
    let a = applies(&node("vless", "unicode"));
    assert!(a.sni && a.sni_warning && !a.host);
    let a = applies(&node("vless", "ipv6")); // gRPC
    assert!(a.sni && !a.host);
}

// SPEC 7, rules 1 and 5.
#[test]
fn requests_reject_unknown_fields() {
    let good = Request::Connect { nodes: vec![node("vless", "normal")], selected: None, options: Options::default() };
    let text = serde_json::to_string(&good).unwrap();
    assert_eq!(decode_request(text.as_bytes()).unwrap(), good);
    // Adds an extra field to every object in the message, one object at a time.
    for (i, _) in text.match_indices('{') {
        let bad = format!("{}\"path\":\"C:\\\\evil.exe\",{}", &text[..=i], &text[i + 1..]);
        let bad = bad.replace(",}", "}");
        assert_eq!(decode_request(bad.as_bytes()), Err(MessageError::Malformed), "{bad}");
    }
    for name in ["Disconnect", "Diagnostics"] {
        assert!(decode_request(format!("{{\"type\":\"{name}\"}}").as_bytes()).is_ok());
        let bad = format!("{{\"type\":\"{name}\",\"path\":\"x\"}}");
        assert_eq!(decode_request(bad.as_bytes()), Err(MessageError::Malformed));
    }
}

#[test]
fn message_limits() {
    assert_eq!(body_len((MAX_MESSAGE as u32 + 1).to_le_bytes()), Err(MessageError::TooLarge));
    assert_eq!(body_len([0; 4]), Err(MessageError::Malformed));
    assert_eq!(body_len(5u32.to_le_bytes()), Ok(5));
    let base = node("ss", "normal");
    let nodes: Vec<Node> = (0..2001).map(|i| Node { id: format!("a{i}"), ..base.clone() }).collect();
    let bytes = serde_json::to_vec(&Request::TestLatency { nodes }).unwrap();
    assert_eq!(decode_request(&bytes), Err(MessageError::TooManyServers));
    let mut bad = base;
    bad.server = "a b".into();
    let bytes = encode(&Request::TestNode { node: Box::new(bad) }).unwrap();
    assert_eq!(decode_request(&bytes[4..]), Err(MessageError::InvalidServer));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn random_text_never_panics(s in "\\PC{0,200}", which in 0usize..7) {
        let scheme = tunvia_core::links::SCHEMES[which];
        let _ = parse_link(&s);
        let _ = parse_link(&format!("{scheme}{s}"));
        let _ = subscription::parse(s.as_bytes());
        let _ = tunvia_core::host::normalize_host(&s);
        let _ = tunvia_core::redact::redact(&s);
        let _ = Usage::parse(&s);
        let _ = parse_title(&s);
    }

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = subscription::parse(&b);
        let _ = decode_request(&b);
    }

    #[test]
    fn damaged_links_never_panic(kind in 0usize..7, case in 0usize..4, at in 0usize..400, c in any::<char>()) {
        let kind = ["vless", "vmess", "trojan", "ss", "hysteria2", "tuic", "xhttp"][kind];
        let case = ["normal", "minimal", "ipv6", "unicode"][case];
        let mut chars: Vec<char> = links(kind)[case].chars().collect();
        let at = at % chars.len();
        chars[at] = c;
        let text: String = chars.into_iter().collect();
        if let Ok(n) = parse_link(&text) {
            prop_assert!(n.validate().is_ok());
        }
    }
}
