// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's state. Commands, the tray and the pipe all go through here.
use crate::import::{self, Source};
use crate::store::{group_id, needs_pin, Data, Group, HostProfile, Settings, Store, MANUAL};
use crate::sysproxy::SystemProxy;
use crate::{net, tray};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, oneshot};
use tunvia_core::edit::{shows, Draft, DraftField, Shows};
use tunvia_core::host::{applies, can_apply, Applies, Field, HostError, HostOverride, Trust};
use tunvia_core::ipc::{encode, ConnectionMode, Event, NodeTestResult, Request, State, MIN_PROXY_PORT};
use tunvia_core::node::{
    clean_name, engine, Engine, Node, Protocol, Transport, FINGERPRINTS, SS_METHODS, VMESS_SECURITY,
};
use tunvia_core::problem::ProblemKind;
use tunvia_core::subscription::{Usage, MAX_SERVERS};

pub type Status = State;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ServerView {
    id: String,
    name: String,
    custom_host: bool,
    not_verified: bool,
    edited: bool,
    /// Protocol, connection type and security, for the card on Home.
    kind: [&'static str; 3],
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct GroupView {
    id: String,
    name: String,
    subscription: bool,
    servers: Vec<ServerView>,
    usage: Option<Usage>,
    update_failed: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct View {
    groups: Vec<GroupView>,
    selected: Option<String>,
    settings: Settings,
    profiles: Vec<HostProfile>,
    left_out: usize,
    version: &'static str,
}

/// Sent to the window. Nothing here holds a password, an ID, a link or the API secret.
#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AppEvent {
    View {
        view: Box<View>,
    },
    State {
        state: State,
    },
    Traffic {
        up: u64,
        down: u64,
        up_total: u64,
        down_total: u64,
    },
    Active {
        id: String,
        ms: Option<u32>,
    },
    Latency {
        id: String,
        ms: Option<u32>,
    },
    /// The middle of the address is hidden before it reaches the window.
    Exit {
        ip: String,
        country: Option<String>,
    },
    Link {
        request: LinkRequest,
    },
    Notice {
        key: &'static str,
        count: usize,
        skipped: usize,
    },
}

#[derive(Serialize, Clone)]
struct LinkRequest {
    host: String,
    count: usize,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub added: usize,
    pub skipped: usize,
    pub reasons: Vec<&'static str>,
    pub insecure_url: bool,
}

#[derive(Serialize)]
pub struct ServerDetails {
    id: String,
    name: String,
    protocol: &'static str,
    transport: &'static str,
    security: &'static str,
    address: String,
    port: u16,
    sni: Option<String>,
    host: Option<String>,
    xhttp: bool,
    applies: Applies,
    own: Option<HostOverride>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum HostProblem {
    Empty,
    TooLong,
    NotAHost,
    SniIsIp,
    Suggest(String),
}

impl From<HostError> for HostProblem {
    fn from(e: HostError) -> Self {
        match e {
            HostError::Empty => Self::Empty,
            HostError::TooLong => Self::TooLong,
            HostError::NotAHost => Self::NotAHost,
            HostError::SniIsIp => Self::SniIsIp,
            HostError::Suggest(s) => Self::Suggest(s),
        }
    }
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveHostResult {
    Saved { skipped: usize },
    Invalid { field: Field, problem: HostProblem },
    NeedsTrust,
}

/// What the edit screen needs. `draft` never holds an ID or a password.
#[derive(Serialize)]
pub struct EditView {
    draft: Draft,
    shows: Shows,
    methods: &'static [&'static str],
    fingerprints: &'static [&'static str],
    edited: bool,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveServerResult {
    Saved,
    Invalid { field: DraftField },
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SaveGroupResult {
    Saved,
    /// An http:// address needs the user's agreement first.
    Insecure,
    NotALink,
    AlreadyAdded,
    /// The new address gave no servers, so the old one stays.
    NoServers,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostTarget {
    Server(String),
    Group(String),
}

struct Live {
    state: State,
    /// When the state arrived, to keep the uptime right for a window that opens later.
    at: Instant,
    active: Option<(String, Option<u32>)>,
    exit: Option<(String, Option<String>)>,
    left_out: usize,
    helper: bool,
    started: bool,
    /// One automatic retry with fresh pins for each connection attempt by the user.
    pins_retried: bool,
    /// Windows refused the proxy, so the end of this connection is shown as a problem.
    proxy_refused: bool,
}

pub struct App {
    handle: AppHandle,
    store: Store,
    proxy: SystemProxy,
    data: Mutex<Data>,
    live: Mutex<Live>,
    requests: mpsc::UnboundedSender<Request>,
    tests: Mutex<HashMap<String, oneshot::Sender<NodeTestResult>>>,
    diagnostics: Mutex<Vec<oneshot::Sender<String>>>,
    link: Mutex<Option<String>>,
}

/// Names of technologies, which are the same in every language.
fn labels(n: &Node) -> [&'static str; 3] {
    let protocol = match n.protocol {
        Protocol::Vless { .. } => "VLESS",
        Protocol::Vmess { .. } => "VMess",
        Protocol::Trojan { .. } => "Trojan",
        Protocol::Shadowsocks { .. } => "Shadowsocks",
        Protocol::Hysteria2 { .. } => "Hysteria2",
        Protocol::Tuic { .. } => "TUIC",
    };
    let transport = match n.transport {
        Transport::Tcp {} if n.protocol.is_quic() => "QUIC",
        Transport::Tcp {} => "TCP",
        Transport::Ws { .. } => "WebSocket",
        Transport::Grpc { .. } => "gRPC",
        Transport::Http { .. } => "HTTP",
        Transport::HttpUpgrade { .. } => "HTTPUpgrade",
        Transport::Xhttp { .. } => "XHTTP",
    };
    let security = match &n.tls {
        None => "—",
        Some(t) if t.reality.is_some() => "Reality",
        Some(_) => "TLS",
    };
    [protocol, transport, security]
}

/// `155.*.*.161`: enough to recognise a server, not enough to give it away in a screenshot.
fn masked(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let [a, _, _, d] = v4.octets();
            format!("{a}.*.*.{d}")
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{:x}:*:{:x}", s[0], s[7])
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl App {
    pub fn new(
        handle: AppHandle,
        store: Store,
        proxy: SystemProxy,
        data: Data,
        requests: mpsc::UnboundedSender<Request>,
    ) -> Self {
        let live = Live {
            state: State::Off,
            at: Instant::now(),
            active: None,
            exit: None,
            left_out: 0,
            helper: false,
            started: false,
            pins_retried: false,
            proxy_refused: false,
        };
        Self {
            handle,
            store,
            proxy,
            data: Mutex::new(data),
            live: Mutex::new(live),
            requests,
            tests: Mutex::default(),
            diagnostics: Mutex::default(),
            link: Mutex::default(),
        }
    }

    pub fn data(&self) -> MutexGuard<'_, Data> {
        lock(&self.data)
    }

    pub fn status(&self) -> Status {
        lock(&self.live).state
    }

    fn emit(&self, event: AppEvent) {
        let _ = self.handle.emit_to("main", "app", event);
    }

    pub fn notice(&self, key: &'static str) {
        self.emit(AppEvent::Notice { key, count: 0, skipped: 0 });
    }

    fn send(&self, request: Request) {
        let _ = self.requests.send(request);
    }

    /// Changes the data, saves it and tells everyone.
    fn change<T>(&self, edit: impl FnOnce(&mut Data) -> T) -> T {
        let (result, saved) = {
            let mut data = self.data();
            let result = edit(&mut data);
            (result, self.store.save(&data))
        };
        if saved.is_err() {
            self.notice("failed");
        }
        self.emit_view();
        tray::refresh(&self.handle);
        result
    }

    fn view(&self) -> View {
        let left_out = lock(&self.live).left_out;
        let data = self.data();
        let server = |g: &Group, n: &Node| {
            let resolved = data.resolved(g, n);
            ServerView {
                id: n.id.clone(),
                name: n.name.clone(),
                custom_host: resolved.host_override.is_some(),
                not_verified: resolved.not_verified(),
                edited: data.originals.contains_key(&n.id),
                kind: labels(n),
            }
        };
        View {
            groups: data
                .groups
                .iter()
                .map(|g| GroupView {
                    id: g.id.clone(),
                    name: g.name.clone(),
                    subscription: g.url.is_some(),
                    servers: g.nodes.iter().map(|n| server(g, n)).collect(),
                    usage: g.usage,
                    update_failed: g.update_failed,
                })
                .collect(),
            selected: data.selected.clone(),
            settings: data.settings.clone(),
            profiles: data.profiles.clone(),
            left_out,
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn emit_view(&self) {
        self.emit(AppEvent::View { view: Box::new(self.view()) });
    }

    fn emit_state(&self) {
        let (state, active, exit) = {
            let live = lock(&self.live);
            let state = match live.state {
                State::On { seconds } => State::On { seconds: seconds + live.at.elapsed().as_secs() },
                s => s,
            };
            (state, live.active.clone(), live.exit.clone())
        };
        self.emit(AppEvent::State { state });
        if let Some((id, ms)) = active {
            self.emit(AppEvent::Active { id, ms });
        }
        if let Some((ip, country)) = exit {
            self.emit(AppEvent::Exit { ip, country });
        }
    }

    /// The window has just opened and needs everything.
    pub fn load(&self) {
        self.emit_view();
        self.emit_state();
        self.emit_link();
    }

    fn set_state(&self, state: State) {
        let state = self.follow_with_proxy(state);
        {
            let mut live = lock(&self.live);
            live.state = state;
            live.at = Instant::now();
            if !matches!(state, State::On { .. }) {
                live.active = None;
                live.exit = None;
            }
        }
        self.emit_state();
        tray::refresh(&self.handle);
    }

    /// The Windows proxy is ours exactly while a "System proxy" connection is up.
    fn follow_with_proxy(&self, state: State) -> State {
        let port = {
            let s = &self.data().settings;
            (s.mode == ConnectionMode::SystemProxy).then_some(s.proxy_port)
        };
        match (state, port) {
            (State::On { .. }, Some(port)) => {
                if self.proxy.set(port).is_ok() {
                    return state;
                }
                lock(&self.live).proxy_refused = true;
                self.send(Request::Disconnect {});
                State::Stopping
            }
            _ => {
                self.proxy.restore();
                let refused = state == State::Off && std::mem::take(&mut lock(&self.live).proxy_refused);
                if refused {
                    State::Problem { kind: ProblemKind::TunnelNotCarryingTraffic }
                } else {
                    state
                }
            }
        }
    }

    /// The last step before the app closes.
    pub fn restore_proxy(&self) {
        self.proxy.restore();
    }

    // ------------------------------------------------------------ helper

    pub fn helper_connected(&self) {
        lock(&self.live).helper = true;
    }

    pub fn helper_missing(&self) {
        lock(&self.live).helper = false;
        self.set_state(State::Problem { kind: ProblemKind::ServiceMissing });
    }

    pub fn helper_event(&self, event: Event) {
        match event {
            Event::Hello { .. } => {}
            Event::State { state, .. } => self.helper_state(state),
            Event::Traffic { up_bps, down_bps, up_total, down_total } => {
                self.emit(AppEvent::Traffic { up: up_bps, down: down_bps, up_total, down_total });
            }
            Event::Active { node_id, latency_ms } => {
                {
                    let mut live = lock(&self.live);
                    if live.active.as_ref().is_some_and(|(id, _)| *id != node_id) {
                        live.exit = None;
                    }
                    live.active = Some((node_id.clone(), latency_ms));
                }
                self.emit(AppEvent::Active { id: node_id, ms: latency_ms });
            }
            Event::Latency { node_id, ms } => self.emit(AppEvent::Latency { id: node_id, ms }),
            Event::Exit { ip, country } => {
                let ip = masked(ip);
                lock(&self.live).exit = Some((ip.clone(), country.clone()));
                self.emit(AppEvent::Exit { ip, country });
            }
            Event::NodeTest { node_id, result } => {
                if let Some(tx) = lock(&self.tests).remove(&node_id) {
                    let _ = tx.send(result);
                }
            }
            Event::LeftOut { count } => {
                lock(&self.live).left_out = count;
                self.emit_view();
            }
            Event::Diagnostics { text } => {
                for tx in lock(&self.diagnostics).drain(..) {
                    let _ = tx.send(text.clone());
                }
            }
        }
    }

    fn helper_state(&self, state: State) {
        let (first, retried) = {
            let mut live = lock(&self.live);
            (!std::mem::replace(&mut live.started, true), live.pins_retried)
        };
        if state == (State::Problem { kind: ProblemKind::ServerUnreachable }) {
            if self.subscription_is_over() {
                return self.set_state(State::Problem { kind: ProblemKind::SubscriptionExpired });
            }
            if !retried && !self.pinned_in_use().is_empty() {
                lock(&self.live).pins_retried = true;
                let handle = self.handle.clone();
                self.set_state(State::Checking);
                tauri::async_runtime::spawn(async move { handle.state::<App>().retry_with_fresh_pins().await });
                return;
            }
        }
        self.set_state(state);
        if first && state == State::Off && self.data().settings.connect_on_start {
            self.connect();
        }
    }

    fn subscription_is_over(&self) -> bool {
        let data = self.data();
        let over = |g: &Group| g.usage.is_some_and(|u| u.is_over(now()));
        match &data.selected {
            Some(id) => data.node(id).is_some_and(|(g, _)| over(g)),
            None => !data.groups.is_empty() && data.groups.iter().all(over),
        }
    }

    /// Servers in this connection that rely on a pin the app captured.
    fn pinned_in_use(&self) -> Vec<Node> {
        let data = self.data();
        let used = |n: &Node| data.selected.as_ref().is_none_or(|s| *s == n.id);
        let pinned = |g: &Group, n: &Node| {
            data.pins.contains_key(&n.id)
                && data.active_override(g, n).is_some_and(|o| Some(&o.trust) == data.pins.get(&n.id))
        };
        data.nodes().filter(|(g, n)| used(n) && pinned(g, n)).map(|(_, n)| n.clone()).take(20).collect()
    }

    /// SPEC 6.6, step 4: the server may have renewed its key. A new pin is accepted only after
    /// a full certificate check, which capture_pin does.
    async fn retry_with_fresh_pins(&self) {
        let nodes = self.pinned_in_use();
        let fresh = capture_all(nodes).await;
        let changed = {
            let data = self.data();
            fresh.iter().any(|(id, pin)| pin.is_some() && data.pins.get(id) != pin.as_ref())
        };
        if self.status() != State::Checking {
            return; // The user did something else in the meantime.
        }
        if !changed {
            return self.set_state(State::Problem { kind: ProblemKind::ServerUnreachable });
        }
        self.change(|d| d.pins.extend(fresh.into_iter().filter_map(|(id, pin)| Some((id, pin?)))));
        self.send_connect();
    }

    // ------------------------------------------------------------ connection

    fn send_connect(&self) {
        let (mut nodes, selected, options) = {
            let data = self.data();
            (data.for_service(), data.selected.clone(), data.settings.options())
        };
        if nodes.is_empty() {
            return;
        }
        // The chosen server goes first, so it is never cut off by a limit.
        if let Some(at) = selected.as_ref().and_then(|s| nodes.iter().position(|n| n.id == *s)) {
            nodes[..=at].rotate_right(1);
        }
        nodes.truncate(MAX_SERVERS);
        loop {
            let request =
                Request::Connect { nodes: nodes.clone(), selected: selected.clone(), options: options.clone() };
            if encode(&request).is_ok() || nodes.len() < 2 {
                return self.send(request);
            }
            nodes.truncate(nodes.len() * 3 / 4);
        }
    }

    pub fn connect(&self) {
        if !lock(&self.live).helper {
            return self.set_state(State::Problem { kind: ProblemKind::ServiceMissing });
        }
        {
            let mut live = lock(&self.live);
            live.pins_retried = false;
            live.proxy_refused = false;
            live.left_out = 0;
        }
        self.send_connect();
    }

    pub fn disconnect(&self) {
        self.send(Request::Disconnect {});
        // Also ends a pin check that runs in the app itself.
        self.set_state(State::Stopping);
    }

    pub fn toggle(&self) {
        match self.status() {
            State::Off | State::Problem { .. } => self.connect(),
            _ => self.disconnect(),
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.status(), State::Starting | State::Checking | State::On { .. })
    }

    fn reconnect_if_running(&self) {
        if self.is_running() {
            self.connect();
        }
    }

    pub fn select(&self, id: Option<String>) {
        if id.as_ref().is_some_and(|i| self.data().node(i).is_none()) {
            return;
        }
        self.change(|d| d.selected = id.clone());
        if self.is_running() {
            self.send(Request::Select { node_id: id });
        }
    }

    pub fn set_settings(&self, mut settings: Settings) {
        if settings.proxy_port < MIN_PROXY_PORT {
            settings.proxy_port = self.data().settings.proxy_port;
        }
        settings.rules = settings.rules.cleaned();
        let old = self.change(|d| std::mem::replace(&mut d.settings, settings.clone()));
        if old.start_with_windows != settings.start_with_windows {
            use tauri_plugin_autostart::ManagerExt;
            let auto = self.handle.autolaunch();
            let done = if settings.start_with_windows { auto.enable() } else { auto.disable() };
            if done.is_err() {
                self.change(|d| d.settings.start_with_windows = old.start_with_windows);
                self.notice("failed");
            }
        }
        if old.theme != settings.theme {
            crate::apply_theme(&self.handle, settings.theme);
        }
        if old.options() != settings.options() {
            self.reconnect_if_running();
        }
    }

    pub fn test_latency(&self) {
        let nodes = self.data().for_service();
        // Smaller messages always fit, but a new test replaces the one before it.
        let mut nodes: Vec<Node> = nodes.into_iter().take(MAX_SERVERS).collect();
        while !nodes.is_empty() {
            let request = Request::TestLatency { nodes: nodes.clone() };
            if encode(&request).is_ok() {
                return self.send(request);
            }
            nodes.truncate(nodes.len() * 3 / 4);
        }
    }

    /// Measures one server, for the button on Home.
    pub fn test_server(&self, id: &str) {
        let nodes: Vec<Node> = self.data().for_service().into_iter().filter(|n| n.id == id).collect();
        if !nodes.is_empty() {
            self.send(Request::TestLatency { nodes });
        }
    }

    pub async fn diagnostics(&self) -> String {
        let (tx, rx) = oneshot::channel();
        lock(&self.diagnostics).push(tx);
        self.send(Request::Diagnostics {});
        let service = match tokio::time::timeout(Duration::from_secs(4), rx).await {
            Ok(Ok(text)) => text,
            _ => "The helper did not answer.".to_owned(),
        };
        let data = self.data();
        let head = format!(
            "Tunvia {}\r\nState in the app: {:?}\r\nServers: {}, subscriptions: {}, custom hosts: {}\r\n\r\n",
            env!("CARGO_PKG_VERSION"),
            self.status(),
            data.nodes().count(),
            data.groups.iter().filter(|g| g.url.is_some()).count(),
            data.overrides.len(),
        );
        head + &service
    }

    // ------------------------------------------------------------ adding servers

    pub async fn import(&self, text: &str, allow_http: bool) -> ImportResult {
        match import::read_text(text) {
            Source::Url { secure: false, .. } if !allow_http => {
                ImportResult { insecure_url: true, ..Default::default() }
            }
            Source::Url { url, .. } => self.add_subscription(url).await,
            Source::Servers(parsed) => {
                let found = parsed.nodes.len();
                let mut reasons: Vec<&str> = parsed.skipped.iter().map(|e| e.reason()).collect();
                reasons.sort_unstable();
                reasons.dedup();
                if found > 0 {
                    self.change(|d| d.add_nodes(parsed.nodes));
                }
                ImportResult { added: found, skipped: parsed.skipped.len(), reasons, insecure_url: false }
            }
        }
    }

    async fn add_subscription(&self, url: String) -> ImportResult {
        let Ok(sub) = net::fetch(&url).await else { return ImportResult::default() };
        let (added, skipped) = (sub.parsed.nodes.len(), sub.parsed.skipped.len());
        if added == 0 {
            return ImportResult { skipped, ..Default::default() };
        }
        self.change(|d| {
            let id = group_id(&url);
            let old = d.groups.iter().find(|g| g.id == id);
            let host = old.and_then(|g| g.host.clone());
            let own_name = old.filter(|g| g.renamed).map(|g| g.name.clone());
            let renamed = own_name.is_some();
            let name = own_name.or(sub.title).or_else(|| import::host_of(&url)).unwrap_or_default();
            let mut nodes = sub.parsed.nodes;
            d.keep_edits(&mut nodes);
            let group = Group {
                id: id.clone(),
                name,
                url: Some(url),
                renamed,
                nodes,
                usage: sub.usage,
                updated_at: now(),
                update_hours: sub.update_hours,
                update_failed: false,
                host,
            };
            match d.groups.iter_mut().find(|g| g.id == id) {
                Some(old) => *old = group,
                None => d.groups.push(group),
            }
        });
        ImportResult { added, skipped, ..Default::default() }
    }

    /// None updates every subscription.
    pub async fn update_subscriptions(&self, id: Option<&str>, only_due: bool) {
        let list: Vec<(String, String)> = {
            let data = self.data();
            let due = |g: &Group| now() - g.updated_at >= i64::from(g.update_hours) * 3600;
            let wanted = |g: &&Group| id.is_none_or(|i| i == g.id) && (!only_due || due(g));
            data.groups.iter().filter(wanted).filter_map(|g| Some((g.id.clone(), g.url.clone()?))).collect()
        };
        for (id, url) in list {
            let fetched = net::fetch(&url).await.ok().filter(|s| !s.parsed.nodes.is_empty());
            let new_pins = self.change(|d| {
                let mut fetched = fetched;
                if let Some(sub) = &mut fetched {
                    d.keep_edits(&mut sub.parsed.nodes);
                }
                let Some(g) = d.groups.iter_mut().find(|g| g.id == id) else { return vec![] };
                g.update_failed = fetched.is_none();
                // Without usable servers the old list stays.
                let Some(sub) = fetched else { return vec![] };
                g.nodes = sub.parsed.nodes;
                g.usage = sub.usage;
                g.updated_at = now();
                g.update_hours = sub.update_hours;
                if let Some(title) = sub.title.filter(|_| !g.renamed) {
                    g.name = title;
                }
                let missing = match &g.host {
                    Some(h) => {
                        g.nodes.iter().filter(|n| needs_pin(n, h) && !d.pins.contains_key(&n.id)).cloned().collect()
                    }
                    None => vec![],
                };
                d.tidy();
                missing
            });
            if !new_pins.is_empty() {
                let pins = capture_all(new_pins).await;
                self.change(|d| d.pins.extend(pins.into_iter().filter_map(|(id, p)| Some((id, p?)))));
            }
        }
    }

    pub fn remove_group(&self, id: &str) {
        self.remove(|d| d.groups.retain(|g| g.id != id));
    }

    pub fn remove_server(&self, id: &str) {
        self.remove(|d| d.groups.iter_mut().for_each(|g| g.nodes.retain(|n| n.id != id)));
    }

    fn remove(&self, edit: impl FnOnce(&mut Data)) {
        let in_use = lock(&self.live).active.as_ref().map(|a| a.0.clone());
        let empty = self.change(|d| {
            edit(d);
            d.tidy();
            d.nodes().next().is_none()
        });
        if !self.is_running() {
            return;
        }
        if empty {
            self.disconnect();
        } else if in_use.is_some_and(|id| self.data().node(&id).is_none()) {
            self.connect();
        }
    }

    /// SPEC 7, rule 11: nothing is added before the user agrees.
    pub fn deep_link(&self, link: &str) {
        let Some(text) = import::read_deep_link(link) else { return };
        *lock(&self.link) = Some(text);
        crate::show_window(&self.handle);
        self.emit_link();
    }

    fn emit_link(&self) {
        let Some(text) = lock(&self.link).clone() else { return };
        let request = match import::read_text(&text) {
            Source::Url { url, .. } => LinkRequest { host: import::host_of(&url).unwrap_or_default(), count: 0 },
            Source::Servers(p) => match p.nodes.first() {
                Some(first) => LinkRequest { host: first.server.clone(), count: p.nodes.len() },
                None => {
                    lock(&self.link).take();
                    return self.notice("nothingFound");
                }
            },
        };
        self.emit(AppEvent::Link { request });
    }

    pub async fn answer_link(&self, accept: bool) {
        let Some(text) = lock(&self.link).take().filter(|_| accept) else { return };
        // An http:// address from a web page is refused; pasting it by hand shows the warning.
        let r = self.import(&text, false).await;
        self.report(&r);
    }

    pub fn report(&self, r: &ImportResult) {
        let key = if r.added > 0 { "imported" } else { "nothingFound" };
        let key = if r.added > 0 && r.skipped > 0 { "importedSome" } else { key };
        self.emit(AppEvent::Notice { key, count: r.added, skipped: r.skipped });
    }

    // ------------------------------------------------------------ editing by hand (SPEC 6.8)

    pub fn edit_view(&self, id: &str) -> Option<EditView> {
        let data = self.data();
        let (_, n) = data.node(id)?;
        Some(EditView {
            draft: Draft::of(n),
            shows: shows(n),
            methods: match n.protocol {
                Protocol::Shadowsocks { .. } => SS_METHODS,
                Protocol::Vmess { .. } => VMESS_SECURITY,
                _ => &[],
            },
            fingerprints: FINGERPRINTS,
            edited: data.originals.contains_key(id),
        })
    }

    pub async fn save_server(&self, id: &str, draft: Draft) -> SaveServerResult {
        let Some(old) = self.data().node(id).map(|(_, n)| n.clone()) else { return SaveServerResult::Saved };
        match draft.apply(&old) {
            Err(field) => return SaveServerResult::Invalid { field },
            Ok(new) if new == old => {}
            Ok(new) => self.replace_server(new).await,
        }
        SaveServerResult::Saved
    }

    /// Back to what the link or the subscription says.
    pub async fn undo_edit(&self, id: &str) {
        let original = self.data().originals.get(id).cloned();
        if let Some(original) = original {
            self.replace_server(original).await;
        }
    }

    async fn replace_server(&self, new: Node) {
        let id = new.id.clone();
        let used = self.data().selected.as_ref().is_none_or(|s| *s == id);
        let wants_pin = self.change(|d| {
            d.save_edit(new);
            let (g, n) = d.node(&id)?;
            let value = d.overrides.get(&id).filter(|o| !o.is_empty()).or(g.host.as_ref())?;
            (can_apply(n, value) && needs_pin(n, value)).then(|| n.clone())
        });
        if let Some(node) = wants_pin {
            if let Some(pin) = net::capture_pin(&node).await {
                self.change(|d| d.pins.insert(id, pin));
            }
        }
        if used {
            self.reconnect_if_running();
        }
    }

    /// Renames a subscription, and moves it to a new address when `link` is not empty.
    pub async fn save_group(&self, id: &str, name: &str, link: &str, allow_http: bool) -> SaveGroupResult {
        let link = link.trim();
        if !link.is_empty() {
            let Source::Url { url, secure } = import::read_text(link) else { return SaveGroupResult::NotALink };
            if !secure && !allow_http {
                return SaveGroupResult::Insecure;
            }
            let new_id = group_id(&url);
            if new_id != id {
                if self.data().groups.iter().any(|g| g.id == new_id) {
                    return SaveGroupResult::AlreadyAdded;
                }
                let found = net::fetch(&url).await.ok().filter(|s| !s.parsed.nodes.is_empty());
                let Some(sub) = found else { return SaveGroupResult::NoServers };
                self.remove(|d| {
                    let mut nodes = sub.parsed.nodes;
                    d.keep_edits(&mut nodes);
                    let Some(g) = d.groups.iter_mut().find(|g| g.id == id) else { return };
                    g.id = new_id.clone();
                    g.url = Some(url);
                    g.nodes = nodes;
                    g.usage = sub.usage;
                    g.updated_at = now();
                    g.update_hours = sub.update_hours;
                    g.update_failed = false;
                });
                return self.rename_group(&new_id, name);
            }
        }
        self.rename_group(id, name)
    }

    fn rename_group(&self, id: &str, name: &str) -> SaveGroupResult {
        self.change(|d| {
            if let Some(g) = d.groups.iter_mut().find(|g| g.id == id) {
                let name = clean_name(name, &g.name);
                g.renamed |= name != g.name;
                g.name = name;
            }
        });
        SaveGroupResult::Saved
    }

    // ------------------------------------------------------------ custom SNI / host

    pub fn server_details(&self, id: &str) -> Option<ServerDetails> {
        let data = self.data();
        let (_, n) = data.node(id)?;
        let [protocol, transport, security] = labels(n);
        let sni = n.tls.as_ref().map(|t| t.sni.clone().unwrap_or_else(|| n.server.clone()));
        Some(ServerDetails {
            id: n.id.clone(),
            name: n.name.clone(),
            protocol,
            transport,
            security,
            address: n.server.clone(),
            port: n.port,
            host: n.transport.host().or_else(|| sni.clone()),
            sni,
            xhttp: engine(n) == Engine::Xray,
            applies: applies(n),
            own: data.overrides.get(id).cloned(),
        })
    }

    pub async fn test_host(&self, id: &str, value: HostOverride) -> NodeTestResult {
        let node = self.data().node(id).map(|(_, n)| n.clone());
        let (Some(mut node), Ok(mut value)) = (node, value.normalized()) else {
            return NodeTestResult::AddressNotReached;
        };
        if needs_pin(&node, &value) {
            // Without a pin the core does a full check, and reports the mismatch.
            value.trust = net::capture_pin(&node).await.unwrap_or(Trust::Normal);
        }
        node.host_override = Some(value).filter(|v| !v.is_empty());
        let (tx, rx) = oneshot::channel();
        lock(&self.tests).insert(node.id.clone(), tx);
        self.send(Request::TestNode { node: Box::new(node) });
        match tokio::time::timeout(Duration::from_secs(45), rx).await {
            Ok(Ok(result)) => result,
            _ => NodeTestResult::NoAnswer,
        }
    }

    pub async fn save_host(&self, target: HostTarget, value: HostOverride) -> SaveHostResult {
        let value = match value.normalized() {
            Ok(v) => v,
            Err((field, e)) => return SaveHostResult::Invalid { field, problem: e.into() },
        };
        let skipped = match target {
            HostTarget::Server(id) => {
                let Some(node) = self.data().node(&id).map(|(_, n)| n.clone()) else {
                    return SaveHostResult::Saved { skipped: 0 };
                };
                let mut pin = None;
                if needs_pin(&node, &value) {
                    pin = net::capture_pin(&node).await;
                    if pin.is_none() {
                        return SaveHostResult::NeedsTrust;
                    }
                }
                self.change(|d| {
                    if value.is_empty() {
                        d.overrides.remove(&id);
                    } else {
                        d.overrides.insert(id.clone(), value);
                    }
                    if let Some(pin) = pin {
                        d.pins.insert(id, pin);
                    }
                });
                0
            }
            HostTarget::Group(id) => {
                let nodes: Vec<Node> = {
                    let data = self.data();
                    data.groups.iter().filter(|g| g.id == id).flat_map(|g| g.nodes.clone()).collect()
                };
                let pins = capture_all(nodes.iter().filter(|n| needs_pin(n, &value)).cloned().collect()).await;
                let empty = value.is_empty();
                self.change(|d| {
                    d.pins.extend(pins.into_iter().filter_map(|(id, p)| Some((id, p?))));
                    let usable = |d: &Data, n: &Node| {
                        can_apply(n, &value) && (!needs_pin(n, &value) || d.pins.contains_key(&n.id))
                    };
                    let skipped = if empty { 0 } else { nodes.iter().filter(|n| !usable(d, n)).count() };
                    if let Some(g) = d.groups.iter_mut().find(|g| g.id == id) {
                        g.host = Some(value).filter(|v| !v.is_empty());
                    }
                    skipped
                })
            }
        };
        self.reconnect_if_running();
        SaveHostResult::Saved { skipped }
    }

    pub fn group_host(&self, id: &str) -> Option<HostOverride> {
        self.data().groups.iter().find(|g| g.id == id)?.host.clone()
    }

    pub fn save_profile(&self, name: &str, value: HostOverride) -> SaveHostResult {
        match value.normalized() {
            Err((field, e)) => SaveHostResult::Invalid { field, problem: e.into() },
            Ok(mut value) => {
                // A certificate decision belongs to one server, so it is not part of a profile.
                value.trust = Trust::Normal;
                let id = group_id(&format!(
                    "{name}\0{}",
                    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos())
                ));
                let name = tunvia_core::node::clean_name(name, "—");
                self.change(|d| d.profiles.push(HostProfile { id, name, value }));
                SaveHostResult::Saved { skipped: 0 }
            }
        }
    }

    pub fn rename_profile(&self, id: &str, name: &str) {
        self.change(|d| {
            if let Some(p) = d.profiles.iter_mut().find(|p| p.id == id) {
                p.name = tunvia_core::node::clean_name(name, "—");
            }
        });
    }

    fn uses(value: &HostOverride, profile: &HostOverride) -> bool {
        (&value.sni, &value.host, &value.address) == (&profile.sni, &profile.host, &profile.address)
    }

    /// Names of the servers and subscriptions that use a saved host.
    pub fn profile_users(&self, id: &str) -> Vec<String> {
        let data = self.data();
        let Some(p) = data.profiles.iter().find(|p| p.id == id) else { return vec![] };
        let own = |n: &Node| data.overrides.get(&n.id).is_some_and(|o| Self::uses(o, &p.value));
        let groups = data.groups.iter().filter(|g| g.host.as_ref().is_some_and(|h| Self::uses(h, &p.value)));
        let mut names: Vec<String> = groups.map(|g| if g.id == MANUAL { "★".into() } else { g.name.clone() }).collect();
        names.extend(data.nodes().filter(|(_, n)| own(n)).map(|(_, n)| n.name.clone()));
        names
    }

    pub fn delete_profile(&self, id: &str) {
        let used = self.change(|d| {
            let Some(at) = d.profiles.iter().position(|p| p.id == id) else { return false };
            let value = d.profiles.remove(at).value;
            let before = d.overrides.len();
            d.overrides.retain(|_, o| !Self::uses(o, &value));
            let mut used = d.overrides.len() != before;
            for g in &mut d.groups {
                if g.host.as_ref().is_some_and(|h| Self::uses(h, &value)) {
                    g.host = None;
                    used = true;
                }
            }
            used
        });
        if used {
            self.reconnect_if_running();
        }
    }

    pub fn first_close(&self) -> bool {
        if self.data().tray_hint_shown {
            return false;
        }
        self.change(|d| d.tray_hint_shown = true);
        true
    }
}

/// Ten at a time, so a long list neither floods the network nor takes for ever.
async fn capture_all(nodes: Vec<Node>) -> Vec<(String, Option<Trust>)> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut running = tokio::task::JoinSet::new();
    let mut waiting = nodes.into_iter();
    loop {
        while running.len() < 10 {
            let Some(n) = waiting.next() else { break };
            running.spawn(async move { (n.id.clone(), net::capture_pin(&n).await) });
        }
        match running.join_next().await {
            Some(Ok(result)) => out.push(result),
            Some(Err(_)) => {}
            None => return out,
        }
    }
}
