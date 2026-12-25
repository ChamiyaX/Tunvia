// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's own choice of apps and sites (SPEC 6.10).
use crate::host::{normalize_host, HostError};
use serde::{Deserialize, Serialize};
use std::fmt;

/// For each list. More than anyone types by hand, and far below the message limit.
pub const MAX_ENTRIES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppsMode {
    #[default]
    All,
    /// Only the listed apps use the VPN.
    Only,
    /// Every app except the listed ones.
    Except,
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub apps_mode: AppsMode,
    /// File names such as `chrome.exe`, never paths.
    pub apps: Vec<String>,
    /// Sites that do not use the server, with everything under them.
    pub direct: Vec<String>,
    pub blocked: Vec<String>,
}

/// Counts only: what somebody visits must never reach a log or the diagnostics.
impl fmt::Debug for Rules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (apps, direct, blocked) = (self.apps.len(), self.direct.len(), self.blocked.len());
        write!(f, "Rules({:?}, {apps} apps, {direct} direct, {blocked} blocked)", self.apps_mode)
    }
}

impl Rules {
    pub fn is_valid(&self) -> bool {
        let short = [&self.apps, &self.direct, &self.blocked].iter().all(|l| l.len() <= MAX_ENTRIES);
        short
            && self.apps.iter().all(|a| app_ok(a))
            && self.direct.iter().chain(&self.blocked).all(|s| clean_site(s).as_ref() == Some(s))
    }

    /// Drops what is wrong or there twice, so that the service accepts the rest.
    pub fn cleaned(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.apps.retain(|a| app_ok(a) && seen.insert(a.to_lowercase()));
        for list in [&mut self.direct, &mut self.blocked] {
            let mut out: Vec<String> = Vec::new();
            for site in list.iter().filter_map(|s| clean_site(s)) {
                if !out.contains(&site) {
                    out.push(site);
                }
            }
            *list = out;
        }
        for list in [&mut self.apps, &mut self.direct, &mut self.blocked] {
            list.truncate(MAX_ENTRIES);
        }
        self
    }

    /// An empty list means every app. "Only these" with nothing in it would protect nothing.
    pub fn apps_in_use(&self) -> AppsMode {
        if self.apps.is_empty() {
            AppsMode::All
        } else {
            self.apps_mode
        }
    }
}

/// The name of a program file. Anything that could be a path is refused.
pub fn app_ok(name: &str) -> bool {
    let stem = name.len().checked_sub(4).and_then(|at| name.split_at_checked(at));
    name.len() <= 128
        && stem.is_some_and(|(s, end)| !s.trim().is_empty() && end.eq_ignore_ascii_case(".exe"))
        && !name.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
}

/// `example.com` from a name or a pasted address. Addresses made of numbers are not sites.
pub fn clean_site(text: &str) -> Option<String> {
    let host = match normalize_host(text) {
        Ok(host) => host,
        Err(HostError::Suggest(host)) => host,
        Err(_) => return None,
    };
    let host = host.trim_start_matches("www.").to_ascii_lowercase();
    let is_name = host.contains('.') && host.parse::<std::net::IpAddr>().is_err();
    is_name.then_some(host)
}

/// Matches the file name at the end of a path. Windows ignores upper and lower case.
pub(crate) fn app_pattern(name: &str) -> String {
    let mut out = String::from(r"(?i)[\\/]");
    for c in name.chars() {
        if c.is_ascii() && !c.is_ascii_alphanumeric() {
            out.push('\\');
        }
        out.push(c);
    }
    out + "$"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_a_name_and_never_a_path() {
        for good in ["chrome.exe", "My App (x64).EXE", "සිංහල.exe"] {
            assert!(app_ok(good), "{good}");
        }
        let long = format!("{}.exe", "a".repeat(200));
        for bad in [
            "",
            ".exe",
            " .exe",
            "chrome",
            r"C:\a\b.exe",
            "../b.exe",
            "a.exe:x.exe",
            "a\n.exe",
            "a*.exe",
            "é.ex",
            &long,
        ] {
            assert!(!app_ok(bad), "{bad:?}");
        }
        assert_eq!(app_pattern("a b+.exe"), r"(?i)[\\/]a\ b\+\.exe$");
    }

    #[test]
    fn a_site_is_read_from_what_people_paste() {
        for (text, site) in [
            ("example.com", Some("example.com")),
            (" https://www.Example.com/a?b=1 ", Some("example.com")),
            ("සිංහල.lk", Some("xn--fzc2jqaf2e.lk")),
            ("localhost", None),
            ("192.0.2.1", None),
            ("two words", None),
            ("", None),
        ] {
            assert_eq!(clean_site(text).as_deref(), site, "{text:?}");
        }
    }

    #[test]
    fn cleaning_gives_what_the_service_accepts() {
        let dirty = Rules {
            apps_mode: AppsMode::Only,
            apps: vec!["a.exe".into(), "A.exe".into(), r"C:\x.exe".into()],
            direct: vec!["https://example.com/".into(), "example.com".into(), "bad name".into()],
            blocked: (0..300).map(|i| format!("s{i}.example")).collect(),
        };
        assert!(!dirty.is_valid());
        let clean = dirty.cleaned();
        assert!(clean.is_valid());
        assert_eq!((clean.apps.len(), clean.direct.len(), clean.blocked.len()), (1, 1, MAX_ENTRIES));
    }

    #[test]
    fn a_log_shows_only_counts() {
        let r = Rules { direct: vec!["private.example".into()], ..Rules::default() };
        assert_eq!(format!("{r:?}"), "Rules(All, 0 apps, 1 direct, 0 blocked)");
    }
}
