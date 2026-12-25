// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages between the app and the service (SPEC 10): a little-endian u32 length, then JSON.
//!
//! Every variant uses braces. serde ignores unknown fields on unit variants even with
//! `deny_unknown_fields`, which would break rule 1 of SPEC 7.
use crate::node::Node;
use crate::problem::ProblemKind;
use crate::rules::Rules;
use crate::subscription::MAX_SERVERS;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub const PROTOCOL: u32 = 3;
pub const PIPE_NAME: &str = r"\\.\pipe\tunvia-ipc";
pub const SERVICE_NAME: &str = "TunviaService";
pub const MAX_MESSAGE: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Request {
    Hello {
        protocol: u32,
    },
    Connect {
        nodes: Vec<Node>,
        selected: Option<String>,
        options: Options,
    },
    Disconnect {},
    /// None = automatic.
    Select {
        node_id: Option<String>,
    },
    /// Carries full servers, because the service does not know them while disconnected.
    TestLatency {
        nodes: Vec<Node>,
    },
    TestNode {
        node: Box<Node>,
    },
    Diagnostics {},
}

/// What on this PC uses the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    /// A TUN adapter carries everything.
    #[default]
    Vpn,
    /// A local proxy, which the app also sets as the Windows proxy of the current user.
    SystemProxy,
    /// Only a local proxy. Each program has to be set up to use it.
    Proxy,
}

pub const DEFAULT_PROXY_PORT: u16 = 2080;
/// Lower ports belong to well-known Windows services.
pub const MIN_PROXY_PORT: u16 = 1024;

/// Who answers name lookups that go through the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dns {
    #[default]
    Cloudflare,
    Google,
    Quad9,
    /// Also refuses ad and tracking names.
    Adguard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub mode: ConnectionMode,
    /// Loopback only. Not used in VPN mode.
    pub proxy_port: u16,
    pub route: RouteMode,
    pub block_ads: bool,
    pub strict_route: bool,
    pub stack: Stack,
    pub dns: Dns,
    pub rules: Rules,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: ConnectionMode::Vpn,
            proxy_port: DEFAULT_PROXY_PORT,
            route: RouteMode::Everything,
            block_ads: false,
            strict_route: true,
            stack: Stack::Mixed,
            dns: Dns::Cloudflare,
            rules: Rules::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteMode {
    Everything,
    Smart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stack {
    Mixed,
    Gvisor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum State {
    Off,
    Starting,
    Checking,
    /// `seconds` is how long the connection had been up when the event was sent.
    On {
        seconds: u64,
    },
    Stopping,
    Problem {
        kind: ProblemKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum NodeTestResult {
    AddressNotReached,
    TlsFailed,
    CertificateMismatch,
    HostRefused,
    /// Failed for a reason the core does not explain.
    NoAnswer,
    Works {
        ms: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    Hello {
        protocol: u32,
    },
    State {
        state: State,
        attempt: u64,
    },
    Traffic {
        up_bps: u64,
        down_bps: u64,
        /// Since this connection came up.
        up_total: u64,
        down_total: u64,
    },
    Active {
        node_id: String,
        latency_ms: Option<u32>,
    },
    Latency {
        node_id: String,
        ms: Option<u32>,
    },
    /// Where the connection comes out: what other people on the internet see.
    Exit {
        ip: IpAddr,
        country: Option<String>,
    },
    NodeTest {
        node_id: String,
        result: NodeTestResult,
    },
    /// Some XHTTP servers were left out because of the limit of 50.
    LeftOut {
        count: usize,
    },
    Diagnostics {
        text: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum MessageError {
    TooLarge,
    Malformed,
    TooManyServers,
    InvalidServer,
}

/// The size of the body that follows a header.
pub fn body_len(header: [u8; 4]) -> Result<usize, MessageError> {
    let len = u32::from_le_bytes(header) as usize;
    match len {
        0 => Err(MessageError::Malformed),
        n if n > MAX_MESSAGE => Err(MessageError::TooLarge),
        n => Ok(n),
    }
}

pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, MessageError> {
    let body = serde_json::to_vec(message).map_err(|_| MessageError::Malformed)?;
    if body.len() > MAX_MESSAGE {
        return Err(MessageError::TooLarge);
    }
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    Ok(out)
}

/// Parses and fully validates a request on the service side.
pub fn decode_request(body: &[u8]) -> Result<Request, MessageError> {
    let request: Request = serde_json::from_slice(body).map_err(|_| MessageError::Malformed)?;
    let check = |nodes: &[Node]| {
        if nodes.len() > MAX_SERVERS {
            return Err(MessageError::TooManyServers);
        }
        let mut ids = std::collections::HashSet::new();
        if nodes.iter().all(|n| n.validate().is_ok() && ids.insert(&n.id)) {
            Ok(())
        } else {
            Err(MessageError::InvalidServer)
        }
    };
    if let Request::Connect { options, .. } = &request {
        if options.proxy_port < MIN_PROXY_PORT || !options.rules.is_valid() {
            return Err(MessageError::Malformed);
        }
    }
    match &request {
        Request::Connect { nodes, .. } if nodes.is_empty() => return Err(MessageError::InvalidServer),
        Request::Connect { nodes, .. } | Request::TestLatency { nodes } => check(nodes)?,
        Request::TestNode { node } => check(std::slice::from_ref(node))?,
        _ => {}
    }
    Ok(request)
}

pub fn decode_event(body: &[u8]) -> Result<Event, MessageError> {
    serde_json::from_slice(body).map_err(|_| MessageError::Malformed)
}
