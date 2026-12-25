// SPDX-License-Identifier: GPL-3.0-or-later
//! The few Windows calls the app itself needs.
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
    SERVICE_QUERY_STATUS, SERVICE_STATUS_PROCESS,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn crypt(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: the input is only read, and the output is copied before it is freed.
    unsafe {
        let done = if protect {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), flags, &mut out)
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

/// Encrypts for the current Windows user (SPEC 7, rule 8).
pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    crypt(data, true)
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    crypt(data, false)
}

/// Opens a file, settings page or web page. `elevated` shows the Windows permission prompt.
pub fn open(target: &str, arguments: Option<&str>, elevated: bool) -> io::Result<()> {
    let (verb, target) = (wide(if elevated { "runas" } else { "open" }), wide(target));
    let arguments = arguments.map(wide);
    let arguments = arguments.as_ref().map_or(null(), |a| a.as_ptr());
    // SAFETY: every string is NUL-terminated and lives through the call.
    let code = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), arguments, null(), SW_SHOWNORMAL) };
    if code as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The process ID that Windows itself reports for our service.
pub fn service_pid() -> Option<u32> {
    // SAFETY: handles are closed, and the buffer size matches the structure.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return None;
        }
        let service = OpenServiceW(manager, wide(tunvia_core::ipc::SERVICE_NAME).as_ptr(), SERVICE_QUERY_STATUS);
        let mut status: SERVICE_STATUS_PROCESS = std::mem::zeroed();
        let mut needed = 0;
        let ok = !service.is_null()
            && QueryServiceStatusEx(
                service,
                SC_STATUS_PROCESS_INFO,
                (&raw mut status).cast(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            ) != 0;
        if !service.is_null() {
            CloseServiceHandle(service);
        }
        CloseServiceHandle(manager);
        (ok && status.dwProcessId != 0).then_some(status.dwProcessId)
    }
}

/// A command Windows runs once at the next sign-in of this user. None removes it.
pub fn set_run_once(command: Option<&str>) -> io::Result<()> {
    set_value(r"Software\Microsoft\Windows\CurrentVersion\RunOnce", "TunviaProxy", command)
}

fn set_value(key: &str, name: &str, text: Option<&str>) -> io::Result<()> {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (key, name) = (wide(key), wide(name));
    // SAFETY: every string is NUL-terminated, and the size given is the size of the text in bytes.
    let code = unsafe {
        match text.map(wide) {
            Some(t) => {
                let size = std::mem::size_of_val(t.as_slice()) as u32;
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, t.as_ptr().cast(), size)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// Removes a connection that a test made up.
#[cfg(test)]
pub fn remove_connection(name: &str) {
    let _ = set_value(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings\Connections", name, None);
}

/// Mica exists from build 22000 (Windows 11).
pub fn is_windows_11() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: the size given is the size of the buffer in bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").as_ptr(),
            wide("CurrentBuildNumber").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let text = String::from_utf16_lossy(&buffer);
    code == 0 && text.trim_end_matches('\0').parse::<u32>().is_ok_and(|b| b >= 22_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same call as for RunOnce, but under a name and key that Windows never runs.
    #[test]
    fn writes_and_removes_a_registry_text() {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings\Connections";
        let read = || {
            let path = format!(r"HKCU\{key}");
            let out =
                std::process::Command::new("reg").args(["query", &path, "/v", "Tunvia test text"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let command = r#""C:\Program Files\Tunvia\tunvia.exe" --restore-proxy"#;
        set_value(key, "Tunvia test text", Some(command)).unwrap();
        assert!(read().contains(command), "{}", read());
        set_value(key, "Tunvia test text", None).unwrap();
        assert!(!read().contains("Tunvia"));
    }

    #[test]
    fn encryption_round_trip() {
        let secret = b"vless://secret@server.example.com";
        let hidden = protect(secret).unwrap();
        assert!(!hidden.windows(6).any(|w| w == b"secret"));
        assert_eq!(unprotect(&hidden).unwrap(), secret);
        let mut broken = hidden;
        let middle = broken.len() / 2;
        broken[middle] ^= 1;
        assert!(unprotect(&broken).is_err());
    }
}
