// SPDX-License-Identifier: GPL-3.0-or-later
//! Removes server addresses, IDs, passwords and links from log text (SPEC 7, rule 10).
use std::net::IpAddr;

const HIDDEN: &str = "[hidden]";

/// Names that are ours or public infrastructure, and useful when reading a log.
const KEEP: &[&str] =
    &["www.gstatic.com", "cp.cloudflare.com", "sing-box.exe", "xray.exe", "config.json", "xray.json", "cache.db"];

pub fn redact(line: &str) -> String {
    let line = &hide_user_folder(line);
    let mut out = String::with_capacity(line.len());
    let mut token = String::new();
    // Splits on anything that cannot be part of a host, ID or link-safe secret.
    for c in line.chars() {
        if c.is_alphanumeric() || "-_.:+~%".contains(c) {
            token.push(c);
        } else {
            push_token(&mut out, &token);
            token.clear();
            out.push(c);
        }
    }
    push_token(&mut out, &token);
    out
}

/// `C:\Users\Name\app.exe`: the core logs the path of each program, and it names the person.
fn hide_user_folder(line: &str) -> String {
    const FOLDER: &str = "users";
    let slash = |c: char| c == '\\' || c == '/';
    let lower = line.to_ascii_lowercase(); // Keeps every byte position.
    let (mut out, mut done) = (String::with_capacity(line.len()), 0);
    for (at, _) in lower.match_indices(FOLDER) {
        let after = at + FOLDER.len();
        let name = line.len() - line[after..].trim_start_matches(slash).len();
        // Only a folder on a drive: `/users/` in a web address is something else.
        let on_drive = line[..at].ends_with(slash) && line[..at].trim_end_matches(slash).ends_with(':');
        if at < done || name == after || !on_drive {
            continue;
        }
        out.push_str(&line[done..name]);
        out.push_str(HIDDEN);
        done = line[name..].find(slash).map_or(line.len(), |end| name + end);
    }
    out + &line[done..]
}

/// An address with something attached, such as `tcp:203.0.113.9:443` or `203.0.113.9:443-`.
fn holds_address(t: &str) -> bool {
    let public = |ip: IpAddr| !ip.is_loopback() && !ip.is_unspecified();
    let v4 = t
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|p| p.trim_matches('.').parse::<std::net::Ipv4Addr>().ok())
        .any(|ip| public(ip.into()));
    let bare = t.split('%').next().unwrap_or_default().trim_matches(|c| "-+~".contains(c));
    let bare = bare.strip_prefix("tcp:").or_else(|| bare.strip_prefix("udp:")).unwrap_or(bare);
    let v6 = |a: &str| a.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| public(ip.into()));
    // An IPv6 address that ends in an IPv4 one was already judged by those numbers.
    v4 || (!bare.contains('.') && (v6(bare) || bare.rsplit_once(':').is_some_and(|(a, _)| v6(a))))
}

fn push_token(out: &mut String, token: &str) {
    let core = token.trim_matches(|c| c == ':' || c == '.');
    if core.is_empty() || !is_sensitive(core) {
        out.push_str(token);
        return;
    }
    let start = token.find(core).unwrap_or(0);
    out.push_str(&token[..start]);
    out.push_str(HIDDEN);
    out.push_str(&token[start + core.len()..]);
}

fn is_sensitive(t: &str) -> bool {
    let (host, _) = match t.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
        _ => (t, None),
    };
    if KEEP.contains(&t) || KEEP.contains(&host) {
        return false;
    }
    if let Ok(ip) = t.parse::<IpAddr>().or_else(|_| host.parse::<IpAddr>()) {
        return !ip.is_loopback() && !ip.is_unspecified();
    }
    if holds_address(t) || uuid::Uuid::try_parse(t).is_ok() {
        return true;
    }
    let is_name = |h: &str| {
        let last = h.rsplit('.').next().unwrap_or_default();
        h.contains('.')
            && last.len() >= 2
            && last.chars().any(char::is_alphabetic)
            && last.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    // Durations such as "1.5ms" look like names too.
    let duration = |h: &str| {
        h.starts_with(|c: char| c.is_ascii_digit())
            && ["s", "ms", "µs", "ns"].iter().any(|u| h.ends_with(u))
            && h.trim_end_matches(char::is_alphabetic).parse::<f64>().is_ok()
    };
    if (is_name(host) && !duration(host)) || t.split(':').any(|p| is_name(p) && !duration(p) && !KEEP.contains(&p)) {
        return true;
    }
    // Long random-looking text: keys, passwords, tokens.
    t.len() >= 20 && t.chars().any(|c| c.is_ascii_digit()) && t.chars().any(char::is_alphabetic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_details() {
        let secrets = [
            "bf000d23-0752-40b4-affe-68f7707a9661",
            "server.example.com",
            "203.0.113.9",
            "2001:db8::1",
            "ලංකා.example",
            "c2VjcmV0LXBhc3N3b3JkLTEyMzQ1",
        ];
        for s in secrets {
            for line in [
                format!("ERROR dial tcp {s}: i/o timeout"),
                format!("open connection to {s}:443 using outbound/vless[n-1]"),
                format!("https://{s}/sub?token={s}"),
                format!("\"server\":\"{s}\",x={s}"),
                format!("lookup [{s}]:443"),
            ] {
                let out = redact(&line);
                assert!(!out.contains(s), "{line} -> {out}");
            }
        }
    }

    // Both cores attach things to an address, and it used to pass through unhidden.
    #[test]
    fn hides_addresses_with_something_attached() {
        for line in [
            "read tcp 198.51.100.7:50000->203.0.113.9:443: i/o timeout",
            "dialing TCP to tcp:203.0.113.9:443",
            "default route for udp:203.0.113.9:53",
            "accepted udp:2001:db8::7:443",
            "dial [2001:db8::7%eth0]:443",
            "::ffff:203.0.113.9 +203.0.113.9 ~203.0.113.9 203.0.113.9- node-203.0.113.9",
        ] {
            let out = redact(line);
            for s in ["203.0.113", "198.51.100", "2001:db8"] {
                assert!(!out.contains(s), "{line} -> {out}");
            }
        }
    }

    #[test]
    fn hides_the_windows_user() {
        for (line, want) in [
            (r"found process path: C:\Users\Kamal\App\a b", r"found process path: C:\Users\[hidden]\App\a b"),
            (r"open C:\\Users\\Kamal Perera\\x", r"open C:\\Users\\[hidden]\\x"),
            ("c:/users/ශ්‍රී", "c:/users/[hidden]"),
            ("3 users connected", "3 users connected"),
        ] {
            assert_eq!(redact(line), want);
        }
    }

    #[test]
    fn keeps_useful_text() {
        for line in [
            "INFO[0000] sing-box started (0.35s)",
            "outbound/vless[n-1]: timeout after 1.5ms",
            "+0530 2026-12-25 02:11:49 WARN inbound/tun[tun-in]: started at Tunvia",
            "listening on 127.0.0.1:41002",
            "accepted tcp:127.0.0.1:41002",
        ] {
            assert_eq!(redact(line), line);
        }
    }
}
