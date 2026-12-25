// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod commands;
mod import;
mod ipc_client;
mod net;
mod os;
mod store;
mod sysproxy;
mod tray;

use app::App;
use std::time::Duration;
use store::{Store, Theme};
use sysproxy::SystemProxy;
use tauri::window::Color;
use tauri::{AppHandle, DragDropEvent, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_dialog::DialogExt;
use tunvia_core::ipc::State;

/// Passed by "Start with Windows": the window stays closed.
const QUIET: &str = "--quiet";

pub fn has_updater(handle: &AppHandle) -> bool {
    handle.config().plugins.0.contains_key("updater")
}

pub fn show_window(handle: &AppHandle) {
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn apply_theme(handle: &AppHandle, theme: Theme) {
    let theme = match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    };
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.set_theme(theme);
        // --bg in tokens.css, shown until the page has drawn itself.
        let dark = theme.or_else(|| w.theme().ok()) == Some(tauri::Theme::Dark);
        let _ = w.set_background_color(Some(if dark {
            Color(0x11, 0x14, 0x15, 255)
        } else {
            Color(0xf6, 0xf7, 0xf7, 255)
        }));
    }
}

/// Disconnects first (SPEC 9, Tray).
pub fn quit(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let app = handle.state::<App>();
        if !matches!(app.status(), State::Off | State::Problem { .. }) {
            app.disconnect();
            for _ in 0..60 {
                if app.status() == State::Off {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        app.restore_proxy();
        handle.exit(0);
    });
}

fn create_window(handle: &AppHandle, visible: bool) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(handle, "main", WebviewUrl::default())
        .title("Tunvia")
        .inner_size(400.0, 640.0)
        .min_inner_size(360.0, 560.0)
        .visible(visible)
        .on_navigation(|url| {
            // The window only ever shows our own page.
            matches!(url.host_str(), Some("tauri.localhost")) || url.scheme() == "tauri" || cfg!(debug_assertions)
        });
    let window = builder.build()?;
    let owned = handle.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Some(w) = owned.get_webview_window("main") {
                let _ = w.hide();
            }
            let app = owned.state::<App>();
            if app.first_close() {
                let text = tray::hint(app.data().settings.language);
                owned.dialog().message(text).title("Tunvia").show(|_| {});
            }
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            if let Some(path) = paths.first().cloned() {
                tauri::async_runtime::spawn(commands::import_dropped(owned.clone(), path));
            }
        }
        _ => {}
    });
    Ok(())
}

fn main() {
    let context = tauri::generate_context!();
    if std::env::args().any(|a| a == sysproxy::RESTORE) {
        // Started by Windows after a restart, or by the uninstaller. There is no window.
        if let Some(roaming) = std::env::var_os("APPDATA") {
            let folder = std::path::Path::new(&roaming).join(&context.config().identifier);
            sysproxy::SystemProxy::new(&folder).restore_if_dead();
        }
        return;
    }
    let updater = context.config().plugins.0.contains_key("updater");
    let mut builder = tauri::Builder::default()
        // First, so a second start only wakes up the first one.
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| show_window(handle)))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![QUIET])));
    if updater {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    let result = builder
        .setup(|tauri_app| {
            let handle = tauri_app.handle().clone();
            let folder = handle.path().app_data_dir()?;
            let (store, data) = Store::open(&folder)?;
            let proxy = SystemProxy::new(&folder);
            proxy.restore_if_dead();
            let theme = data.settings.theme;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            handle.manage(App::new(handle.clone(), store, proxy, data, tx));
            create_window(&handle, !std::env::args().any(|a| a == QUIET))?;
            apply_theme(&handle, theme);
            tray::create(&handle)?;

            let owned = handle.clone();
            tauri::async_runtime::spawn(ipc_client::run(rx, move |incoming| {
                let app = owned.state::<App>();
                match incoming {
                    ipc_client::Incoming::Connected => app.helper_connected(),
                    ipc_client::Incoming::Event(e) => app.helper_event(e),
                    ipc_client::Incoming::Missing => app.helper_missing(),
                }
            }));

            let owned = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(20)).await;
                loop {
                    owned.state::<App>().update_subscriptions(None, true).await;
                    tokio::time::sleep(Duration::from_secs(15 * 60)).await;
                }
            });

            let open = |handle: &AppHandle, urls: Vec<tauri::Url>| {
                if let Some(url) = urls.first() {
                    handle.state::<App>().deep_link(url.as_str());
                }
            };
            if let Ok(Some(urls)) = handle.deep_link().get_current() {
                open(&handle, urls);
            }
            let owned = handle.clone();
            handle.deep_link().on_open_url(move |event| open(&owned, event.urls()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::load,
            commands::connect,
            commands::disconnect,
            commands::select,
            commands::set_settings,
            commands::clipboard_has_link,
            commands::paste_link,
            commands::import_qr,
            commands::import_file,
            commands::update_subscription,
            commands::remove_group,
            commands::remove_server,
            commands::test_latency,
            commands::test_server,
            commands::pick_app,
            commands::clean_site,
            commands::server_details,
            commands::edit_view,
            commands::save_server,
            commands::undo_edit,
            commands::save_group,
            commands::group_host,
            commands::test_host,
            commands::save_host,
            commands::save_profile,
            commands::rename_profile,
            commands::profile_users,
            commands::delete_profile,
            commands::answer_link,
            commands::copy_diagnostics,
            commands::repair,
            commands::open_page,
            commands::check_updates,
        ])
        .run(context);
    if result.is_err() {
        std::process::exit(1);
    }
}
