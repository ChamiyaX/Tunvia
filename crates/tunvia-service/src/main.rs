// SPDX-License-Identifier: GPL-3.0-or-later
//! tunvia-service.exe install [--start] | uninstall [--wait] | stop [--wait] | run
use std::ffi::OsString;
use std::time::Duration;
use tokio::sync::mpsc;
use tunvia_core::ipc::SERVICE_NAME;
use tunvia_service::cores::Env;
use tunvia_service::{install, netwatch, pipe, supervisor, win};
use windows_service::service::{
    PowerEventParam, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

define_windows_service!(ffi_main, service_main);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().skip(1).any(|a| a == name);
    let result = match args.first().map(String::as_str) {
        Some("install") => install::install(flag("--start")),
        Some("uninstall") => install::uninstall(flag("--wait")),
        Some("stop") => install::stop(flag("--wait")),
        Some("run") => service_dispatcher::start(SERVICE_NAME, ffi_main).map_err(Into::into),
        _ => Err("usage: tunvia-service install [--start] | uninstall [--wait] | stop [--wait]".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

enum Signal {
    Stop,
    Resumed,
}

fn service_main(_: Vec<OsString>) {
    // A non-zero exit makes Windows apply the restart-on-failure settings.
    if run().is_err() {
        std::process::exit(1);
    }
}

fn status(state: ServiceState) -> ServiceStatus {
    let accepted = match state {
        ServiceState::Running => {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN | ServiceControlAccept::POWER_EVENT
        }
        _ => ServiceControlAccept::empty(),
    };
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accepted,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(10),
        process_id: None,
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (tx, mut signals) = mpsc::unbounded_channel();
    let control = service_control_handler::register(SERVICE_NAME, move |event| match event {
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = tx.send(Signal::Stop);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::PowerEvent(PowerEventParam::ResumeAutomatic | PowerEventParam::ResumeSuspend) => {
            let _ = tx.send(Signal::Resumed);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::PowerEvent(_) => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    control.set_service_status(status(ServiceState::StartPending))?;

    let env = Env::installed()?;
    win::secure_folder(&env.data_dir)?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    runtime
        .block_on(async {
            let handle = supervisor::start(env);
            let (changed_tx, mut changed) = mpsc::unbounded_channel();
            let _watch = netwatch::Watch::start(changed_tx)?;
            let serve = pipe::serve(pipe::Config::installed()?, handle.clone());
            tokio::pin!(serve);
            control.set_service_status(status(ServiceState::Running))?;
            let result = loop {
                tokio::select! {
                    r = &mut serve => break r.map_err(Into::into),
                    s = signals.recv() => match s {
                        Some(Signal::Resumed) => handle.send(supervisor::Command::NetworkChanged),
                        Some(Signal::Stop) | None => break Ok(()),
                    },
                    Some(()) = changed.recv() => {
                        // One change produces a burst of notifications.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        while changed.try_recv().is_ok() {}
                        handle.send(supervisor::Command::NetworkChanged);
                    }
                }
            };
            if result.is_ok() {
                control.set_service_status(status(ServiceState::StopPending))?;
            }
            handle.shutdown().await;
            result
        })
        .and_then(|()| Ok(control.set_service_status(status(ServiceState::Stopped))?))
}
