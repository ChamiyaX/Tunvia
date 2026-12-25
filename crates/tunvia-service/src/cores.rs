// SPDX-License-Identifier: GPL-3.0-or-later
//! Starting and stopping sing-box and Xray (SPEC 6.3 and 6.7).
use crate::core_api::Api;
use crate::logbuf::{strip_colour, LogBuf};
use crate::win::{self, Job};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio::time::{sleep, timeout, Instant};
use tunvia_core::config::{build, xhttp_count, Input, Loopback, Mode};
use tunvia_core::ipc::{ConnectionMode, Options};
use tunvia_core::node::Node;
use tunvia_core::problem::ProblemKind;

/// SHA-256 of the programs inside the archives pinned in scripts/fetch-core.ps1.
pub const SING_BOX_SHA256: &str = "8f30682ee198855440d2a7fe070d5d3653793b2d01bb8c85eea88f93bbe7c8b9";
pub const XRAY_SHA256: &str = "ae822a90c80378365c4656b6606b3f226d36aa7cd4c1255c37fb8f031fcab3eb";

const RULE_FILES: [&str; 2] = ["geosite-category-ads-all.srs", "geoip-lk.srs"];
/// Waits before each restart after an unexpected exit.
pub const RESTART_DELAYS: [u64; 3] = [1, 3, 9];
pub const STABLE_AFTER: Duration = Duration::from_secs(5 * 60);

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Fixed for the life of the service. Nothing here can come from a client.
#[derive(Clone)]
pub struct Env {
    pub core_dir: PathBuf,
    pub data_dir: PathBuf,
    pub sing_box_sha256: String,
    pub xray_sha256: String,
    /// Always true in the service. Tests use a core without a TUN adapter.
    pub tun: bool,
}

impl Env {
    pub fn installed() -> io::Result<Self> {
        Ok(Self {
            core_dir: win::install_dir()?,
            data_dir: win::data_dir()?,
            sing_box_sha256: SING_BOX_SHA256.into(),
            xray_sha256: XRAY_SHA256.into(),
            tun: true,
        })
    }

    pub fn sing_box(&self) -> PathBuf {
        self.core_dir.join("sing-box.exe")
    }

    pub fn xray(&self) -> PathBuf {
        self.core_dir.join("xray.exe")
    }

    /// SPEC 7, rule 2: checked before every start.
    pub fn verify(&self, exe: &Path) -> bool {
        let want = if *exe == self.xray() { &self.xray_sha256 } else { &self.sing_box_sha256 };
        win::file_sha256(exe).is_ok_and(|h| h == *want)
    }
}

/// Unredacted lines, used in memory by the Test button and then dropped.
pub type RawLog = Arc<Mutex<Vec<String>>>;

pub enum Kind {
    Connection(Options),
    Probe,
}

pub struct Running {
    pub api: Api,
    pub inbound: Option<Loopback>,
    sing_box: Child,
    xray: Option<Keeper>,
    job: Arc<Job>,
}

/// `taken` is the user's own proxy port, which must not be handed out either.
fn free_ports(count: usize, taken: Option<u16>) -> io::Result<Vec<u16>> {
    // All held open together, so no port is handed out twice.
    let _taken = taken.map(|p| std::net::TcpListener::bind(("127.0.0.1", p))).transpose()?;
    let held: Vec<_> = (0..count).map(|_| std::net::TcpListener::bind("127.0.0.1:0")).collect::<Result<_, _>>()?;
    held.iter().map(|l| Ok(l.local_addr()?.port())).collect()
}

fn loopback(port: u16) -> io::Result<Loopback> {
    Ok(Loopback { port, user: win::random_hex(8)?, password: win::random_hex(32)? })
}

fn command(exe: &Path, dir: &Path) -> Command {
    let mut c = Command::new(exe);
    // Nothing from the service's own environment can change how a core behaves.
    c.env_clear();
    for key in ["SystemRoot", "windir", "SystemDrive"] {
        if let Some(v) = std::env::var_os(key) {
            c.env(key, v);
        }
    }
    c.env("TEMP", dir).env("TMP", dir);
    c.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
        .kill_on_drop(true);
    c
}

fn follow(source: &'static str, stream: impl AsyncRead + Unpin + Send + 'static, log: LogBuf, raw: Option<RawLog>) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).split(b'\n');
        while let Ok(Some(line)) = lines.next_segment().await {
            let line = String::from_utf8_lossy(&line);
            match &raw {
                Some(raw) => {
                    let mut raw = raw.lock().unwrap_or_else(PoisonError::into_inner);
                    if raw.len() < 2000 {
                        raw.push(strip_colour(&line));
                    }
                }
                None => log.push(source, &line),
            }
        }
    });
}

fn spawn(
    source: &'static str,
    exe: &Path,
    dir: &Path,
    args: &[&str],
    job: &Job,
    log: &LogBuf,
    raw: Option<&RawLog>,
) -> io::Result<Child> {
    let mut child = command(exe, dir).args(args).spawn()?;
    if let Some(handle) = child.raw_handle() {
        // On failure the child is killed by kill_on_drop.
        job.assign(handle)?;
    }
    if let Some(s) = child.stdout.take() {
        follow(source, s, log.clone(), raw.cloned());
    }
    if let Some(s) = child.stderr.take() {
        follow(source, s, log.clone(), raw.cloned());
    }
    Ok(child)
}

/// Runs a core's own config check.
async fn check(exe: &Path, dir: &Path, args: &[&str], log: &LogBuf) -> Result<(), ProblemKind> {
    let run = command(exe, dir).args(args).output();
    match timeout(Duration::from_secs(20), run).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            for line in String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).lines() {
                log.push("check", line);
            }
            Err(ProblemKind::CoreCrashed)
        }
        Ok(Err(e)) => {
            log.push("service", &format!("cannot run the config check: {e}"));
            Err(ProblemKind::CoreBlocked)
        }
        Err(_) => Err(ProblemKind::CoreCrashed),
    }
}

/// Keeps Xray running. sing-box and every normal server stay up while Xray restarts.
struct Keeper {
    task: AbortHandle,
    failed: oneshot::Receiver<()>,
}

impl Keeper {
    fn start(env: Env, dir: PathBuf, job: Arc<Job>, log: LogBuf, raw: Option<RawLog>) -> io::Result<Self> {
        const ARGS: [&str; 4] = ["run", "-c", "xray.json", "-format=json"];
        let exe = env.xray();
        let mut child = spawn("xray", &exe, &dir, &ARGS, &job, &log, raw.as_ref())?;
        let (tx, failed) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut failures = 0;
            loop {
                let started = Instant::now();
                let _ = child.wait().await;
                if started.elapsed() > STABLE_AFTER {
                    failures = 0;
                }
                loop {
                    let Some(delay) = RESTART_DELAYS.get(failures) else {
                        let _ = tx.send(());
                        return;
                    };
                    log.push("service", "xray stopped, restarting it");
                    failures += 1;
                    sleep(Duration::from_secs(*delay)).await;
                    if !env.verify(&exe) {
                        continue;
                    }
                    if let Ok(c) = spawn("xray", &exe, &dir, &ARGS, &job, &log, raw.as_ref()) {
                        child = c;
                        break;
                    }
                }
            }
        });
        Ok(Self { task: task.abort_handle(), failed })
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn wait_for_port(port: u16, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return true;
        }
        sleep(Duration::from_millis(50)).await;
    }
    false
}

impl Running {
    /// Writes the configs into `dir`, checks them and starts what is needed.
    pub async fn start(
        env: &Env,
        dir: &Path,
        nodes: &[Node],
        selected: Option<&str>,
        kind: Kind,
        log: &LogBuf,
        raw: Option<RawLog>,
    ) -> Result<Self, ProblemKind> {
        let blocked = |what: &str, e: io::Error| {
            log.push("service", &format!("{what}: {e}"));
            ProblemKind::CoreBlocked
        };
        let count = xhttp_count(nodes);
        let (sing_exe, xray_exe) = (env.sing_box(), env.xray());
        let verified = {
            let (env, a, b) = (env.clone(), sing_exe.clone(), xray_exe.clone());
            tokio::task::spawn_blocking(move || env.verify(&a) && (count == 0 || env.verify(&b))).await
        };
        if !verified.unwrap_or(false) {
            log.push("service", "a core program is missing or was changed");
            return Err(ProblemKind::CoreBlocked);
        }

        let proxy_port = match &kind {
            Kind::Connection(o) if o.mode != ConnectionMode::Vpn => Some(o.proxy_port),
            _ => None,
        };
        if let Some(port) = proxy_port {
            if let Err(e) = std::net::TcpListener::bind(("127.0.0.1", port)) {
                log.push("service", &format!("the proxy port cannot be used: {e}"));
                return Err(ProblemKind::PortInUse);
            }
        }
        let ports = free_ports(count + 2, proxy_port).map_err(|e| blocked("no free port", e))?;
        let make = || -> io::Result<_> {
            let xhttp = ports[2..].iter().map(|p| loopback(*p)).collect::<io::Result<Vec<_>>>()?;
            Ok((win::random_hex(32)?, loopback(ports[1])?, xhttp))
        };
        let (secret, inbound, xhttp) = make().map_err(|e| blocked("no random numbers", e))?;
        let core_paths = [sing_exe.to_string_lossy().into_owned(), xray_exe.to_string_lossy().into_owned()];
        let probe = matches!(kind, Kind::Probe);
        let mode = match kind {
            // Without permission for a TUN (tests), VPN mode becomes a probe.
            Kind::Connection(o) if env.tun || o.mode != ConnectionMode::Vpn => Mode::connection(o, &core_paths),
            _ => Mode::Probe { inbound: &inbound },
        };
        let built = build(&Input { nodes, selected, mode, api_port: ports[0], api_secret: &secret, xhttp: &xhttp })
            .map_err(|_| ProblemKind::CoreCrashed)?;

        let write = || -> io::Result<()> {
            // A remembered choice would point at the wrong server: tags are numbered per connection.
            let _ = std::fs::remove_file(dir.join("cache.db"));
            if !probe {
                std::fs::create_dir_all(dir.join("rules"))?;
                for f in RULE_FILES {
                    std::fs::copy(env.core_dir.join("rules").join(f), dir.join("rules").join(f))?;
                }
            }
            std::fs::write(dir.join("config.json"), built.sing_box.to_string())?;
            if let Some(x) = &built.xray {
                std::fs::write(dir.join("xray.json"), x.to_string())?;
            }
            Ok(())
        };
        write().map_err(|e| blocked("cannot write the config", e))?;

        check(&sing_exe, dir, &["check", "-c", "config.json", "-D", "."], log).await?;
        let job = Arc::new(Job::new().map_err(|e| blocked("no job object", e))?);
        let mut xray = None;
        if built.xray.is_some() {
            check(&xray_exe, dir, &["run", "-test", "-c", "xray.json", "-format=json"], log).await?;
            let keeper = Keeper::start(env.clone(), dir.to_path_buf(), job.clone(), log.clone(), raw.clone())
                .map_err(|e| blocked("cannot start xray", e))?;
            xray = Some(keeper);
            if !wait_for_port(ports[2], Duration::from_secs(5)).await {
                return Err(ProblemKind::CoreCrashed);
            }
        }
        let args = ["run", "-c", "config.json", "-D", "."];
        let mut sing_box = spawn("sing-box", &sing_exe, dir, &args, &job, log, raw.as_ref())
            .map_err(|e| blocked("cannot start sing-box", e))?;

        let api = Api::new(ports[0], secret).map_err(|_| ProblemKind::CoreCrashed)?;
        let end = Instant::now() + Duration::from_secs(10);
        while !api.ready().await {
            if Instant::now() > end || !matches!(sing_box.try_wait(), Ok(None)) {
                return Err(ProblemKind::CoreCrashed);
            }
            sleep(Duration::from_millis(100)).await;
        }
        Ok(Self { api, inbound: (probe || !env.tun).then_some(inbound), sing_box, xray, job })
    }

    /// Returns when sing-box has ended, or when Xray cannot be kept running.
    pub async fn ended(&mut self) -> Ended {
        match &mut self.xray {
            None => {
                let _ = self.sing_box.wait().await;
                Ended::SingBox
            }
            Some(keeper) => tokio::select! {
                _ = self.sing_box.wait() => Ended::SingBox,
                Ok(()) = &mut keeper.failed => Ended::XrayGaveUp,
            },
        }
    }

    /// sing-box first, then Xray. Anything still alive after three seconds is ended.
    /// Returns whether sing-box closed by itself when asked.
    pub async fn stop(mut self) -> bool {
        let mut clean_exit = false;
        if let Some(pid) = self.sing_box.id() {
            let sent = tokio::task::spawn_blocking(move || win::send_ctrl_break(pid)).await;
            if matches!(sent, Ok(Ok(()))) {
                let ended = timeout(Duration::from_secs(3), self.sing_box.wait()).await;
                clean_exit = matches!(ended, Ok(Ok(status)) if status.success());
            }
        }
        drop(self.xray.take());
        self.job.kill();
        let _ = timeout(Duration::from_secs(2), self.sing_box.wait()).await;
        // Files in the folder stay locked until every process is really gone.
        for _ in 0..100 {
            if self.job.is_empty() {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
        clean_exit
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    SingBox,
    XrayGaveUp,
}

/// Removes files that hold server details.
pub fn clean(dir: &Path) {
    for f in ["config.json", "xray.json", "cache.db"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
}
