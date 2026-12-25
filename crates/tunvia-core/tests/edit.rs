// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::path::Path;
use tunvia_core::edit::{Draft, DraftField, Network, Security};
use tunvia_core::links::parse_link;
use tunvia_core::node::{Node, Protocol, Transport};

const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const LINK: &str = "vless://bf000d23-0752-40b4-affe-68f7707a9661@server.example.com:443?type=ws&security=tls&path=/a&host=h.example.com&sni=s.example.com#Old";

fn fixtures() -> Vec<Node> {
    let mut all = vec![];
    for kind in ["vless", "vmess", "trojan", "ss", "hysteria2", "tuic", "xhttp"] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fixtures/links/{kind}.json"));
        let links: HashMap<String, String> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        all.extend(links.values().filter_map(|l| parse_link(l).ok()));
    }
    assert!(all.len() > 25);
    all
}

#[test]
fn saving_without_changes_changes_nothing() {
    for node in fixtures() {
        assert_eq!(Draft::of(&node).apply(&node), Ok(node));
    }
}

/// The window must never receive an ID or a password.
#[test]
fn a_draft_holds_no_secret() {
    for node in fixtures() {
        let draft = serde_json::to_value(Draft::of(&node)).unwrap();
        // Only the values: a fixture's password may equal the name of a field.
        let text: Vec<String> = draft.as_object().unwrap().values().map(ToString::to_string).collect();
        let text = text.join("\n");
        let secrets = match &node.protocol {
            Protocol::Vless { uuid, .. } | Protocol::Vmess { uuid, .. } => vec![uuid],
            Protocol::Trojan { password } | Protocol::Shadowsocks { password, .. } => vec![password],
            Protocol::Hysteria2 { password, obfs_password, .. } => {
                [Some(password), obfs_password.as_ref()].into_iter().flatten().collect()
            }
            Protocol::Tuic { uuid, password, .. } => vec![uuid, password],
        };
        for s in secrets.into_iter().filter(|s| s.len() > 3) {
            assert!(!text.contains(s.as_str()));
        }
    }
}

#[test]
fn changes_are_applied_and_the_id_stays() {
    let old = parse_link(LINK).unwrap();
    let mut d = Draft::of(&old);
    d.name = "New".into();
    d.server = " New.Example.com ".into();
    d.port = 8443;
    d.uuid = "11111111-2222-4333-8444-555555555555".into();
    d.path = "b".into();
    d.host = String::new();
    let new = d.apply(&old).unwrap();
    assert_eq!(
        (new.id.as_str(), new.name.as_str(), new.server.as_str(), new.port),
        (old.id.as_str(), "New", "new.example.com", 8443)
    );
    assert!(matches!(&new.protocol, Protocol::Vless { uuid, .. } if uuid.starts_with("11111111")));
    assert_eq!(new.transport, Transport::Ws { path: "/b".into(), host: None, early_data: None });

    // Another connection type and Reality.
    let mut d = Draft::of(&old);
    (d.network, d.security, d.vision) = (Network::Tcp, Security::Reality, true);
    (d.public_key, d.short_id) = (KEY.into(), "01ab".into());
    let new = d.apply(&old).unwrap();
    assert!(matches!(new.protocol, Protocol::Vless { vision: true, .. }));
    assert_eq!(new.tls.unwrap().reality.unwrap().short_id, "01ab");

    // Vision disappears where it cannot work, instead of breaking the server.
    d.network = Network::Grpc;
    assert!(matches!(d.apply(&old).unwrap().protocol, Protocol::Vless { vision: false, .. }));
}

#[test]
fn a_mistake_names_its_field() {
    let old = parse_link(LINK).unwrap();
    let tcp = parse_link("trojan://password@a.example.com:443").unwrap();
    let ss = parse_link("ss://aes-128-gcm:secret@b.example.com:8388").unwrap();
    let tuic = parse_link("tuic://bf000d23-0752-40b4-affe-68f7707a9661:secret@a.example.com:443").unwrap();
    type Change = fn(&mut Draft);
    let cases: [(&Node, Change, DraftField); 14] = [
        (&old, |d| d.server = "https://x/".into(), DraftField::Server),
        (&old, |d| d.port = 0, DraftField::Port),
        (&old, |d| d.port = 70_000, DraftField::Port),
        (&old, |d| d.uuid = "nonsense".into(), DraftField::Uuid),
        (&old, |d| d.sni = "bad name".into(), DraftField::Sni),
        (&old, |d| d.host = "bad host".into(), DraftField::Host),
        (&old, |d| d.path = "/a\nb".into(), DraftField::Path),
        (&old, |d| d.alpn = "x".repeat(40), DraftField::Alpn),
        (&old, |d| d.security = Security::Reality, DraftField::PublicKey),
        (&old, |d| (d.security, d.short_id) = (Security::Reality, "xyz".into()), DraftField::ShortId),
        (&old, |d| (d.network, d.security) = (Network::Xhttp, Security::None), DraftField::Security),
        (&tcp, |d| d.fingerprint = "nobody".into(), DraftField::Fingerprint),
        (&ss, |d| d.method = "2022-blake3-aes-128-gcm".into(), DraftField::Password),
        (&tuic, |d| d.uuid = "nonsense".into(), DraftField::Uuid),
    ];
    for (i, (node, change, field)) in cases.into_iter().enumerate() {
        let mut d = Draft::of(node);
        change(&mut d);
        assert_eq!(d.apply(node), Err(field), "case {i}");
    }
}

/// An edit can keep "don't check the certificate" from the link, but can never switch it on.
#[test]
fn editing_never_turns_checking_off() {
    let old = parse_link(LINK).unwrap();
    let mut d = Draft::of(&old);
    d.sni = "other.example.net".into();
    assert!(!d.apply(&old).unwrap().tls.unwrap().insecure);
    d.security = Security::None;
    let plain = d.apply(&old).unwrap();
    let mut d = Draft::of(&plain);
    d.security = Security::Tls;
    assert!(!d.apply(&plain).unwrap().tls.unwrap().insecure);
}
