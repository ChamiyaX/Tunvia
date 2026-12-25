// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the real cores against real servers on 127.0.0.1. No TUN adapter and no
//! administrator rights. Needs scripts/fetch-core.ps1 and an internet connection.
#![cfg(windows)]
use base64::Engine;
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Receiver;
use tunvia_core::host::{HostOverride, Sha256Value, Trust};
use tunvia_core::ipc::{ConnectionMode, Event, NodeTestResult, Options, State};
use tunvia_core::links::parse_link;
use tunvia_core::node::Node;
use tunvia_core::problem::ProblemKind;
use tunvia_service::cores::{Env, SING_BOX_SHA256, XRAY_SHA256};
use tunvia_service::logbuf::LogBuf;
use tunvia_service::probe::test_node;
use tunvia_service::supervisor::{self, Command as Do};

const U: &str = "bf000d23-0752-40b4-affe-68f7707a9661";
const NO_WINDOW: u32 = 0x0800_0000;

struct Lab {
    dir: PathBuf,
    env: Env,
    servers: Vec<Child>,
    ports: Vec<u16>,
    key_pin: Sha256Value,
    cert_pin: Sha256Value,
    reality_public: String,
}

impl Drop for Lab {
    fn drop(&mut self) {
        for s in &mut self.servers {
            let _ = s.kill();
            let _ = s.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sha256(data: &[u8]) -> Sha256Value {
    use sha2::Digest;
    Sha256Value(sha2::Sha256::digest(data).into())
}

fn run(exe: &Path, args: &[&str]) -> String {
    let out = Command::new(exe).args(args).creation_flags(NO_WINDOW).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn between(text: &str, from: &str, to: &str) -> String {
    let start = text.find(from).unwrap();
    let end = text[start..].find(to).unwrap() + start + to.len();
    text[start..end].to_owned()
}

impl Lab {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = std::env::temp_dir().join(format!("tunvia-lab-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (core_dir, data_dir, server_dir) = (dir.join("core"), dir.join("data"), dir.join("server"));
        for d in [&core_dir.join("rules"), &data_dir, &server_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        for core in ["sing-box", "xray"] {
            let from = root.join(format!("src-tauri/binaries/{core}-x86_64-pc-windows-msvc.exe"));
            std::fs::copy(&from, core_dir.join(format!("{core}.exe"))).expect("run scripts/fetch-core.ps1 first");
            std::fs::copy(&from, server_dir.join(format!("{core}.exe"))).unwrap();
        }
        for f in ["geosite-category-ads-all.srs", "geoip-lk.srs"] {
            std::fs::copy(root.join("resources/rules").join(f), core_dir.join("rules").join(f)).unwrap();
        }
        let env = Env {
            core_dir,
            data_dir,
            sing_box_sha256: SING_BOX_SHA256.into(),
            xray_sha256: XRAY_SHA256.into(),
            tun: false,
        };

        let sing = server_dir.join("sing-box.exe");
        let pair = run(&sing, &["generate", "tls-keypair", "real.example.com"]);
        let key = between(&pair, "-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----");
        let cert = between(&pair, "-----BEGIN CERTIFICATE-----", "-----END CERTIFICATE-----");
        let body: String = cert.lines().filter(|l| !l.starts_with('-')).map(str::trim).collect();
        let der = base64::engine::general_purpose::STANDARD.decode(body).unwrap();
        let (_, parsed) = x509_parser::parse_x509_certificate(&der).unwrap();
        let key_pin = sha256(parsed.public_key().raw);
        let reality = run(&sing, &["generate", "reality-keypair"]);
        let field = |k: &str| reality.lines().find_map(|l| l.strip_prefix(k)).unwrap().trim().to_owned();

        // Windows reserves some ports for UDP only, so each port must be free for both.
        let (mut held, mut rejected) = (vec![], vec![]);
        while held.len() < 11 {
            let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = tcp.local_addr().unwrap().port();
            let udp = std::net::UdpSocket::bind(("127.0.0.1", port)).ok();
            held.push((tcp, udp, port));
            if held.last().unwrap().1.is_none() {
                rejected.extend(held.pop());
            }
        }
        let ports: Vec<u16> = held.iter().map(|h| h.2).collect();
        drop(rejected);
        drop(held);
        let tls = json!({ "enabled": true, "certificate": cert.lines().collect::<Vec<_>>(), "key": key.lines().collect::<Vec<_>>() });
        let tls_h3 = {
            let mut t = tls.clone();
            t["alpn"] = json!(["h3"]);
            t
        };
        let inbound = |i: usize, kind: &str, extra: Value| {
            let mut v =
                json!({ "type": kind, "tag": format!("in-{i}"), "listen": "127.0.0.1", "listen_port": ports[i] });
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        let config = json!({
            "log": { "level": "error" },
            "inbounds": [
                inbound(0, "vless", json!({ "users": [{ "uuid": U }], "tls": tls, "transport": { "type": "ws", "path": "/ws" } })),
                inbound(1, "vmess", json!({ "users": [{ "uuid": U }], "transport": { "type": "httpupgrade", "path": "/up" } })),
                inbound(2, "trojan", json!({ "users": [{ "password": "secret" }], "tls": tls, "transport": { "type": "grpc", "service_name": "svc" } })),
                inbound(3, "shadowsocks", json!({ "method": "aes-128-gcm", "password": "secret" })),
                inbound(4, "hysteria2", json!({ "users": [{ "password": "secret" }], "tls": tls_h3, "obfs": { "type": "salamander", "password": "hidden" } })),
                inbound(5, "tuic", json!({ "users": [{ "uuid": U, "password": "secret" }], "tls": tls_h3 })),
                inbound(6, "vless", json!({ "users": [{ "uuid": U, "flow": "xtls-rprx-vision" }], "tls": {
                    "enabled": true, "server_name": "www.microsoft.com",
                    "reality": { "enabled": true, "handshake": { "server": "www.microsoft.com", "server_port": 443 },
                                 "private_key": field("PrivateKey:"), "short_id": ["01"] } } })),
                inbound(7, "trojan", json!({ "users": [{ "password": "secret" }], "tls": tls })),
                inbound(8, "vmess", json!({ "users": [{ "uuid": U }], "tls": tls, "transport": { "type": "http", "path": "/h" } }))
            ],
            "outbounds": [{ "type": "direct" }]
        });
        std::fs::write(server_dir.join("s.json"), config.to_string()).unwrap();
        let cert_lines: Vec<&str> = cert.lines().collect();
        let key_lines: Vec<&str> = key.lines().collect();
        let x = |port: u16, stream: Value| {
            json!({
                "listen": "127.0.0.1", "port": port, "protocol": "vless",
                "settings": { "clients": [{ "id": U }], "decryption": "none" }, "streamSettings": stream
            })
        };
        let xray = json!({
            "log": { "logLevel": "error" },
            "inbounds": [
                x(ports[9], json!({ "network": "xhttp", "security": "tls", "xhttpSettings": { "path": "/x" },
                    "tlsSettings": { "certificates": [{ "certificate": cert_lines, "key": key_lines }] } })),
                x(ports[10], json!({ "network": "xhttp", "security": "reality", "xhttpSettings": { "path": "/x" },
                    "realitySettings": { "target": "www.microsoft.com:443", "serverNames": ["www.microsoft.com"],
                        "privateKey": field("PrivateKey:"), "shortIds": ["01"] } }))
            ],
            "outbounds": [{ "protocol": "freedom" }]
        });
        std::fs::write(server_dir.join("x.json"), xray.to_string()).unwrap();
        let start = |exe: &str, config: &str| {
            let log = std::fs::File::create(server_dir.join(format!("{exe}.log"))).unwrap();
            Command::new(server_dir.join(exe))
                .args(["run", "-c", config])
                .current_dir(&server_dir)
                .stdout(log.try_clone().unwrap())
                .stderr(Stdio::from(log))
                .creation_flags(NO_WINDOW)
                .spawn()
                .unwrap()
        };
        let servers = vec![start("sing-box.exe", "s.json"), start("xray.exe", "x.json")];
        let lab =
            Self { dir, env, servers, key_pin, cert_pin: sha256(&der), reality_public: field("PublicKey:"), ports };
        let end = Instant::now() + Duration::from_secs(15);
        for i in [0, 1, 2, 3, 6, 7, 8, 9, 10] {
            while std::net::TcpStream::connect(("127.0.0.1", lab.ports[i])).is_err() {
                assert!(Instant::now() < end, "server {i} did not start: {}", lab.server_log());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        lab
    }

    fn server_log(&self) -> String {
        ["sing-box.exe.log", "xray.exe.log"]
            .iter()
            .map(|f| std::fs::read_to_string(self.dir.join("server").join(f)).unwrap_or_default())
            .collect()
    }

    fn node(&self, link: &str, trust: Trust) -> Node {
        let mut n = parse_link(link).unwrap();
        n.host_override = Some(HostOverride { trust, ..Default::default() });
        n
    }

    fn ws(&self) -> Node {
        let link =
            format!("vless://{U}@127.0.0.1:{}?type=ws&security=tls&sni=real.example.com&path=/ws#ws", self.ports[0]);
        self.node(&link, Trust::Pinned { sha256: self.key_pin })
    }

    fn xhttp(&self) -> Node {
        let link = format!(
            "vless://{U}@127.0.0.1:{}?type=xhttp&security=tls&sni=real.example.com&path=/x#xhttp",
            self.ports[9]
        );
        self.node(&link, Trust::PinnedCertificate { sha256: self.cert_pin })
    }

    fn cores(&self) -> Vec<(String, u32)> {
        // Only processes started from this test's own folder.
        let script = format!(
            "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{}\\*' }} | ForEach-Object {{ \"$($_.Name) $($_.ProcessId)\" }}",
            self.env.core_dir.display()
        );
        run(Path::new("powershell"), &["-NoProfile", "-Command", &script])
            .lines()
            .filter_map(|l| l.trim().split_once(' ').map(|(n, p)| (n.to_owned(), p.parse().unwrap())))
            .collect()
    }

    fn end(&self, name: &str) {
        let (_, pid) = self.cores().into_iter().find(|(n, _)| n == name).expect("core is running");
        run(Path::new("taskkill"), &["/F", "/PID", &pid.to_string()]);
    }
}

async fn wait_for(rx: &mut Receiver<Event>, seconds: u64, mut want: impl FnMut(&Event) -> bool) -> Vec<Event> {
    let mut seen = vec![];
    let all = async {
        loop {
            let e = rx.recv().await.unwrap();
            let done = want(&e);
            if !matches!(e, Event::Traffic { .. }) {
                seen.push(e);
            }
            if done {
                return;
            }
        }
    };
    let ok = tokio::time::timeout(Duration::from_secs(seconds), all).await.is_ok();
    assert!(ok, "timed out after {seen:?}");
    seen
}

fn is_on(e: &Event) -> bool {
    matches!(e, Event::State { state: State::On { .. }, .. })
}
fn problem(e: &Event) -> Option<ProblemKind> {
    match e {
        Event::State { state: State::Problem { kind }, .. } => Some(*kind),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_protocol_works() {
    let lab = Lab::new("protocols");
    let p = &lab.ports;
    let pin = Trust::Pinned { sha256: lab.key_pin };
    let r = &lab.reality_public;
    let vmess = |o: Value| format!("vmess://{}", base64::engine::general_purpose::STANDARD.encode(o.to_string()));
    let nodes = [
        ("vless ws tls", lab.ws()),
        ("vmess httpupgrade", lab.node(&vmess(json!({ "add": "127.0.0.1", "port": p[1], "id": U, "net": "httpupgrade", "path": "/up" })), Trust::Normal)),
        ("trojan grpc tls", lab.node(&format!("trojan://secret@127.0.0.1:{}?type=grpc&serviceName=svc&sni=real.example.com", p[2]), pin)),
        ("shadowsocks", lab.node(&format!("ss://aes-128-gcm:secret@127.0.0.1:{}", p[3]), Trust::Normal)),
        ("hysteria2", lab.node(&format!("hy2://secret@127.0.0.1:{}?sni=real.example.com&obfs=salamander&obfs-password=hidden", p[4]), pin)),
        ("tuic", lab.node(&format!("tuic://{U}:secret@127.0.0.1:{}?sni=real.example.com", p[5]), pin)),
        ("vless reality vision", lab.node(&format!("vless://{U}@127.0.0.1:{}?security=reality&pbk={r}&sid=01&sni=www.microsoft.com&flow=xtls-rprx-vision", p[6]), Trust::Normal)),
        ("trojan tcp tls", lab.node(&format!("trojan://secret@127.0.0.1:{}?sni=real.example.com", p[7]), pin)),
        ("vmess http tls", lab.node(&vmess(json!({ "add": "127.0.0.1", "port": p[8], "id": U, "net": "h2", "path": "/h", "tls": "tls", "sni": "real.example.com" })), pin)),
        ("vless xhttp tls", lab.xhttp()),
        ("vless xhttp reality", lab.node(&format!("vless://{U}@127.0.0.1:{}?type=xhttp&security=reality&pbk={r}&sid=01&sni=www.microsoft.com&path=/x", p[10]), Trust::Normal)),
    ];
    let mut bad = vec![];
    for (name, node) in nodes {
        let log = LogBuf::default();
        let result = test_node(&lab.env, &node, &log).await;
        println!("{name}: {result:?}");
        if !matches!(result, NodeTestResult::Works { .. }) {
            bad.push(format!("{name}: {result:?} {}", log.text()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}\n{}", lab.server_log());
    assert!(lab.cores().is_empty(), "a core was left running");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(std::fs::read_dir(&lab.env.data_dir).unwrap().count(), 0, "test files were left behind");
}

#[tokio::test(flavor = "multi_thread")]
async fn custom_sni_and_failures() {
    let lab = Lab::new("sni");
    let log = LogBuf::default();
    let custom = |mut n: Node, trust: Trust| {
        n.host_override = Some(HostOverride { sni: Some("custom.example.net".into()), trust, ..Default::default() });
        n
    };
    let other = Sha256Value([1; 32]);
    let with_path = |mut n: Node| {
        if let tunvia_core::node::Transport::Ws { path, .. } = &mut n.transport {
            *path = "/wrong".into();
        }
        n
    };
    let mut closed = lab.ws();
    closed.port = 1;
    let mut not_tls = lab.ws();
    not_tls.port = lab.ports[1];
    let works = |r: NodeTestResult| matches!(r, NodeTestResult::Works { .. });
    let is = |want: NodeTestResult| move |r: NodeTestResult| r == want;
    type Check = Box<dyn Fn(NodeTestResult) -> bool>;
    let cases: Vec<(&str, Node, Check)> = vec![
        ("custom SNI with the right pin", custom(lab.ws(), Trust::Pinned { sha256: lab.key_pin }), Box::new(works)),
        (
            "custom SNI, other certificate",
            custom(lab.ws(), Trust::Pinned { sha256: other }),
            Box::new(is(NodeTestResult::CertificateMismatch)),
        ),
        ("custom SNI, no pin", custom(lab.ws(), Trust::Normal), Box::new(is(NodeTestResult::CertificateMismatch))),
        ("custom SNI, not verified", custom(lab.ws(), Trust::Unverified), Box::new(works)),
        (
            "XHTTP, right certificate pin",
            custom(lab.xhttp(), Trust::PinnedCertificate { sha256: lab.cert_pin }),
            Box::new(works),
        ),
        (
            "XHTTP, wrong certificate pin",
            custom(lab.xhttp(), Trust::PinnedCertificate { sha256: other }),
            Box::new(is(NodeTestResult::CertificateMismatch)),
        ),
        (
            "XHTTP is never unverified",
            custom(lab.xhttp(), Trust::Unverified),
            Box::new(is(NodeTestResult::CertificateMismatch)),
        ),
        ("wrong path", with_path(lab.ws()), Box::new(is(NodeTestResult::HostRefused))),
        ("closed port", closed, Box::new(is(NodeTestResult::AddressNotReached))),
        ("no TLS on that port", not_tls, Box::new(is(NodeTestResult::TlsFailed))),
    ];
    let mut bad = vec![];
    for (name, node, check) in cases {
        let result = test_node(&lab.env, &node, &log).await;
        println!("{name}: {result:?}");
        if !check(result) {
            bad.push(format!("{name}: {result:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}\n{}", log.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_life_cycle() {
    let lab = Lab::new("life");
    let service = supervisor::start(lab.env.clone());
    let (first, mut rx) = service.subscribe();
    assert_eq!(first, [Event::State { state: State::Off, attempt: 0 }]);
    let (ws, xhttp) = (lab.ws(), lab.xhttp());

    // Only a normal server: Xray must not run.
    service.send(Do::Connect { nodes: vec![ws.clone()], selected: None, options: Options::default() });
    let seen = wait_for(&mut rx, 25, is_on).await;
    assert!(seen.contains(&Event::State { state: State::Starting, attempt: 1 }), "{seen:?}");
    assert!(seen.contains(&Event::State { state: State::Checking, attempt: 1 }), "{seen:?}");
    let names = |lab: &Lab| {
        let mut n: Vec<String> = lab.cores().into_iter().map(|c| c.0).collect();
        n.sort();
        n
    };
    assert_eq!(names(&lab), ["sing-box.exe"]);
    wait_for(&mut rx, 10, |e| matches!(e, Event::Active { node_id, .. } if *node_id == ws.id)).await;

    // Both kinds of server.
    let both = vec![ws.clone(), xhttp.clone()];
    service.send(Do::Connect { nodes: both, selected: Some(ws.id.clone()), options: Options::default() });
    wait_for(&mut rx, 25, is_on).await;
    assert_eq!(names(&lab), ["sing-box.exe", "xray.exe"]);
    let sing_before = lab.cores().into_iter().find(|c| c.0 == "sing-box.exe");

    // Switching uses the control API and does not restart the core.
    service.send(Do::Select(Some(xhttp.id.clone())));
    wait_for(&mut rx, 10, |e| matches!(e, Event::Active { node_id, .. } if *node_id == xhttp.id)).await;
    assert_eq!(lab.cores().into_iter().find(|c| c.0 == "sing-box.exe"), sing_before);
    service.send(Do::TestLatency(vec![ws.clone(), xhttp.clone()]));
    for _ in 0..2 {
        wait_for(&mut rx, 10, |e| matches!(e, Event::Latency { ms: Some(_), .. })).await;
    }

    // Xray restarts alone.
    lab.end("xray.exe");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(names(&lab), ["sing-box.exe", "xray.exe"]);
    assert_eq!(lab.cores().into_iter().find(|c| c.0 == "sing-box.exe"), sing_before);
    assert!(matches!(service.subscribe().0[0], Event::State { state: State::On { .. }, .. }));

    // sing-box restarts by itself.
    lab.end("sing-box.exe");
    wait_for(&mut rx, 30, is_on).await;

    // Diagnostics hold no server details.
    let text = service.diagnostics().await;
    for secret in [U, "real.example.com", "secret"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }

    service.send(Do::Disconnect);
    let start = Instant::now();
    wait_for(&mut rx, 10, |e| matches!(e, Event::State { state: State::Off, .. })).await;
    println!("stopped in {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(3));
    let text = service.diagnostics().await;
    assert!(text.contains("sing-box closed cleanly"), "CTRL+BREAK did not stop the core: {text}");
    assert!(lab.cores().is_empty());
    assert!(!lab.env.data_dir.join("config.json").exists());
    service.shutdown().await;
}

/// The two modes without a TUN: a real program can use the proxy, and the numbers add up.
#[tokio::test(flavor = "multi_thread")]
async fn local_proxy_modes() {
    let lab = Lab::new("proxy");
    let service = supervisor::start(lab.env.clone());
    let (_, mut rx) = service.subscribe();
    let port = free_port();
    let on = |mode, node: Node| Do::Connect {
        nodes: vec![node],
        selected: None,
        options: Options { mode, proxy_port: port, ..Options::default() },
    };
    for (mode, node) in [(ConnectionMode::Proxy, lab.ws()), (ConnectionMode::SystemProxy, lab.xhttp())] {
        service.send(on(mode, node));
        wait_for(&mut rx, 25, is_on).await;
        for scheme in ["http", "socks5h"] {
            let proxy = reqwest::Proxy::all(format!("{scheme}://127.0.0.1:{port}")).unwrap();
            let http = reqwest::Client::builder().proxy(proxy).build().unwrap();
            let r = http.get("https://www.gstatic.com/generate_204").send().await.unwrap();
            assert_eq!(r.status().as_u16(), 204, "{mode:?} {scheme}");
        }
        // The totals never go down and include what was just sent.
        let mut last = 0;
        let counted = wait_for(&mut rx, 10, |e| {
            let Event::Traffic { down_bps, down_total, .. } = e else { return false };
            assert!(*down_total >= last && down_total >= down_bps);
            last = *down_total;
            last > 0
        });
        counted.await;
    }
    // The port must not be reachable from other PCs.
    let mine = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    if mine.connect("192.0.2.1:9").is_ok() {
        let ip = mine.local_addr().unwrap().ip();
        assert!(std::net::TcpStream::connect_timeout(&(ip, port).into(), Duration::from_secs(1)).is_err());
    }
    service.send(Do::Disconnect);
    wait_for(&mut rx, 10, |e| matches!(e, Event::State { state: State::Off, .. })).await;

    let _taken = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    service.send(on(ConnectionMode::Proxy, lab.ws()));
    let seen = wait_for(&mut rx, 10, |e| problem(e).is_some()).await;
    assert_eq!(problem(seen.last().unwrap()), Some(ProblemKind::PortInUse));
    assert!(lab.cores().is_empty());
    service.shutdown().await;
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_server_cancel_and_changed_core() {
    let lab = Lab::new("dead");
    let service = supervisor::start(lab.env.clone());
    let (_, mut rx) = service.subscribe();
    let mut dead = lab.ws();
    dead.port = 1;

    let start = Instant::now();
    service.send(Do::Connect { nodes: vec![dead.clone()], selected: None, options: Options::default() });
    let seen = wait_for(&mut rx, 20, |e| problem(e).is_some()).await;
    assert_eq!(problem(seen.last().unwrap()), Some(ProblemKind::ServerUnreachable));
    assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
    assert!(lab.cores().is_empty(), "a dead connection was left up");

    // Automatic choice skips the dead server.
    service.send(Do::Connect { nodes: vec![dead.clone(), lab.ws()], selected: None, options: Options::default() });
    wait_for(&mut rx, 25, is_on).await;

    // Cancelling while starting ends the core.
    service.send(Do::Connect { nodes: vec![dead], selected: None, options: Options::default() });
    wait_for(&mut rx, 10, |e| matches!(e, Event::State { state: State::Starting, .. })).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    service.send(Do::Disconnect);
    wait_for(&mut rx, 10, |e| matches!(e, Event::State { state: State::Off, .. })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(lab.cores().is_empty());

    // SPEC 7, rule 2: a changed program is refused, whichever core it is.
    for (exe, node) in [("xray.exe", lab.xhttp()), ("sing-box.exe", lab.ws())] {
        let path = lab.env.core_dir.join(exe);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.push(0);
        std::fs::write(&path, bytes).unwrap();
        service.send(Do::Connect { nodes: vec![node], selected: None, options: Options::default() });
        let seen = wait_for(&mut rx, 10, |e| problem(e).is_some()).await;
        assert_eq!(problem(seen.last().unwrap()), Some(ProblemKind::CoreBlocked), "{exe}");
        assert!(lab.cores().is_empty());
    }
    service.shutdown().await;
}
