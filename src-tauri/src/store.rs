// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything the app remembers: one file, encrypted with DPAPI for the current user.
use crate::os;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use tunvia_core::host::{applies, can_apply, effective, pick_override, HostOverride, Trust};
use tunvia_core::ipc::{ConnectionMode, Dns, Options, RouteMode, Stack, DEFAULT_PROXY_PORT};
use tunvia_core::node::{engine, Engine, Node};
use tunvia_core::rules::Rules;
use tunvia_core::subscription::{Usage, DEFAULT_UPDATE_HOURS};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: ConnectionMode,
    pub proxy_port: u16,
    pub route: RouteMode,
    pub block_ads: bool,
    pub strict_route: bool,
    pub gvisor: bool,
    pub dns: Dns,
    pub rules: Rules,
    pub start_with_windows: bool,
    pub connect_on_start: bool,
    pub language: Language,
    pub theme: Theme,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    En,
    Si,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: ConnectionMode::Vpn,
            proxy_port: DEFAULT_PROXY_PORT,
            route: RouteMode::Everything,
            block_ads: false,
            strict_route: true,
            gvisor: false,
            dns: Dns::Cloudflare,
            rules: Rules::default(),
            start_with_windows: false,
            connect_on_start: false,
            language: Language::En,
            theme: Theme::System,
        }
    }
}

impl Settings {
    pub fn options(&self) -> Options {
        Options {
            mode: self.mode,
            proxy_port: self.proxy_port,
            route: self.route,
            block_ads: self.block_ads,
            strict_route: self.strict_route,
            stack: if self.gvisor { Stack::Gvisor } else { Stack::Mixed },
            dns: self.dns,
            rules: self.rules.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// None for servers that were added one by one.
    pub url: Option<String>,
    /// The user chose the name, so the provider's title no longer replaces it.
    #[serde(default)]
    pub renamed: bool,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default = "default_hours")]
    pub update_hours: u32,
    #[serde(default)]
    pub update_failed: bool,
    #[serde(default)]
    pub host: Option<HostOverride>,
}

fn default_hours() -> u32 {
    DEFAULT_UPDATE_HOURS
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostProfile {
    pub id: String,
    pub name: String,
    pub value: HostOverride,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub groups: Vec<Group>,
    /// Kept apart from the servers and keyed by `Node.id`, so an update never loses them.
    pub overrides: HashMap<String, HostOverride>,
    /// The provider's version of each server that was edited by hand.
    pub originals: HashMap<String, Node>,
    /// Pins that the app captured itself, after a full certificate check (SPEC 6.6).
    pub pins: HashMap<String, Trust>,
    pub profiles: Vec<HostProfile>,
    pub selected: Option<String>,
    pub settings: Settings,
    pub tray_hint_shown: bool,
}

pub const MANUAL: &str = "manual";

pub fn group_id(url: &str) -> String {
    Sha256::digest(url.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether this override can only work with a pinned key: another name is sent, the link did
/// not ask to skip checking, and sing-box (not Xray or Reality) checks the certificate.
pub fn needs_pin(node: &Node, value: &HostOverride) -> bool {
    let mut n = node.clone();
    n.host_override = Some(value.clone());
    let tls = node.tls.as_ref();
    value.trust == Trust::Normal
        && applies(node).sni
        && effective(&n).custom_sni
        && engine(node) == Engine::SingBox
        && tls.is_some_and(|t| t.reality.is_none() && !t.insecure)
}

impl Data {
    pub fn nodes(&self) -> impl Iterator<Item = (&Group, &Node)> {
        self.groups.iter().flat_map(|g| g.nodes.iter().map(move |n| (g, n)))
    }

    pub fn node(&self, id: &str) -> Option<(&Group, &Node)> {
        self.nodes().find(|(_, n)| n.id == id)
    }

    /// The override that is in use for a server, with a captured pin filled in.
    pub fn active_override(&self, group: &Group, node: &Node) -> Option<HostOverride> {
        let own = self.overrides.get(&node.id);
        let shared = group.host.as_ref().filter(|h| can_apply(node, h));
        let mut value = pick_override(own, shared)?.clone();
        if needs_pin(node, &value) {
            match self.pins.get(&node.id) {
                Some(pin) => value.trust = *pin,
                // A shared profile leaves this server alone. A server's own value stays, and
                // the full certificate check then refuses the connection.
                None if own.is_none_or(HostOverride::is_empty) => return None,
                None => {}
            }
        }
        Some(value)
    }

    pub fn resolved(&self, group: &Group, node: &Node) -> Node {
        Node { host_override: self.active_override(group, node), ..node.clone() }
    }

    /// Every server once, ready to be sent to the service.
    pub fn for_service(&self) -> Vec<Node> {
        let mut seen = std::collections::HashSet::new();
        self.nodes().filter(|(_, n)| seen.insert(n.id.clone())).map(|(g, n)| self.resolved(g, n)).collect()
    }

    /// Adds single servers. Returns how many are new.
    pub fn add_nodes(&mut self, nodes: Vec<Node>) -> usize {
        if !self.groups.iter().any(|g| g.id == MANUAL) {
            self.groups.insert(
                0,
                Group {
                    id: MANUAL.into(),
                    name: String::new(),
                    url: None,
                    renamed: false,
                    nodes: vec![],
                    usage: None,
                    updated_at: 0,
                    update_hours: DEFAULT_UPDATE_HOURS,
                    update_failed: false,
                    host: None,
                },
            );
        }
        let Some(group) = self.groups.iter_mut().find(|g| g.id == MANUAL) else { return 0 };
        let mut added = 0;
        for n in nodes {
            // Adding the link again brings the original back.
            self.originals.remove(&n.id);
            match group.nodes.iter_mut().find(|o| o.id == n.id) {
                Some(old) => *old = n,
                None => {
                    group.nodes.push(n);
                    added += 1;
                }
            }
        }
        added
    }

    /// Puts an edited server in place of every copy. The ID is still the original one.
    pub fn save_edit(&mut self, edited: Node) {
        let id = edited.id.clone();
        let mut original = None;
        for n in self.groups.iter_mut().flat_map(|g| g.nodes.iter_mut()).filter(|n| n.id == id) {
            original = Some(std::mem::replace(n, edited.clone()));
        }
        let Some(original) = original else { return };
        // A key captured from the old address says nothing about the new one.
        self.pins.remove(&id);
        let original = self.originals.entry(id.clone()).or_insert(original);
        if *original == edited {
            self.originals.remove(&id);
        }
    }

    /// Keeps the user's edits when a subscription sends its list again.
    pub fn keep_edits(&mut self, nodes: &mut [Node]) {
        for n in nodes {
            let Some(original) = self.originals.get_mut(&n.id) else { continue };
            let edited = self.groups.iter().flat_map(|g| &g.nodes).find(|o| o.id == n.id);
            if let Some(edited) = edited {
                *original = std::mem::replace(n, edited.clone());
            }
        }
    }

    /// Forgets what belonged to servers that no longer exist anywhere.
    pub fn tidy(&mut self) {
        self.groups.retain(|g| g.url.is_some() || !g.nodes.is_empty());
        let ids: std::collections::HashSet<String> = self.nodes().map(|(_, n)| n.id.clone()).collect();
        self.overrides.retain(|id, _| ids.contains(id));
        self.pins.retain(|id, _| ids.contains(id));
        self.originals.retain(|id, _| ids.contains(id));
        if self.selected.as_ref().is_some_and(|s| !ids.contains(s)) {
            self.selected = None;
        }
    }
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open(folder: &Path) -> io::Result<(Self, Data)> {
        std::fs::create_dir_all(folder)?;
        let path = folder.join("data.bin");
        let data = match std::fs::read(&path) {
            Ok(bytes) => {
                os::unprotect(&bytes).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| {
                    // Keep the unreadable file instead of overwriting it.
                    let _ = std::fs::rename(&path, folder.join("data.unreadable"));
                    Data::default()
                })
            }
            Err(_) => Data::default(),
        };
        Ok((Self { path }, data))
    }

    /// Writes a new file and then swaps it in, so a crash never leaves half a file.
    pub fn save(&self, data: &Data) -> io::Result<()> {
        let bytes = os::protect(&serde_json::to_vec(data)?)?;
        let temporary = self.path.with_extension("new");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tunvia_core::edit::Draft;
    use tunvia_core::host::Sha256Value;
    use tunvia_core::links::parse_link;

    fn node(text: &str) -> Node {
        parse_link(text).unwrap()
    }

    fn sni(name: &str) -> HostOverride {
        HostOverride { sni: Some(name.into()), ..Default::default() }
    }

    fn sample() -> Data {
        let mut data = Data::default();
        data.add_nodes(vec![
            node("trojan://password@a.example.com:443"),
            node("ss://aes-128-gcm:secret@b.example.com:8388"),
            node("trojan://password@c.example.com:443?type=xhttp"),
        ]);
        data
    }

    #[test]
    fn saves_encrypted() {
        let folder = std::env::temp_dir().join(format!("tunvia-store-{}", std::process::id()));
        let (store, _) = Store::open(&folder).unwrap();
        store.save(&sample()).unwrap();
        let raw = std::fs::read(folder.join("data.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("example.com"));
        assert_eq!(Store::open(&folder).unwrap().1.nodes().count(), 3);
        std::fs::write(folder.join("data.bin"), b"damaged").unwrap();
        assert_eq!(Store::open(&folder).unwrap().1.nodes().count(), 0);
        assert!(folder.join("data.unreadable").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn override_survives_an_update() {
        let mut data = sample();
        let id = data.groups[0].nodes[0].id.clone();
        data.overrides.insert(id.clone(), sni("custom.example.net"));
        data.groups[0].nodes = vec![node("trojan://password@a.example.com:443#new-name")];
        data.tidy();
        assert!(data.overrides.contains_key(&id));
        data.groups[0].nodes.clear();
        data.tidy();
        assert!(data.overrides.is_empty());
    }

    #[test]
    fn an_edit_survives_an_update_and_can_be_undone() {
        let mut data = sample();
        let old = data.groups[0].nodes[0].clone();
        let mut draft = Draft::of(&old);
        draft.server = "moved.example.com".into();
        data.selected = Some(old.id.clone());
        data.pins.insert(old.id.clone(), Trust::Pinned { sha256: Sha256Value([3; 32]) });
        data.save_edit(draft.apply(&old).unwrap());
        assert!(data.pins.is_empty());

        // The provider sends the same server under a new name.
        let mut fresh = vec![node("trojan://password@a.example.com:443#new-name")];
        data.keep_edits(&mut fresh);
        data.groups[0].nodes = fresh;
        data.tidy();
        assert_eq!(data.node(&old.id).unwrap().1.server, "moved.example.com");
        assert_eq!(data.selected.as_ref(), Some(&old.id));

        let original = data.originals[&old.id].clone();
        assert_eq!(original.name, "new-name");
        data.save_edit(original);
        assert!(data.originals.is_empty());
        assert_eq!(data.node(&old.id).unwrap().1.server, "a.example.com");
    }

    /// Files from the first version have none of the new fields.
    #[test]
    fn reads_older_files() {
        let mut old = serde_json::to_value(sample()).unwrap();
        old.as_object_mut().unwrap().remove("originals");
        old["groups"][0].as_object_mut().unwrap().remove("renamed");
        for key in ["mode", "proxy_port"] {
            old["settings"].as_object_mut().unwrap().remove(key);
        }
        let data: Data = serde_json::from_value(old).unwrap();
        assert_eq!(data.nodes().count(), 3);
        assert_eq!(data.settings, Settings::default());
    }

    #[test]
    fn shared_profile_needs_a_pin_for_each_server() {
        let mut data = sample();
        data.groups[0].host = Some(sni("custom.example.net"));
        let pin = Trust::Pinned { sha256: Sha256Value([3; 32]) };
        let trust =
            |d: &Data| d.for_service().iter().map(|n| n.host_override.as_ref().map(|o| o.trust)).collect::<Vec<_>>();
        // No pin yet: Trojan is left alone, Shadowsocks has no SNI, XHTTP checks the original name.
        assert_eq!(trust(&data), [None, None, Some(Trust::Normal)]);
        let id = data.groups[0].nodes[0].id.clone();
        data.pins.insert(id.clone(), pin);
        assert_eq!(trust(&data), [Some(pin), None, Some(Trust::Normal)]);
        // The server's own value wins.
        data.overrides.insert(id, sni("own.example.net"));
        assert_eq!(data.for_service()[0].host_override.as_ref().unwrap().sni.as_deref(), Some("own.example.net"));
    }
}
