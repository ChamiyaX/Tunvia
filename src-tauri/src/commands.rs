// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything the window may ask for. Links stay on this side: the window only says "paste".
use crate::app::{
    App, EditView, HostTarget, ImportResult, SaveGroupResult, SaveHostResult, SaveServerResult, ServerDetails,
};
use crate::import;
use crate::os;
use crate::store::Settings;
use serde::Deserialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tunvia_core::edit::Draft;
use tunvia_core::host::HostOverride;
use tunvia_core::ipc::NodeTestResult;
use tunvia_core::rules::app_ok;

type Result<T> = std::result::Result<T, ()>;

fn clipboard_text() -> Option<String> {
    let text = arboard::Clipboard::new().ok()?.get_text().ok()?;
    (text.len() as u64 <= import::MAX_FILE).then_some(text)
}

#[tauri::command]
pub fn load(app: State<App>) {
    app.load();
}

#[tauri::command]
pub fn connect(app: State<App>) {
    app.connect();
}

#[tauri::command]
pub fn disconnect(app: State<App>) {
    app.disconnect();
}

#[tauri::command]
pub fn select(app: State<App>, id: Option<String>) {
    app.select(id);
}

#[tauri::command]
pub fn set_settings(app: State<App>, settings: Settings) {
    app.set_settings(settings);
}

#[tauri::command]
pub fn test_server(app: State<App>, id: String) {
    app.test_server(&id);
}

/// The window gets the name of the program, not the folder it is in.
#[tauri::command]
pub async fn pick_app(handle: AppHandle) -> Option<String> {
    let path = pick(&handle, "Apps", &["exe"]).await?;
    path.file_name()?.to_str().filter(|n| app_ok(n)).map(str::to_owned)
}

#[tauri::command]
pub fn clean_site(text: String) -> Option<String> {
    tunvia_core::rules::clean_site(&text)
}

#[tauri::command]
pub fn clipboard_has_link() -> bool {
    clipboard_text().is_some_and(|t| match import::read_text(&t) {
        import::Source::Url { .. } => true,
        import::Source::Servers(p) => !p.nodes.is_empty(),
    })
}

#[tauri::command]
pub async fn paste_link(app: State<'_, App>, allow_http: bool) -> Result<ImportResult> {
    let Some(text) = clipboard_text() else { return Ok(ImportResult::default()) };
    Ok(app.import(&text, allow_http).await)
}

async fn pick(handle: &AppHandle, name: &str, extensions: &[&str]) -> Option<std::path::PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = handle.dialog().file().add_filter(name, extensions);
    if let Some(window) = handle.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    dialog.pick_file(move |f| {
        let _ = tx.send(f);
    });
    rx.await.ok()??.into_path().ok()
}

async fn import_path(app: &App, path: std::path::PathBuf) -> ImportResult {
    let text = tauri::async_runtime::spawn_blocking(move || import::read_file(&path)).await.ok().flatten();
    match text {
        Some(text) => app.import(&text, false).await,
        None => ImportResult::default(),
    }
}

/// Uses a picture on the clipboard when it holds a QR code; otherwise asks for a file.
#[tauri::command]
pub async fn import_qr(handle: AppHandle, app: State<'_, App>) -> Result<Option<ImportResult>> {
    let from_clipboard = tauri::async_runtime::spawn_blocking(|| {
        let picture = arboard::Clipboard::new().ok()?.get_image().ok()?;
        let (w, h) = (u32::try_from(picture.width).ok()?, u32::try_from(picture.height).ok()?);
        import::read_qr(image::RgbaImage::from_raw(w, h, picture.bytes.into_owned())?.into())
    });
    if let Some(text) = from_clipboard.await.ok().flatten() {
        return Ok(Some(app.import(&text, false).await));
    }
    let Some(path) = pick(&handle, "QR", &["png", "jpg", "jpeg", "bmp", "gif", "webp"]).await else { return Ok(None) };
    Ok(Some(import_path(&app, path).await))
}

#[tauri::command]
pub async fn import_file(handle: AppHandle, app: State<'_, App>) -> Result<Option<ImportResult>> {
    let Some(path) = pick(&handle, "Text", &["txt", "json", "conf", "*"]).await else { return Ok(None) };
    Ok(Some(import_path(&app, path).await))
}

/// A file dropped on the window.
pub async fn import_dropped(handle: AppHandle, path: std::path::PathBuf) {
    let app = handle.state::<App>();
    let result = import_path(&app, path).await;
    app.report(&result);
}

#[tauri::command]
pub async fn update_subscription(app: State<'_, App>, id: Option<String>) -> Result<()> {
    app.update_subscriptions(id.as_deref(), false).await;
    Ok(())
}

#[tauri::command]
pub fn remove_group(app: State<App>, id: String) {
    app.remove_group(&id);
}

#[tauri::command]
pub fn remove_server(app: State<App>, id: String) {
    app.remove_server(&id);
}

#[tauri::command]
pub fn test_latency(app: State<App>) {
    app.test_latency();
}

#[tauri::command]
pub fn server_details(app: State<App>, id: String) -> Result<ServerDetails> {
    app.server_details(&id).ok_or(())
}

#[tauri::command]
pub fn edit_view(app: State<App>, id: String) -> Result<EditView> {
    app.edit_view(&id).ok_or(())
}

#[tauri::command]
pub async fn save_server(app: State<'_, App>, id: String, draft: Draft) -> Result<SaveServerResult> {
    Ok(app.save_server(&id, draft).await)
}

#[tauri::command]
pub async fn undo_edit(app: State<'_, App>, id: String) -> Result<()> {
    app.undo_edit(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn save_group(
    app: State<'_, App>,
    id: String,
    name: String,
    link: String,
    allow_http: bool,
) -> Result<SaveGroupResult> {
    Ok(app.save_group(&id, &name, &link, allow_http).await)
}

#[tauri::command]
pub fn group_host(app: State<App>, id: String) -> Option<HostOverride> {
    app.group_host(&id)
}

#[tauri::command]
pub async fn test_host(app: State<'_, App>, id: String, value: HostOverride) -> Result<NodeTestResult> {
    Ok(app.test_host(&id, value).await)
}

#[tauri::command]
pub async fn save_host(app: State<'_, App>, target: HostTarget, value: HostOverride) -> Result<SaveHostResult> {
    Ok(app.save_host(target, value).await)
}

#[tauri::command]
pub fn save_profile(app: State<App>, name: String, value: HostOverride) -> SaveHostResult {
    app.save_profile(&name, value)
}

#[tauri::command]
pub fn rename_profile(app: State<App>, id: String, name: String) {
    app.rename_profile(&id, &name);
}

#[tauri::command]
pub fn profile_users(app: State<App>, id: String) -> Vec<String> {
    app.profile_users(&id)
}

#[tauri::command]
pub fn delete_profile(app: State<App>, id: String) {
    app.delete_profile(&id);
}

#[tauri::command]
pub async fn answer_link(app: State<'_, App>, accept: bool) -> Result<()> {
    app.answer_link(accept).await;
    Ok(())
}

#[tauri::command]
pub async fn copy_diagnostics(app: State<'_, App>) -> Result<()> {
    let text = app.diagnostics().await;
    let copied = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok();
    app.notice(if copied { "copied" } else { "failed" });
    Ok(())
}

fn beside_app(name: &str) -> Result<String> {
    let exe = std::env::current_exe().map_err(|_| ())?;
    let path = exe.parent().ok_or(())?.join(name);
    if path.exists() {
        Ok(path.to_string_lossy().into_owned())
    } else {
        Err(())
    }
}

/// Registers and starts the service again. This is the only permission prompt after installing.
#[tauri::command(async)]
pub fn repair() -> Result<()> {
    os::open(&beside_app("tunvia-service.exe")?, Some("install --start"), true).map_err(|_| ())
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Time,
    Hotspot,
    Source,
    Licences,
    Developer,
    Support,
}

/// Set by the release workflow. Until there is a public repository, the notices are shown.
const SOURCE: Option<&str> = option_env!("TUNVIA_SOURCE_URL");

#[tauri::command(async)]
pub fn open_page(page: Page) -> Result<()> {
    let notices = || beside_app("licenses\\THIRD_PARTY_NOTICES.txt");
    let target = match page {
        Page::Time => "ms-settings:dateandtime".to_owned(),
        Page::Hotspot => "ms-settings:network-mobilehotspot".to_owned(),
        Page::Source => match SOURCE.filter(|s| s.starts_with("https://")) {
            Some(url) => url.to_owned(),
            None => notices()?,
        },
        Page::Licences => notices()?,
        Page::Developer => "https://helacode.lk".to_owned(),
        Page::Support => "mailto:support@helacode.lk".to_owned(),
    };
    os::open(&target, None, false).map_err(|_| ())
}

#[tauri::command]
pub async fn check_updates(handle: AppHandle, app: State<'_, App>) -> Result<()> {
    use tauri_plugin_updater::UpdaterExt;
    if !crate::has_updater(&handle) {
        app.notice("noUpdates");
        return Ok(());
    }
    let found = handle.updater().map_err(|_| ())?.check().await.map_err(|_| ())?;
    match found {
        None => app.notice("upToDate"),
        // The signature is checked before the installer runs.
        Some(update) => update.download_and_install(|_, _| {}, || {}).await.map_err(|_| ())?,
    }
    Ok(())
}
