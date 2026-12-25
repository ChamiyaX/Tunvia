// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshot tests. Every config is also checked by the real cores when
//! scripts/fetch-core.ps1 has been run. UPDATE_SNAPSHOTS=1 rewrites the snapshots;
//! REQUIRE_CORES=1 (used in CI) fails when a core is missing.
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use tunvia_core::config::{build, choose, xhttp_count, Built, Input, Loopback, Mode, MAX_XHTTP};
use tunvia_core::host::{applies, HostOverride, Sha256Value, Trust};
use tunvia_core::ipc::{ConnectionMode, Dns, Options, RouteMode, Stack};
use tunvia_core::links::parse_link;
use tunvia_core::node::{Node, Tls};
use tunvia_core::rules::{AppsMode, Rules};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn node(kind: &str, case: &str) -> Node {
    let text = std::fs::read_to_string(root().join(format!("fixtures/links/{kind}.json"))).unwrap();
    parse_link(&serde_json::from_str::<HashMap<String, String>>(&text).unwrap()[case]).unwrap()
}

fn make(nodes: &[Node], options: Options) -> Built {
    let xhttp: Vec<Loopback> = (0..xhttp_count(nodes))
        .map(|i| Loopback { port: 41000 + i as u16, user: "RANDOM_USER".into(), password: "RANDOM_PASSWORD".into() })
        .collect();
    let paths = [r"C:\Program Files\Tunvia\sing-box.exe".to_owned(), r"C:\Program Files\Tunvia\xray.exe".to_owned()];
    build(&Input {
        nodes,
        selected: None,
        mode: Mode::connection(options, &paths),
        api_port: 19090,
        api_secret: "RANDOM_SECRET",
        xhttp: &xhttp,
    })
    .unwrap()
}

fn core(name: &str) -> Option<PathBuf> {
    let path = root().join(format!("src-tauri/binaries/{name}-x86_64-pc-windows-msvc.exe"));
    let found = path.exists();
    assert!(found || std::env::var_os("REQUIRE_CORES").is_none(), "{name} is missing");
    found.then_some(path)
}

fn check(name: &str, built: &Built) {
    let mut all = serde_json::json!({ "sing_box": built.sing_box });
    if let Some(x) = &built.xray {
        all["xray"] = x.clone();
    }
    let file = root().join(format!("fixtures/configs/{name}.json"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&file, serde_json::to_string_pretty(&all).unwrap() + "\n").unwrap();
    }
    let saved = std::fs::read_to_string(&file).unwrap_or_else(|_| panic!("no snapshot for {name}"));
    assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), all, "snapshot {name}");

    let dir = std::env::temp_dir().join(format!("tunvia-check-{}-{name}", std::process::id()));
    std::fs::create_dir_all(dir.join("rules")).unwrap();
    for f in ["geosite-category-ads-all.srs", "geoip-lk.srs"] {
        std::fs::copy(root().join("resources/rules").join(f), dir.join("rules").join(f)).unwrap();
    }
    let run = |exe: Option<PathBuf>, config: &Value, args: &[&str]| {
        let Some(exe) = exe else { return };
        std::fs::write(dir.join("c.json"), config.to_string()).unwrap();
        let out = Command::new(exe).args(args).current_dir(&dir).output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{name}: {text}");
        // Xray calls the VMess and Trojan protocols themselves deprecated. That is not about our syntax.
        let ours = |l: &&str| !l.contains("The feature Trojan") && !l.contains("The feature VMess");
        let left: String = text.lines().filter(ours).collect::<Vec<_>>().join("\n").to_lowercase();
        assert!(!left.contains("deprecat") && !left.contains("removed"), "{name}: {left}");
    };
    run(core("sing-box"), &built.sing_box, &["check", "-c", "c.json", "-D", "."]);
    if let Some(x) = &built.xray {
        run(core("xray"), x, &["run", "-test", "-c", "c.json"]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_protocol() {
    for kind in ["vless", "vmess", "trojan", "ss", "hysteria2", "tuic", "xhttp"] {
        for case in ["normal", "minimal", "ipv6", "unicode"] {
            check(&format!("{kind}-{case}"), &make(&[node(kind, case)], Options::default()));
        }
    }
}

#[test]
fn route_modes() {
    let nodes = [node("vless", "normal"), node("xhttp", "normal"), node("ss", "normal")];
    for (name, route, block_ads) in [
        ("everything", RouteMode::Everything, false),
        ("everything-ads", RouteMode::Everything, true),
        ("smart", RouteMode::Smart, false),
        ("smart-ads", RouteMode::Smart, true),
    ] {
        check(&format!("route-{name}"), &make(&nodes, Options { route, block_ads, ..Options::default() }));
    }
    let o = Options { strict_route: false, stack: Stack::Gvisor, ..Options::default() };
    check("route-compatibility", &make(&nodes, o));
}

/// The user's own apps, sites and name service (SPEC 6.10).
#[test]
fn own_rules() {
    let nodes = [node("vless", "normal"), node("xhttp", "normal")];
    let rules = |apps_mode| Rules {
        apps_mode,
        apps: vec!["chrome.exe".into(), "My App (x64).exe".into()],
        direct: vec!["bank.example".into()],
        blocked: vec!["ads.example".into()],
    };
    let with = |o: Options| make(&nodes, o);
    check("rules-only", &with(Options { rules: rules(AppsMode::Only), dns: Dns::Quad9, ..Options::default() }));
    let smart = Options { route: RouteMode::Smart, block_ads: true, ..Options::default() };
    check("rules-except", &with(Options { rules: rules(AppsMode::Except), dns: Dns::Adguard, ..smart.clone() }));
    check(
        "rules-proxy",
        &with(Options { mode: ConnectionMode::Proxy, rules: rules(AppsMode::Only), dns: Dns::Google, ..smart }),
    );
    // "Only these apps" without any app must not switch the VPN off for everybody.
    let nobody = Rules { apps_mode: AppsMode::Only, ..Rules::default() };
    assert_eq!(with(Options { rules: nobody, ..Options::default() }).sing_box, with(Options::default()).sing_box);
}

/// Without a TUN, nothing may reach beyond this PC and no adapter may appear.
#[test]
fn proxy_modes() {
    let nodes = [node("vless", "normal"), node("xhttp", "normal")];
    for (name, mode, route, block_ads) in [
        ("everything", ConnectionMode::Proxy, RouteMode::Everything, false),
        ("smart-ads", ConnectionMode::SystemProxy, RouteMode::Smart, true),
    ] {
        let built = make(&nodes, Options { mode, proxy_port: 2081, route, block_ads, ..Options::default() });
        check(&format!("proxy-{name}"), &built);
        let inbounds = built.sing_box["inbounds"].as_array().unwrap();
        assert_eq!(inbounds.len(), 1);
        assert_eq!(inbounds[0]["type"], "mixed");
        assert_eq!(inbounds[0]["listen"], "127.0.0.1");
        assert_eq!(inbounds[0]["listen_port"], 2081);
    }
}

/// Every row of "What works with what", with each field alone and all three.
#[test]
fn custom_host_matrix() {
    let plain = |link: &str| parse_link(link).unwrap();
    let u = "bf000d23-0752-40b4-affe-68f7707a9661";
    let rows = [
        ("ws-tls", node("vless", "normal")),
        ("ws-tls-nohost", plain(&format!("vless://{u}@server.example.com:443?type=ws&security=tls&path=/a"))),
        ("httpupgrade-tls", node("vmess", "unicode")),
        (
            "http-tls",
            plain(&format!("vless://{u}@server.example.com:443?type=http&security=tls&host=server.example.com")),
        ),
        ("ws-plain", plain(&format!("vless://{u}@server.example.com:80?type=ws&path=/a&host=server.example.com"))),
        ("grpc-tls", node("vmess", "ipv6")),
        ("xhttp-tls", node("xhttp", "normal")),
        ("tcp-tls", node("trojan", "minimal")),
        ("reality", node("vless", "unicode")),
        ("hysteria2", node("hysteria2", "normal")),
        ("tuic", node("tuic", "normal")),
        ("shadowsocks", node("ss", "normal")),
    ];
    let some = |s: &str| Some(s.to_owned());
    for (row, base) in rows {
        let a = applies(&base);
        let original = make(std::slice::from_ref(&base), Options::default());
        for (what, sni, host, address) in [
            ("sni", some("sni.example.net"), None, None),
            ("host", None, some("host.example.net"), None),
            ("address", None, None, some("192.0.2.9")),
            ("all", some("sni.example.net"), some("host.example.net"), some("192.0.2.9")),
        ] {
            let mut n = base.clone();
            n.host_override = Some(HostOverride {
                sni: sni.clone(),
                host: host.clone(),
                address: address.clone(),
                trust: Trust::Normal,
            });
            n.validate().unwrap();
            let built = make(&[n], Options::default());
            check(&format!("host-{row}-{what}"), &built);
            let text = format!("{}{:?}", built.sing_box, built.xray);
            assert_eq!(text.contains("sni.example.net"), sni.is_some() && a.sni, "{row}/{what} sni");
            assert_eq!(text.contains("host.example.net"), host.is_some() && a.host, "{row}/{what} host");
            assert_eq!(text.contains("192.0.2.9"), address.is_some(), "{row}/{what} address");
            assert!(!text.contains("\"insecure\""), "{row}/{what} must never become insecure");
        }
        // Reset: the original values return exactly.
        let mut n = base.clone();
        n.host_override = Some(HostOverride::default());
        assert_eq!(make(&[n], Options::default()).sing_box, original.sing_box);
    }
}

#[test]
fn trust_settings() {
    let pin = Sha256Value([9; 32]);
    let with = |mut n: Node, trust: Trust| {
        n.host_override = Some(HostOverride { sni: Some("sni.example.net".into()), trust, ..Default::default() });
        n
    };
    let ws = node("vless", "normal");
    check("trust-pinned", &make(&[with(ws.clone(), Trust::Pinned { sha256: pin })], Options::default()));
    check("trust-unverified", &make(&[with(ws, Trust::Unverified)], Options::default()));
    let x = node("xhttp", "normal");
    let built = make(&[with(x.clone(), Trust::PinnedCertificate { sha256: pin })], Options::default());
    check("trust-xhttp-pinned", &built);
    // Asking Xray to skip checking still gives a full check.
    let built = make(&[with(x, Trust::Unverified)], Options::default());
    let tls = &built.xray.unwrap()["outbounds"][0]["streamSettings"]["tlsSettings"];
    assert_eq!(tls["verifyPeerCertByName"], "xhttp.example.com");
}

#[test]
fn empty_host_keeps_the_original_name() {
    let mut n = node("vmess", "unicode");
    if let tunvia_core::node::Transport::HttpUpgrade { host, .. } = &mut n.transport {
        *host = None;
    }
    n.host_override = Some(HostOverride { sni: Some("sni.example.net".into()), ..Default::default() });
    let built = make(&[n], Options::default());
    let out = &built.sing_box["outbounds"][2];
    assert_eq!(out["transport"]["host"], "vm.example.com");
    assert_eq!(out["tls"]["server_name"], "sni.example.net");
}

#[test]
fn many_xhttp_servers() {
    let base = node("xhttp", "minimal");
    let nodes: Vec<Node> = (0..70).map(|i| Node { id: format!("x{i}"), ..base.clone() }).collect();
    let (kept, left_out) = choose(&nodes, Some("x69"));
    assert_eq!((kept.len(), left_out), (MAX_XHTTP, 20));
    assert!(kept.iter().any(|n| n.id == "x69"));
    let (kept, left_out) = choose(&nodes, None);
    assert_eq!((kept.len(), left_out), (MAX_XHTTP, 20));
    check("xhttp-many", &make(&kept[..3], Options::default()));
}

#[test]
fn user_text_never_reaches_tags() {
    let mut n = node("vless", "normal");
    n.name = "../../proxies/evil".into();
    let built = make(&[n], Options::default());
    assert!(!built.sing_box.to_string().contains("evil"));
}

#[test]
fn probe_config() {
    let inbound = Loopback { port: 42000, user: "RANDOM_USER".into(), password: "RANDOM_PASSWORD".into() };
    let mut n = node("vless", "minimal");
    n.tls = Some(Tls::default());
    let built = build(&Input {
        nodes: &[n],
        selected: None,
        mode: Mode::Probe { inbound: &inbound },
        api_port: 19090,
        api_secret: "RANDOM_SECRET",
        xhttp: &[],
    })
    .unwrap();
    assert!(!built.sing_box.to_string().contains("\"tun\""));
    check("probe", &built);
}
