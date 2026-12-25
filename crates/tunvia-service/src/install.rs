// SPDX-License-Identifier: GPL-3.0-or-later
//! Registering and removing the service. `install` is safe to run twice, because Repair uses it.
use crate::win;
use std::ffi::{OsStr, OsString};
use std::io;
use std::time::{Duration, Instant};
use tunvia_core::ipc::SERVICE_NAME;
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn manager(access: ServiceManagerAccess) -> Result<ServiceManager> {
    Ok(ServiceManager::local_computer(None::<&str>, access)?)
}

fn code(e: &windows_service::Error) -> Option<u32> {
    match e {
        windows_service::Error::Winapi(e) => e.raw_os_error().map(|c| c as u32),
        _ => None,
    }
}

fn open(access: ServiceAccess) -> Result<Option<Service>> {
    match manager(ServiceManagerAccess::CONNECT)?.open_service(SERVICE_NAME, access) {
        Ok(s) => Ok(Some(s)),
        Err(e) if code(&e) == Some(ERROR_SERVICE_DOES_NOT_EXIST) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn install(start: bool) -> Result<()> {
    let dir = win::install_dir()?;
    if !win::is_under_program_files(&dir) {
        // Anywhere else, a normal user could replace a program that runs as SYSTEM.
        return Err("Tunvia must be installed inside Program Files".into());
    }
    if start {
        // Repair and half-finished updates: never leave an old copy running.
        stop(true)?;
    }
    win::secure_folder(&win::data_dir()?)?;
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from("Tunvia helper"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: dir.join("tunvia-service.exe"),
        launch_arguments: vec![OsString::from("run")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS;
    let service = match open(access)? {
        Some(s) => {
            s.change_config(&info)?;
            s
        }
        None => manager(ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)?
            .create_service(&info, access)?,
    };
    service.set_description("Creates the Tunvia network adapter and runs the connection.")?;
    let restart = |secs| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(secs) };
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart(1), restart(5), restart(30)]),
    })?;
    if start {
        match service.start(&[] as &[&OsStr]) {
            Ok(()) => {}
            Err(e) if code(&e) == Some(ERROR_SERVICE_ALREADY_RUNNING) => {}
            Err(e) => return Err(e.into()),
        }
        wait_for(&service, ServiceState::Running)?;
    }
    Ok(())
}

fn wait_for(service: &Service, wanted: ServiceState) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(20);
    while service.query_status()?.current_state != wanted {
        if Instant::now() > end {
            return Err("the service did not respond in time".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Does nothing when the service is missing or already stopped.
pub fn stop(wait: bool) -> Result<()> {
    let Some(service) = open(ServiceAccess::STOP | ServiceAccess::QUERY_STATUS)? else { return Ok(()) };
    // While it is starting or already stopping, Windows refuses the request: wait for that to end.
    if service.query_status()?.current_state == ServiceState::StartPending {
        wait_for(&service, ServiceState::Running)?;
    }
    if !matches!(service.query_status()?.current_state, ServiceState::Stopped | ServiceState::StopPending) {
        service.stop()?;
    }
    if wait {
        wait_for(&service, ServiceState::Stopped)?;
        // The process ends slightly later, and the installer replaces its file next.
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

pub fn uninstall(wait: bool) -> Result<()> {
    stop(wait)?;
    if let Some(service) = open(ServiceAccess::DELETE)? {
        service.delete()?;
    }
    let data = win::data_dir()?;
    // remove_dir_all does not follow links.
    match std::fs::remove_dir_all(&data) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// The real version, which GetVersionEx hides from programs without a manifest.
pub fn windows_version() -> String {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    // SAFETY: plain data with its size filled in.
    unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut v);
        format!("{}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
    }
}
