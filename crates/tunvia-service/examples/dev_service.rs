// SPDX-License-Identifier: GPL-3.0-or-later
//! Development only: the service's supervisor and pipe in a normal process, without a TUN
//! adapter. "Connected" here means the server works; no traffic of this PC is redirected.
//! Usage: dev_service <core-dir> <data-dir> <path-of-tunvia.exe>
use tunvia_service::cores::{Env, SING_BOX_SHA256, XRAY_SHA256};
use tunvia_service::{pipe, supervisor, win};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [core_dir, data_dir, app] = args.as_slice() else { return Err(std::io::Error::other("three paths needed")) };
    let env = Env {
        core_dir: core_dir.clone(),
        data_dir: data_dir.clone(),
        sing_box_sha256: SING_BOX_SHA256.into(),
        xray_sha256: XRAY_SHA256.into(),
        tun: false,
    };
    let me = win::owner_of(&std::env::current_exe()?)?;
    let config = pipe::Config {
        name: r"\\.\pipe\tunvia-ipc-dev".into(),
        clients: vec![app.clone()],
        sddl: format!("{}(A;;0x12019f;;;{me})", pipe::Config::installed()?.sddl),
    };
    pipe::serve(config, supervisor::start(env)).await
}
