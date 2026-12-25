// SPDX-License-Identifier: GPL-3.0-or-later
//! Developer tool for scripts/two-core.ps1. Reads one server link per line from stdin and
//! writes config.json (and xray.json) to a folder. Never prints a link.
//! Usage: gen_config <out-dir> <core-dir> <api-port> <secret> <first-socks-port>
use std::io::Read;
use tunvia_core::config::{build, choose, xhttp_count, Input, Loopback, Mode};
use tunvia_core::ipc::Options;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, core, api_port, secret, first_port] = args.as_slice() else { return Err("five arguments needed".into()) };
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
    let parsed = tunvia_core::subscription::parse(text.as_bytes());
    for reason in &parsed.skipped {
        println!("skipped one link: {}", reason.reason());
    }
    let (nodes, _) = choose(&parsed.nodes, None);
    let first: u16 = first_port.parse().map_err(|_| "bad port")?;
    let xhttp: Vec<Loopback> = (0..xhttp_count(&nodes))
        .map(|i| Loopback { port: first + i as u16, user: "tunvia".into(), password: secret.clone() })
        .collect();
    let core_paths = [format!("{core}\\sing-box.exe"), format!("{core}\\xray.exe")];
    let built = build(&Input {
        nodes: &nodes,
        selected: None,
        mode: Mode::Tun { options: Options::default(), core_paths: &core_paths },
        api_port: api_port.parse().map_err(|_| "bad port")?,
        api_secret: secret,
        xhttp: &xhttp,
    })
    .map_err(|e| format!("{e:?}"))?;
    let write = |name: &str, v: &serde_json::Value| {
        std::fs::write(std::path::Path::new(out).join(name), v.to_string()).map_err(|e| e.to_string())
    };
    write("config.json", &built.sing_box)?;
    if let Some(x) = &built.xray {
        write("xray.json", x)?;
    }
    println!("servers: {}, using Xray: {}", nodes.len(), xhttp.len());
    Ok(())
}
