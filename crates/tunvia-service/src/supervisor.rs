// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection state machine (SPEC 6.3). One task owns the state; everything else sends it
//! commands. Cancelling an attempt drops its future, and that ends its cores through the job.
use crate::core_api::client;
use crate::cores::{clean, Ended, Env, Kind, Running, RESTART_DELAYS, STABLE_AFTER};
use crate::logbuf::LogBuf;
use crate::{netwatch, probe};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio::time::{sleep, Instant};
use tunvia_core::config::{choose, tag};
use tunvia_core::ipc::{ConnectionMode, Event, Options, State};
use tunvia_core::node::Node;
use tunvia_core::problem::{clock_is_wrong, ProblemKind};

const CHECK_HOST: &str = "cp.cloudflare.com";
const CHECK_URL: &str = "https://cp.cloudflare.com/generate_204";
const TRACE_URL: &str = "https://1.1.1.1/cdn-cgi/trace";
/// SPEC 6.3: a dead server must be reported within 15 seconds.
const AUTOMATIC_LIMIT: Duration = Duration::from_secs(11);
const SETTLE: Duration = Duration::from_secs(2);

pub enum Command {
    Connect {
        nodes: Vec<Node>,
        selected: Option<String>,
        options: Options,
    },
    Disconnect,
    Select(Option<String>),
    TestLatency(Vec<Node>),
    TestNode(Box<Node>),
    Diagnostics(oneshot::Sender<String>),
    /// The network changed, or the PC woke up.
    NetworkChanged,
    Shutdown(oneshot::Sender<()>),
}

#[derive(Clone)]
struct Snapshot {
    state: State,
    attempt: u64,
    since: Option<Instant>,
    active: Option<Event>,
    exit: Option<Event>,
    left_out: usize,
}

struct Shared {
    events: broadcast::Sender<Event>,
    now: Mutex<Snapshot>,
    log: LogBuf,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Snapshot> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Ignores an older attempt, so a late event can never overwrite a newer state.
    fn set(&self, attempt: u64, state: State) {
        {
            let mut now = self.lock();
            if attempt < now.attempt {
                return;
            }
            now.attempt = attempt;
            now.state = state;
            match state {
                State::On { .. } => now.since = now.since.or(Some(Instant::now())),
                _ => {
                    now.since = None;
                    now.active = None;
                    now.exit = None;
                }
            }
        }
        self.log.push("service", &format!("state: {state:?}"));
        self.send(self.state_event());
    }

    fn state_event(&self) -> Event {
        let now = self.lock();
        let state = match (now.state, now.since) {
            (State::On { .. }, Some(since)) => State::On { seconds: since.elapsed().as_secs() },
            (state, _) => state,
        };
        Event::State { state, attempt: now.attempt }
    }
}

#[derive(Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Command>,
    shared: Arc<Shared>,
}

impl Handle {
    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    /// The current situation as events, followed by everything that happens later.
    pub fn subscribe(&self) -> (Vec<Event>, broadcast::Receiver<Event>) {
        let rx = self.shared.events.subscribe();
        let mut first = vec![self.shared.state_event()];
        let now = self.shared.lock();
        first.extend(now.active.clone());
        first.extend(now.exit.clone());
        if now.left_out > 0 {
            first.push(Event::LeftOut { count: now.left_out });
        }
        (first, rx)
    }

    pub fn log(&self, line: &str) {
        self.shared.log.push("service", line);
    }

    pub async fn diagnostics(&self) -> String {
        let (tx, rx) = oneshot::channel();
        self.send(Command::Diagnostics(tx));
        rx.await.unwrap_or_default()
    }

    pub async fn shutdown(&self) {
        let (tx, rx) = oneshot::channel();
        self.send(Command::Shutdown(tx));
        let _ = tokio::time::timeout(Duration::from_secs(8), rx).await;
    }
}

struct Plan {
    nodes: Vec<Node>,
    selected: Option<String>,
    options: Options,
}

struct Session {
    core: Running,
    tags: HashMap<String, String>, // node id -> tag
    tasks: Tasks,
    started: Instant,
    path: Path,
    /// (up, down) bytes since this connection came up.
    total: Arc<Mutex<(u64, u64)>>,
}

/// How this PC's traffic reaches the core, which the last check has to prove.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Tun,
    Proxy(u16),
    /// VPN mode in a test, without an adapter.
    None,
}

impl Path {
    fn of(env: &Env, options: &Options) -> Self {
        match options.mode {
            ConnectionMode::SystemProxy | ConnectionMode::Proxy => Self::Proxy(options.proxy_port),
            ConnectionMode::Vpn if env.tun => Self::Tun,
            ConnectionMode::Vpn => Self::None,
        }
    }
}

/// Ends the reporting tasks together with the session.
#[derive(Default)]
struct Tasks(Vec<AbortHandle>);

impl Drop for Tasks {
    fn drop(&mut self) {
        self.0.iter().for_each(AbortHandle::abort);
    }
}

enum Outcome {
    Connected(Box<Session>),
    Failed(ProblemKind),
    /// The running connection was tested again.
    Checked {
        result: Result<(), ProblemKind>,
        restart: bool,
    },
}

struct Actor {
    env: Env,
    shared: Arc<Shared>,
    attempt: u64,
    plan: Option<Arc<Plan>>,
    session: Option<Session>,
    work: Option<BoxFuture<'static, Outcome>>,
    /// Restarts used up since the connection was last stable.
    restarts: usize,
    recovering: bool,
    latency: Option<AbortHandle>,
    test: Option<AbortHandle>,
}

pub fn start(env: Env) -> Handle {
    let (tx, rx) = mpsc::unbounded_channel();
    let (events, _) = broadcast::channel(4096);
    let shared = Arc::new(Shared {
        events,
        now: Mutex::new(Snapshot { state: State::Off, attempt: 0, since: None, active: None, exit: None, left_out: 0 }),
        log: LogBuf::default(),
    });
    clean(&env.data_dir);
    probe::remove_leftovers(&env.data_dir);
    let actor = Actor {
        env,
        shared: shared.clone(),
        attempt: 0,
        plan: None,
        session: None,
        work: None,
        restarts: 0,
        recovering: false,
        latency: None,
        test: None,
    };
    tokio::spawn(actor.run(rx));
    Handle { tx, shared }
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Command>) {
        loop {
            let work = async {
                match &mut self.work {
                    Some(w) => w.await,
                    None => std::future::pending().await,
                }
            };
            let ended = async {
                match &mut self.session {
                    Some(s) => s.core.ended().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                command = rx.recv() => match command {
                    None => return,
                    Some(Command::Shutdown(done)) => {
                        self.stop_all().await;
                        let _ = done.send(());
                        return;
                    }
                    Some(c) => self.command(c).await,
                },
                outcome = work => {
                    self.work = None;
                    self.outcome(outcome).await;
                }
                why = ended => self.core_ended(why).await,
            }
        }
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Connect { nodes, selected, options } => {
                self.stop_all().await;
                self.plan = Some(Arc::new(Plan { nodes, selected, options }));
                self.restarts = 0;
                self.recovering = false;
                self.connect(Duration::ZERO);
            }
            Command::Disconnect => {
                self.stop_all().await;
                self.plan = None;
                self.shared.set(self.attempt, State::Off);
            }
            Command::Select(id) => self.select(id).await,
            Command::TestLatency(nodes) => self.test_latency(nodes),
            Command::TestNode(node) => {
                if let Some(old) = self.test.take() {
                    old.abort();
                }
                let (env, shared) = (self.env.clone(), self.shared.clone());
                let task = tokio::spawn(async move {
                    let result = probe::test_node(&env, &node, &shared.log).await;
                    shared.send(Event::NodeTest { node_id: node.id, result });
                });
                self.test = Some(task.abort_handle());
            }
            Command::Diagnostics(reply) => {
                let _ = reply.send(self.diagnostics());
            }
            Command::NetworkChanged => {
                let offline = self.shared.lock().state == State::Problem { kind: ProblemKind::NoInternet };
                if self.session.is_some() && self.work.is_none() {
                    self.recheck(SETTLE, true);
                } else if offline && self.plan.is_some() && self.work.is_none() {
                    self.restarts = 0;
                    self.connect(SETTLE);
                }
            }
            Command::Shutdown(_) => {}
        }
    }

    /// Stops whatever is running or starting.
    async fn stop_all(&mut self) {
        let was_starting = self.work.take().is_some();
        if let Some(session) = self.session.take() {
            self.shared.set(self.attempt, State::Stopping);
            stop_session(session, &self.shared.log).await;
        } else if was_starting {
            self.shared.set(self.attempt, State::Stopping);
        }
        clean(&self.env.data_dir);
    }

    fn connect(&mut self, delay: Duration) {
        let Some(plan) = self.plan.clone() else { return };
        self.attempt += 1;
        let attempt = self.attempt;
        self.shared.set(attempt, State::Starting);
        let (env, shared) = (self.env.clone(), self.shared.clone());
        self.work = Some(Box::pin(async move {
            sleep(delay).await;
            match connect(&env, &plan, &shared, attempt).await {
                Ok(session) => Outcome::Connected(Box::new(session)),
                Err(kind) => {
                    clean(&env.data_dir);
                    Outcome::Failed(kind)
                }
            }
        }));
    }

    fn recheck(&mut self, delay: Duration, restart: bool) {
        let Some(session) = &self.session else { return };
        let (api, path) = (session.core.api.clone(), session.path);
        self.work = Some(Box::pin(async move {
            sleep(delay).await;
            Outcome::Checked { result: verify(&api, path, false).await, restart }
        }));
    }

    async fn outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Connected(session) => {
                self.recovering = false;
                self.session = Some(*session);
                self.shared.set(self.attempt, State::On { seconds: 0 });
                self.watch_session();
            }
            Outcome::Failed(kind) => self.failed(kind),
            Outcome::Checked { result: Ok(()), .. } => {}
            Outcome::Checked { result: Err(kind), restart } => {
                if let Some(session) = self.session.take() {
                    stop_session(session, &self.shared.log).await;
                    clean(&self.env.data_dir);
                }
                self.recovering = restart;
                self.failed(kind);
            }
        }
    }

    /// While recovering, uses the remaining restarts before showing a problem.
    fn failed(&mut self, kind: ProblemKind) {
        let retry = self.recovering && kind != ProblemKind::CoreBlocked;
        match RESTART_DELAYS.get(self.restarts).filter(|_| retry) {
            Some(delay) => {
                self.restarts += 1;
                self.connect(Duration::from_secs(*delay));
            }
            None => {
                self.recovering = false;
                self.shared.set(self.attempt, State::Problem { kind });
            }
        }
    }

    async fn core_ended(&mut self, why: Ended) {
        self.work = None;
        let Some(session) = self.session.take() else { return };
        self.shared.log.push("service", "the core stopped unexpectedly");
        if session.started.elapsed() > STABLE_AFTER {
            self.restarts = 0;
        }
        stop_session(session, &self.shared.log).await;
        clean(&self.env.data_dir);
        // Xray already used its own three restarts.
        self.recovering = why == Ended::SingBox;
        self.failed(ProblemKind::CoreCrashed);
    }

    async fn select(&mut self, id: Option<String>) {
        let Some(plan) = &self.plan else { return };
        let known = id.as_ref().is_none_or(|id| plan.nodes.iter().any(|n| n.id == *id));
        if !known {
            return;
        }
        let plan = Arc::new(Plan { nodes: plan.nodes.clone(), selected: id.clone(), options: plan.options.clone() });
        self.plan = Some(plan);
        let tag = match (&self.session, &id) {
            (None, _) => None,
            (Some(_), None) => Some("auto".to_owned()),
            (Some(s), Some(id)) => s.tags.get(id).cloned(),
        };
        if let (Some(session), Some(tag)) = (&self.session, tag) {
            if session.core.api.select(&tag).await {
                self.watch_session();
                // "Connected" must stay true for the new server as well.
                self.recheck(Duration::ZERO, false);
                return;
            }
        }
        // Still starting, or one of the XHTTP servers that was left out.
        if self.session.is_some() || self.work.is_some() {
            self.stop_all().await;
            self.connect(Duration::ZERO);
        }
    }

    /// Reports traffic and the server in use.
    fn watch_session(&mut self) {
        let Some(session) = &mut self.session else { return };
        session.tasks = Tasks::default();
        let ids: HashMap<String, String> = session.tags.iter().map(|(id, tag)| (tag.clone(), id.clone())).collect();
        let (api, shared, path) = (session.core.api.clone(), self.shared.clone(), session.path);
        let active = tokio::spawn(async move {
            let mut last = None;
            let mut exit_of = None;
            let mut tries = 0;
            loop {
                if let Some((tag, latency_ms)) = api.active().await {
                    if exit_of.as_ref() != Some(&tag) {
                        exit_of = Some(tag.clone());
                        shared.lock().exit = None;
                        tries = 3;
                    }
                    if let Some(node_id) = ids.get(&tag).cloned() {
                        let event = Event::Active { node_id, latency_ms };
                        if last.as_ref() != Some(&event) {
                            shared.lock().active = Some(event.clone());
                            shared.send(event.clone());
                            last = Some(event);
                        }
                    }
                }
                if tries > 0 && path != Path::None {
                    tries -= 1;
                    if let Some(event) = where_it_ends(path).await {
                        tries = 0;
                        shared.lock().exit = Some(event.clone());
                        shared.send(event);
                    }
                }
                sleep(Duration::from_secs(3)).await;
            }
        });
        let (api, shared, total) = (session.core.api.clone(), self.shared.clone(), session.total.clone());
        let traffic = tokio::spawn(async move {
            api.traffic(|up_bps, down_bps| {
                let (up_total, down_total) = {
                    let mut t = total.lock().unwrap_or_else(PoisonError::into_inner);
                    *t = (t.0 + up_bps, t.1 + down_bps);
                    *t
                };
                shared.send(Event::Traffic { up_bps, down_bps, up_total, down_total });
            })
            .await;
        });
        session.tasks = Tasks(vec![active.abort_handle(), traffic.abort_handle()]);
    }

    fn test_latency(&mut self, nodes: Vec<Node>) {
        if let Some(old) = self.latency.take() {
            old.abort();
        }
        let running = self.session.as_ref().map(|s| (s.core.api.clone(), s.tags.clone()));
        let (env, shared) = (self.env.clone(), self.shared.clone());
        let task = tokio::spawn(async move {
            let mut rest = nodes;
            let events = shared.clone();
            let mut each = move |node_id: String, ms: Option<u32>| events.send(Event::Latency { node_id, ms });
            if let Some((api, tags)) = running {
                let (known, unknown): (Vec<Node>, Vec<Node>) = rest.into_iter().partition(|n| tags.contains_key(&n.id));
                let known = known.into_iter().filter_map(|n| Some((tags.get(&n.id)?.clone(), n.id))).collect();
                probe::latencies(&api, known, &mut each).await;
                rest = unknown;
            }
            probe::latencies_offline(&env, rest, &shared.log, &mut each).await;
        });
        self.latency = Some(task.abort_handle());
    }

    fn diagnostics(&self) -> String {
        let mut out = vec![format!("Tunvia service {}", env!("CARGO_PKG_VERSION"))];
        out.push(format!("Windows: {}", crate::install::windows_version()));
        {
            let now = self.shared.lock();
            out.push(format!("State: {:?} (attempt {}, restarts {})", now.state, now.attempt, self.restarts));
        }
        if let Some(plan) = &self.plan {
            let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
            for n in &plan.nodes {
                *kinds.entry(n.protocol.tag()).or_default() += 1;
            }
            out.push(format!("Servers: {kinds:?}, automatic: {}", plan.selected.is_none()));
            out.push(format!("{:?}", plan.options));
        }
        match netwatch::default_route() {
            Some(r) => out.push(format!("Default route: type {}, forwarding {}", r.if_type, r.forwarding)),
            None => out.push("Default route: none".into()),
        }
        let exists = |p: std::path::PathBuf| if p.exists() { "present" } else { "missing" };
        out.push(format!("sing-box {}, xray {}", exists(self.env.sing_box()), exists(self.env.xray())));
        out.push(String::new());
        out.push(self.shared.log.text());
        out.join("\r\n")
    }
}

async fn stop_session(session: Session, log: &LogBuf) {
    drop(session.tasks);
    let clean_exit = session.core.stop().await;
    log.push("service", if clean_exit { "sing-box closed cleanly" } else { "sing-box was ended" });
}

async fn connect(env: &Env, plan: &Plan, shared: &Arc<Shared>, attempt: u64) -> Result<Session, ProblemKind> {
    let path = Path::of(env, &plan.options);
    if path != Path::None {
        let problem = tokio::task::spawn_blocking(move || {
            let route = netwatch::default_route();
            match path {
                Path::Tun => netwatch::blocking_problem(route.as_ref()),
                _ => netwatch::blocking_problem_for_proxy(route.as_ref()),
            }
        });
        if let Ok(Some(kind)) = problem.await {
            return Err(kind);
        }
    }
    let (nodes, left_out) = choose(&plan.nodes, plan.selected.as_deref());
    shared.lock().left_out = left_out;
    if left_out > 0 {
        shared.send(Event::LeftOut { count: left_out });
    }
    let kind = Kind::Connection(plan.options.clone());
    let selected = plan.selected.as_deref();
    let core = Running::start(env, &env.data_dir, &nodes, selected, kind, &shared.log, None).await?;
    shared.set(attempt, State::Checking);
    if let Err(kind) = verify(&core.api, path, selected.is_none() && nodes.len() > 1).await {
        // Never leave a dead tunnel up. The clock can only be checked without it.
        core.stop().await;
        if kind == ProblemKind::ServerUnreachable && local_clock_is_wrong().await {
            return Err(ProblemKind::ClockWrong);
        }
        return Err(kind);
    }
    let tags = nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), tag(i))).collect();
    Ok(Session { core, tags, tasks: Tasks::default(), started: Instant::now(), path, total: Arc::default() })
}

/// Step 5: a request through the server, then a normal one that must travel
/// through the TUN or the local proxy.
async fn verify(api: &crate::core_api::Api, path: Path, automatic: bool) -> Result<(), ProblemKind> {
    let answers = async {
        if automatic {
            api.test_group("auto", 5000).await;
        }
        while api.delay("proxy", 5000).await.is_none() {
            if !automatic {
                return false;
            }
            // The core tests the group by itself when it starts, and then answers our request at
            // once without results. On slow internet the first server is still the chosen one.
            sleep(Duration::from_millis(500)).await;
            api.test_group("auto", 5000).await;
        }
        true
    };
    if !tokio::time::timeout(AUTOMATIC_LIMIT, answers).await.unwrap_or(false) {
        return Err(ProblemKind::ServerUnreachable);
    }
    if path == Path::None {
        return Ok(());
    }
    for _ in 0..2 {
        let Some(http) = client_through(path) else { continue };
        if let Ok(r) = http.get(CHECK_URL).send().await {
            // Success alone proves nothing: without the TUN the request would work too.
            if api.carries(CHECK_HOST, r.remote_addr().map(|a| a.ip()).filter(|ip| !ip.is_loopback())).await {
                return Ok(());
            }
        }
        sleep(Duration::from_millis(500)).await;
    }
    Err(ProblemKind::TunnelNotCarryingTraffic)
}

/// A new client each time, so an old connection outside the tunnel is never reused.
fn client_through(path: Path) -> Option<reqwest::Client> {
    let mut http = client();
    if let Path::Proxy(port) = path {
        http = http.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).ok()?);
    }
    http.timeout(Duration::from_secs(5)).build().ok()
}

/// Asks Cloudflare which address and country the connection has from outside. Never logged.
async fn where_it_ends(path: Path) -> Option<Event> {
    let r = client_through(path)?.get(TRACE_URL).send().await.ok()?;
    if !r.status().is_success() || r.content_length().is_some_and(|n| n > 4096) {
        return None;
    }
    parse_trace(&r.text().await.ok()?)
}

fn parse_trace(text: &str) -> Option<Event> {
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).map(str::trim);
    // XX is unknown and T1 is Tor; neither is a country.
    let country = field("loc").filter(|c| c.len() == 2 && *c != "XX" && c.bytes().all(|b| b.is_ascii_uppercase()));
    Some(Event::Exit { ip: field("ip")?.parse().ok()?, country: country.map(str::to_owned) })
}

async fn local_clock_is_wrong() -> bool {
    // Only the Date header is read. A wrong clock can itself make the certificate look invalid,
    // so it is not checked here, and nothing about the user is sent.
    let http = client().danger_accept_invalid_certs(true).timeout(Duration::from_secs(4)).build();
    let Ok(http) = http else { return false };
    let Ok(r) = http.head(CHECK_URL).send().await else { return false };
    let date = r.headers().get("date").and_then(|d| d.to_str().ok()).and_then(|d| httpdate::parse_http_date(d).ok());
    let unix = |t: SystemTime| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    date.is_some_and(|d| clock_is_wrong(unix(SystemTime::now()), unix(d)))
}
