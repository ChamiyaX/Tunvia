// SPDX-License-Identifier: GPL-3.0-or-later
//! Small safe wrappers around the Windows calls the service needs.
use sha2::{Digest, Sha256};
use std::ffi::{c_void, OsStr, OsString};
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL, WRITE_DAC,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, FOLDERID_ProgramFiles, SHGetKnownFolderPath};

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn ok(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn win32(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

// ---------------------------------------------------------------- folders

/// Asks Windows instead of reading an environment variable.
fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut raw: *mut u16 = null_mut();
    // SAFETY: `raw` receives a string that we copy and then free, as documented.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, null_mut(), &mut raw);
        let result = if hr == 0 && !raw.is_null() {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            Ok(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len))))
        } else {
            Err(io::Error::other("known folder not found"))
        };
        CoTaskMemFree(raw as *const c_void);
        result
    }
}

pub fn program_files() -> io::Result<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

pub fn data_dir() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramData)?.join("Tunvia"))
}

pub fn install_dir() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.parent().map(Path::to_path_buf).ok_or_else(|| io::Error::other("no install folder"))
}

/// A normal user must not be able to replace the programs that run as SYSTEM.
pub fn is_under_program_files(dir: &Path) -> bool {
    let (Ok(root), Ok(dir)) = (program_files().and_then(std::fs::canonicalize), std::fs::canonicalize(dir)) else {
        return false;
    };
    dir != root && dir.starts_with(root)
}

pub struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub fn from_sddl(sddl: &str) -> io::Result<Self> {
        let mut raw = null_mut();
        let text = wide(sddl);
        // SAFETY: valid NUL-terminated input; the result is freed in Drop.
        ok(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut raw, null_mut())
        })?;
        Ok(Self(raw))
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }

    fn dacl(&self) -> io::Result<*mut ACL> {
        let (mut present, mut defaulted, mut acl) = (0, 0, null_mut());
        // SAFETY: self.0 is a valid descriptor for the life of self.
        ok(unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted) })?;
        if present == 0 || acl.is_null() {
            return Err(io::Error::other("descriptor has no DACL"));
        }
        Ok(acl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion call above.
        unsafe { LocalFree(self.0) };
    }
}

// SAFETY: the descriptor is immutable after creation.
unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

/// SYSTEM and Administrators only, inherited by everything inside.
const DATA_SDDL: &str = "D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// Creates or checks the service's folder. Refuses links and folders owned by anyone else,
/// because a normal user can create folders in ProgramData before we do.
pub fn secure_folder(path: &Path) -> io::Result<()> {
    secure_folder_for(path, &["S-1-5-18", "S-1-5-32-544"], DATA_SDDL)
}

pub fn secure_folder_for(path: &Path, owners: &[&str], sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::from_sddl(sddl)?;
    // SAFETY: valid path and attributes.
    if unsafe { CreateDirectoryW(wide(path).as_ptr(), &descriptor.attributes()) } == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(e);
        }
    }
    // One handle for every check, so the folder cannot be swapped in between.
    let dir = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC | 0x80)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let attributes = dir.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(io::Error::other("the data folder is a link"));
    }
    use std::os::windows::io::AsRawHandle;
    let handle = dir.as_raw_handle() as HANDLE;
    let owner = owner_sid(handle)?;
    if !owners.contains(&owner.as_str()) {
        return Err(io::Error::other("the data folder has another owner"));
    }
    // SAFETY: the handle has WRITE_DAC and the ACL lives as long as `descriptor`.
    win32(unsafe {
        SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            descriptor.dacl()?,
            null(),
        )
    })
}

fn owner_sid(handle: HANDLE) -> io::Result<String> {
    let mut sid: PSID = null_mut();
    let mut raw = null_mut();
    // SAFETY: `sid` points into `raw`, which is freed after the text copy.
    unsafe {
        win32(GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut raw,
        ))?;
        let mut text: *mut u16 = null_mut();
        let converted = ok(ConvertSidToStringSidW(sid, &mut text));
        let result = converted.map(|()| {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        });
        LocalFree(text as *mut c_void);
        LocalFree(raw);
        result
    }
}

pub fn owner_of(path: &Path) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    let f = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    owner_sid(f.as_raw_handle() as HANDLE)
}

// ---------------------------------------------------------------- processes

/// Every process in the job ends when the last handle closes, even if the service is killed.
pub struct Job(HANDLE);

// SAFETY: job handles can be used from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: plain creation; the handle is closed in Drop.
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            ok(SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ))?;
            Ok(job)
        }
    }

    pub fn assign(&self, process: std::os::windows::io::RawHandle) -> io::Result<()> {
        // SAFETY: both handles are open.
        ok(unsafe { AssignProcessToJobObject(self.0, process as HANDLE) })
    }

    pub fn is_empty(&self) -> bool {
        // SAFETY: plain data of the size that is passed in.
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            let size = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
            let read = QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size,
                null_mut(),
            );
            read != 0 && info.ActiveProcesses == 0
        }
    }

    pub fn kill(&self) {
        // SAFETY: the handle is open.
        unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        unsafe { CloseHandle(self.0) };
    }
}

/// Asks a core to stop. It was started in its own process group with its own hidden console.
pub fn send_ctrl_break(pid: u32) -> io::Result<()> {
    // A process can be attached to only one console at a time.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: no memory is involved. The event goes only to the group led by `pid`.
    unsafe {
        FreeConsole();
        ok(AttachConsole(pid))?;
        let sent = ok(GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid));
        FreeConsole();
        sent
    }
}

pub fn process_path(pid: u32) -> io::Result<PathBuf> {
    // SAFETY: the buffer length is passed in and the handle is closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0u16; 32_768];
        let mut len = buffer.len() as u32;
        let result = ok(QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut len));
        CloseHandle(handle);
        result?;
        Ok(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    norm(a).to_string_lossy().to_lowercase() == norm(b).to_string_lossy().to_lowercase()
}

pub fn file_sha256(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hex::encode(hash.finalize()));
        }
        hash.update(&buffer[..n]);
    }
}

pub fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|_| io::Error::other("no random numbers"))?;
    Ok(hex::encode(buffer))
}

/// Opens the pipe with exactly the rights that a normal user has on it. The usual
/// GENERIC_WRITE would also ask for the right to create instances, which is refused.
pub fn open_pipe(name: &str) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    let file = std::fs::OpenOptions::new()
        .access_mode(0x0012_019B)
        .custom_flags(FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .open(name)?;
    // SAFETY: a freshly opened overlapped pipe handle whose ownership moves to tokio.
    unsafe { tokio::net::windows::named_pipe::NamedPipeClient::from_raw_handle(file.into_raw_handle()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("tunvia-win-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    // SPEC 7, rule 6.
    #[test]
    fn refuses_folder_with_another_owner() {
        let dir = temp("owner");
        std::fs::create_dir(&dir).unwrap();
        let e = secure_folder_for(&dir, &["S-1-5-18"], "D:P(A;OICI;FA;;;WD)").unwrap_err();
        assert!(e.to_string().contains("owner"), "{e}");
        let me = owner_of(&dir).unwrap();
        secure_folder_for(&dir, &[&me], "D:P(A;OICI;FA;;;WD)").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // SPEC 7, rule 6. A junction needs no special rights, so it is the realistic attack.
    #[test]
    fn refuses_link() {
        let (target, link) = (temp("target"), temp("link"));
        std::fs::create_dir(&target).unwrap();
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&target).output();
        assert!(made.unwrap().status.success());
        let me = owner_of(&target).unwrap();
        let e = secure_folder_for(&link, &[&me], "D:P(A;OICI;FA;;;WD)").unwrap_err();
        assert!(e.to_string().contains("link"), "{e}");
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir(&target).unwrap();
    }

    #[test]
    fn only_program_files_is_accepted() {
        assert!(!is_under_program_files(&std::env::temp_dir()));
        assert!(!is_under_program_files(&program_files().unwrap()));
        assert!(is_under_program_files(&program_files().unwrap().join("Common Files")));
    }
}
