// SPDX-License-Identifier: GPL-3.0-or-later
//! The last few log lines, redacted before they are stored. Nothing is written to disk.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const MAX_LINES: usize = 300;

#[derive(Clone, Default)]
pub struct LogBuf(Arc<Mutex<VecDeque<String>>>);

impl LogBuf {
    fn lock(&self) -> MutexGuard<'_, VecDeque<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, source: &str, line: &str) {
        let clean: String = line.chars().take(600).collect();
        let mut lines = self.lock();
        if lines.len() >= MAX_LINES {
            lines.pop_front();
        }
        lines.push_back(format!("[{source}] {}", tunvia_core::redact::redact(&strip_colour(&clean))));
    }

    pub fn text(&self) -> String {
        self.lock().iter().cloned().collect::<Vec<_>>().join("\r\n")
    }
}

/// Removes terminal colour codes, which would otherwise split up secrets.
pub fn strip_colour(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_only_redacted_lines() {
        let log = LogBuf::default();
        log.push("sing-box", "\u{1b}[31mERROR\u{1b}[0m dial tcp server.exa\u{1b}[0mmple.com:443: timeout");
        assert_eq!(log.text(), "[sing-box] ERROR dial tcp [hidden]: timeout");
        for i in 0..1000 {
            log.push("x", &i.to_string());
        }
        assert_eq!(log.text().lines().count(), MAX_LINES);
    }
}
