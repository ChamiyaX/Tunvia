// SPDX-License-Identifier: GPL-3.0-or-later
//! The Windows proxy of the current user (SPEC 6.9). Set only while a "System proxy"
//! connection is up. The settings from before are written to disk first, so they come back
//! even when the app, or the whole PC, stopped without warning.
use crate::os;
use serde::{Deserialize, Serialize};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::time::Duration;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Networking::WinInet::{
    InternetQueryOptionW, InternetSetOptionW, INTERNET_OPTION_PER_CONNECTION_OPTION, INTERNET_OPTION_REFRESH,
    INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_PER_CONN_AUTOCONFIG_URL, INTERNET_PER_CONN_FLAGS,
    INTERNET_PER_CONN_OPTIONW, INTERNET_PER_CONN_OPTION_LISTW, INTERNET_PER_CONN_PROXY_BYPASS,
    INTERNET_PER_CONN_PROXY_SERVER, PROXY_TYPE_DIRECT, PROXY_TYPE_PROXY,
};

/// The app started with this only puts the old settings back.
pub const RESTORE: &str = "--restore-proxy";

/// Home networks and this PC itself never go through the proxy.
const BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;\
172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;169.254.*;<local>";

/// A development build must never change the real proxy, so it uses a connection nobody has.
const CONNECTION: Option<&str> = if cfg!(feature = "dev-service") { Some("Tunvia development") } else { None };

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct Values {
    flags: u32,
    server: String,
    bypass: String,
    script: String,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    before: Values,
    port: u16,
}

fn address(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

impl Values {
    fn ours(port: u16) -> Self {
        Self {
            flags: PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY,
            server: address(port),
            bypass: BYPASS.into(),
            script: String::new(),
        }
    }

    /// Whether Windows uses this port of ours. Anything else belongs to the user or another app.
    fn uses(&self, port: u16) -> bool {
        self.flags & PROXY_TYPE_PROXY != 0 && self.server == address(port)
    }
}

pub struct SystemProxy {
    file: PathBuf,
    connection: Option<Vec<u16>>,
    /// Registry entry that restores the proxy at the next sign-in.
    after_restart: bool,
}

impl SystemProxy {
    pub fn new(folder: &Path) -> Self {
        Self {
            file: folder.join("proxy.bin"),
            connection: CONNECTION.map(os::wide),
            after_restart: !cfg!(feature = "dev-service"),
        }
    }

    fn saved(&self) -> Option<Saved> {
        serde_json::from_slice(&os::unprotect(&std::fs::read(&self.file).ok()?).ok()?).ok()
    }

    /// Points Windows to the local proxy, and checks that Windows accepted it.
    pub fn set(&self, port: u16) -> io::Result<()> {
        let now = self.read()?;
        let saved = self.saved();
        if saved.as_ref().is_some_and(|s| s.port == port) && now.uses(port) {
            return Ok(());
        }
        let before = match saved {
            // An old value of ours is not what the user had.
            Some(s) if now.uses(s.port) => s.before,
            _ if now.uses(port) => Values { flags: PROXY_TYPE_DIRECT, ..Values::default() },
            _ => now,
        };
        let bytes = os::protect(&serde_json::to_vec(&Saved { before, port })?)?;
        std::fs::write(&self.file, bytes)?;
        if self.after_restart {
            let exe = std::env::current_exe()?;
            os::set_run_once(Some(&format!("\"{}\" {RESTORE}", exe.display())))?;
        }
        let done = self.write(&Values::ours(port)).and_then(|()| self.read());
        if done.is_ok_and(|v| v.uses(port)) {
            return Ok(());
        }
        self.restore();
        Err(io::Error::other("Windows did not accept the proxy"))
    }

    /// Puts the old settings back, unless somebody else has changed them since.
    pub fn restore(&self) {
        let Some(saved) = self.saved() else { return };
        let Ok(now) = self.read() else { return };
        if now.uses(saved.port) && self.write(&saved.before).is_err() {
            return; // The file stays, so the next start tries again.
        }
        let _ = std::fs::remove_file(&self.file);
        if self.after_restart {
            let _ = os::set_run_once(None);
        }
    }

    /// For a start after a crash or an uninstall: a proxy that still answers is in use.
    pub fn restore_if_dead(&self) {
        let Some(saved) = self.saved() else { return };
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, saved.port));
        if TcpStream::connect_timeout(&at, Duration::from_secs(1)).is_err() {
            self.restore();
        }
    }

    fn list(&self, options: &mut [INTERNET_PER_CONN_OPTIONW]) -> INTERNET_PER_CONN_OPTION_LISTW {
        INTERNET_PER_CONN_OPTION_LISTW {
            dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
            pszConnection: self.connection.as_ref().map_or(null(), |c| c.as_ptr()).cast_mut(),
            dwOptionCount: options.len() as u32,
            dwOptionError: 0,
            pOptions: options.as_mut_ptr(),
        }
    }

    fn read(&self) -> io::Result<Values> {
        let mut options = [
            INTERNET_PER_CONN_FLAGS,
            INTERNET_PER_CONN_PROXY_SERVER,
            INTERNET_PER_CONN_PROXY_BYPASS,
            INTERNET_PER_CONN_AUTOCONFIG_URL,
        ]
        .map(|o| INTERNET_PER_CONN_OPTIONW { dwOption: o, ..Default::default() });
        let mut list = self.list(&mut options);
        let mut size = list.dwSize;
        // SAFETY: the list and its options outlive the call, and the size is the list's own.
        let ok = unsafe {
            InternetQueryOptionW(null(), INTERNET_OPTION_PER_CONNECTION_OPTION, (&raw mut list).cast(), &mut size)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = |o: &INTERNET_PER_CONN_OPTIONW| {
            // SAFETY: Windows returned either null or a NUL-terminated string that we must free.
            unsafe {
                let start = o.Value.pszValue;
                if start.is_null() {
                    return String::new();
                }
                let len = (0..).take_while(|i| *start.add(*i) != 0).count();
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, len));
                GlobalFree(start.cast());
                text
            }
        };
        // SAFETY: the flags option holds a number.
        let flags = unsafe { options[0].Value.dwValue };
        Ok(Values { flags, server: text(&options[1]), bypass: text(&options[2]), script: text(&options[3]) })
    }

    fn write(&self, values: &Values) -> io::Result<()> {
        let mut texts = [&values.server, &values.bypass, &values.script].map(os::wide);
        let mut options = [INTERNET_PER_CONN_OPTIONW::default(); 4];
        options[0].dwOption = INTERNET_PER_CONN_FLAGS;
        options[0].Value.dwValue = values.flags;
        let kinds = [INTERNET_PER_CONN_PROXY_SERVER, INTERNET_PER_CONN_PROXY_BYPASS, INTERNET_PER_CONN_AUTOCONFIG_URL];
        for ((option, kind), text) in options[1..].iter_mut().zip(kinds).zip(&mut texts) {
            option.dwOption = kind;
            option.Value.pszValue = text.as_mut_ptr();
        }
        let list = self.list(&mut options);
        // SAFETY: every string is NUL-terminated and lives through the calls.
        unsafe {
            if InternetSetOptionW(null(), INTERNET_OPTION_PER_CONNECTION_OPTION, (&raw const list).cast(), list.dwSize)
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            // Programs that are already running read the settings again.
            InternetSetOptionW(null(), INTERNET_OPTION_SETTINGS_CHANGED, null(), 0);
            InternetSetOptionW(null(), INTERNET_OPTION_REFRESH, null(), 0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses a connection name that nobody has, so the PC's real proxy is never touched.
    fn lab(name: &str) -> (SystemProxy, PathBuf) {
        let folder = std::env::temp_dir().join(format!("tunvia-proxy-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let connection = Some(os::wide(format!("Tunvia test {name}")));
        (SystemProxy { file: folder.join("proxy.bin"), connection, after_restart: false }, folder)
    }

    fn end(p: &SystemProxy, name: &str, folder: &Path) {
        assert!(!p.file.exists());
        os::remove_connection(&format!("Tunvia test {name}"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn company() -> Values {
        Values {
            flags: PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY,
            server: "proxy.example.com:8080".into(),
            bypass: "*.example.com".into(),
            script: "http://example.com/a.pac".into(),
        }
    }

    #[test]
    fn puts_the_old_settings_back() {
        let (p, folder) = lab("back");
        p.write(&company()).unwrap();
        p.set(2080).unwrap();
        assert_eq!(p.read().unwrap(), Values::ours(2080));
        // Again, and with another port, as after a crash. The first settings must survive.
        p.set(2080).unwrap();
        p.set(2090).unwrap();
        assert!(p.read().unwrap().uses(2090));
        p.restore();
        assert_eq!(p.read().unwrap(), company());
        p.restore();
        assert_eq!(p.read().unwrap(), company());
        end(&p, "back", &folder);
    }

    #[test]
    fn leaves_a_proxy_of_another_app_alone() {
        let (p, folder) = lab("other");
        p.set(2080).unwrap();
        p.write(&company()).unwrap();
        p.restore();
        assert_eq!(p.read().unwrap(), company());
        end(&p, "other", &folder);
    }

    #[test]
    fn a_living_proxy_stays_and_a_dead_one_goes() {
        let (p, folder) = lab("dead");
        let living = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = living.local_addr().unwrap().port();
        p.set(port).unwrap();
        p.restore_if_dead();
        assert!(p.read().unwrap().uses(port));
        drop(living);
        p.restore_if_dead();
        assert!(!p.read().unwrap().uses(port));
        end(&p, "dead", &folder);
    }
}
