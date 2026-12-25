// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns pasted text, files, QR images and tunvia:// links into something to add.
use std::path::Path;
use tunvia_core::subscription::{self, Parsed};

pub const MAX_FILE: u64 = 5 * 1024 * 1024;

#[derive(Debug)]
pub enum Source {
    /// A subscription address.
    Url {
        url: String,
        secure: bool,
    },
    Servers(Parsed),
}

pub fn read_text(text: &str) -> Source {
    let text = text.trim();
    if !text.contains(char::is_whitespace) {
        let lower = text.to_ascii_lowercase();
        let secure = lower.starts_with("https://");
        if (secure || lower.starts_with("http://")) && host_of(text).is_some() {
            return Source::Url { url: text.to_owned(), secure };
        }
    }
    Source::Servers(subscription::parse(text.as_bytes()))
}

pub fn host_of(url: &str) -> Option<String> {
    let url = tauri::Url::parse(url).ok()?;
    url.host_str().map(str::to_owned)
}

/// `tunvia://import?url=<encoded>` or `tunvia://import/<link>`. Returns the text to import.
pub fn read_deep_link(link: &str) -> Option<String> {
    let scheme = link.get(..9)?;
    if !scheme.eq_ignore_ascii_case("tunvia://") || link.len() > 64 * 1024 {
        return None;
    }
    let parsed = tauri::Url::parse(link).ok()?;
    if let Some((_, value)) = parsed.query_pairs().find(|(k, _)| k == "url") {
        return Some(value.into_owned()).filter(|v| !v.is_empty());
    }
    let rest = link[9..].strip_prefix("import/")?;
    let decoded = percent_decode(rest);
    (!decoded.is_empty()).then_some(decoded)
}

fn percent_decode(text: &str) -> String {
    // Only decode a link that was encoded as a whole; otherwise its own escapes must stay.
    if text.contains("://") {
        return text.to_owned();
    }
    let query = format!("v={}", text.replace('+', "%2B"));
    let url = tauri::Url::parse(&format!("x://x/?{query}")).ok();
    url.and_then(|u| u.query_pairs().next().map(|(_, v)| v.into_owned())).unwrap_or_default()
}

/// Every QR code in a picture, one per line.
pub fn read_qr(picture: image::DynamicImage) -> Option<String> {
    let mut prepared = rqrr::PreparedImage::prepare(picture.to_luma8());
    let codes: Vec<String> =
        prepared.detect_grids().into_iter().filter_map(|g| g.decode().ok().map(|(_, text)| text)).collect();
    (!codes.is_empty()).then(|| codes.join("\n"))
}

pub fn read_picture(bytes: &[u8]) -> Option<String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    read_qr(reader.decode().ok()?)
}

/// A text file with links, or a picture of a QR code.
pub fn read_file(path: &Path) -> Option<String> {
    let info = std::fs::metadata(path).ok()?;
    if !info.is_file() || info.len() > MAX_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    match image::guess_format(&bytes) {
        Ok(_) => read_picture(&bytes),
        Err(_) => Some(String::from_utf8_lossy(&bytes).into_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_kinds() {
        assert!(matches!(read_text(" https://sub.example.com/a?b=c "), Source::Url { secure: true, .. }));
        assert!(matches!(read_text("HTTP://sub.example.com/a"), Source::Url { secure: false, .. }));
        assert!(matches!(read_text("trojan://p@a.example.com:443"), Source::Servers(p) if p.nodes.len() == 1));
        assert!(matches!(read_text("file:///C:/Windows/win.ini"), Source::Servers(p) if p.nodes.is_empty()));
    }

    #[test]
    fn deep_links() {
        let want = "https://sub.example.com/a?token=1&x=2";
        let link = "tunvia://import?url=https%3A%2F%2Fsub.example.com%2Fa%3Ftoken%3D1%26x%3D2";
        assert_eq!(read_deep_link(link).as_deref(), Some(want));
        let link = "tunvia://import/https%3A%2F%2Fsub.example.com%2Fa%3Ftoken%3D1%26x%3D2";
        assert_eq!(read_deep_link(link).as_deref(), Some(want));
        let plain = "trojan://p%40ss@a.example.com:443#One%20two";
        assert_eq!(read_deep_link(&format!("tunvia://import/{plain}")).as_deref(), Some(plain));
        for bad in ["tunvia://", "tunvia://run/calc.exe", "https://example.com", "ශ්‍රී", "tunvia://import/"]
        {
            assert_eq!(read_deep_link(bad), None, "{bad}");
        }
    }
}
