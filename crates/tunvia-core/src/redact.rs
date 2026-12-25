// SPDX-License-Identifier: GPL-3.0-or-later
//! Removes server addresses, IDs, passwords and links from log text (SPEC 7, rule 10).
use std::net::IpAddr;

const HIDDEN: &str = "[hidden]";

/// Names that are ours or public infrastructure, and useful when reading a log.
const KEEP: &[&str] =
    &["www.gstatic.com", "cp.cloudflare.com", "sing-box.exe", "xray.exe", "config.json", "xray.json", "cache.db"];

pub fn redact(line: &str) -> String {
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
    if uuid::Uuid::try_parse(t).is_ok() {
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

    #[test]
    fn keeps_useful_text() {
        for line in [
            "INFO[0000] sing-box started (0.35s)",
            "outbound/vless[n-1]: timeout after 1.5ms",
            "+0530 2026-12-25 02:11:49 WARN inbound/tun[tun-in]: started at Tunvia",
            "listening on 127.0.0.1:41002",
        ] {
            assert_eq!(redact(line), line);
        }
    }
}
