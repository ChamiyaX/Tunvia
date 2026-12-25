// SPDX-License-Identifier: GPL-3.0-or-later
//! The tray icon and its menu. Each state has its own shape, not only its own colour.
use crate::app::{App, Status};
use crate::store::Language;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use tunvia_core::ipc::{ConnectionMode, RouteMode};

const SIZE: u32 = 32;
const TRAY: &str = "main";
const SHOWN: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Off,
    Busy,
    On,
    Problem,
}

/// Draws the icon with smooth edges. Light grey and teal are visible on both taskbar themes.
pub fn draw(shape: Shape) -> Vec<u8> {
    let grey = [150, 160, 164];
    let teal = [32, 160, 138];
    let red = [220, 70, 60];
    let mut out = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let edge = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let r = (px * px + py * py).sqrt();
            let ring = (r - 11.5).abs() - 2.0;
            let (colour, alpha) = match shape {
                Shape::Off => (grey, edge(ring)),
                // An open ring: the right half is missing.
                Shape::Busy => (teal, edge(ring.max(px - 1.0))),
                Shape::On => {
                    // A filled circle with a tick cut out.
                    let line = |ax: f32, ay: f32, bx: f32, by: f32| {
                        let (dx, dy) = (bx - ax, by - ay);
                        let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                        ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt() - 1.8
                    };
                    let tick = line(-6.0, 0.5, -1.5, 5.0).min(line(-1.5, 5.0, 6.5, -4.5));
                    (teal, edge((r - 14.0).max(-tick)))
                }
                Shape::Problem => {
                    // A triangle with an exclamation mark cut out.
                    let side = (px.abs() * 0.88 + (py - 12.0) * 0.475).max(py - 12.0);
                    let mark =
                        (px.abs() - 1.6).max((py - 1.0).abs() - 5.5).min((px * px + (py - 9.0).powi(2)).sqrt() - 1.7);
                    (red, edge(side.max(-mark)))
                }
            };
            out.extend_from_slice(&[colour[0], colour[1], colour[2], (alpha * 255.0) as u8]);
        }
    }
    out
}

fn shape(status: &Status) -> Shape {
    match status {
        Status::Off => Shape::Off,
        Status::Starting | Status::Checking | Status::Stopping => Shape::Busy,
        Status::On { .. } => Shape::On,
        Status::Problem { .. } => Shape::Problem,
    }
}

struct Words {
    connect: &'static str,
    disconnect: &'static str,
    auto: &'static str,
    modes: [(ConnectionMode, &'static str, &'static str); 3],
    everything: &'static str,
    smart: &'static str,
    quit: &'static str,
}

/// Read from the same files as the window, so there is one source for all text.
fn words(language: Language) -> Words {
    use std::sync::OnceLock;
    static ALL: OnceLock<[serde_json::Value; 2]> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let read = |t: &str| serde_json::from_str(t).unwrap_or_default();
        [read(include_str!("../../src/locales/en.json")), read(include_str!("../../src/locales/si.json"))]
    });
    let v = &all[usize::from(language == Language::Si)];
    let get = |p: &str| v.pointer(p).and_then(serde_json::Value::as_str).unwrap_or_default();
    Words {
        connect: get("/home/connect"),
        disconnect: get("/home/disconnect"),
        auto: get("/home/auto"),
        modes: [
            (ConnectionMode::Proxy, "mode:proxy", get("/mode/proxy")),
            (ConnectionMode::SystemProxy, "mode:system", get("/mode/system_proxy")),
            (ConnectionMode::Vpn, "mode:vpn", get("/mode/vpn")),
        ],
        everything: get("/route/everything"),
        smart: get("/route/smart"),
        quit: get("/tray/quit"),
    }
}

pub fn hint(language: Language) -> &'static str {
    let _ = language;
    match language {
        Language::En => {
            "Tunvia keeps running next to the clock. To close it completely, right-click its icon and choose Quit."
        }
        Language::Si => "Tunvia ඔරලෝසුව ළඟ දිගටම ක්‍රියා කරයි. සම්පූර්ණයෙන් වැසීමට එහි අයිකනය right-click කර \"ඉවත් වන්න\" තෝරන්න.",
    }
}

fn menu(handle: &AppHandle, app: &App) -> tauri::Result<Menu<Wry>> {
    let data = app.data();
    let w = words(data.settings.language);
    let running = !matches!(app.status(), Status::Off | Status::Problem { .. });
    let has_servers = data.nodes().next().is_some();
    let mut items: Vec<Box<dyn IsMenuItem<Wry>>> = Vec::new();
    let line = || PredefinedMenuItem::separator(handle);
    let check = |id: String, text: &str, on: bool| CheckMenuItem::with_id(handle, id, text, true, on, None::<&str>);
    let toggle = if running { w.disconnect } else { w.connect };
    items.push(Box::new(MenuItem::with_id(handle, "toggle", toggle, running || has_servers, None::<&str>)?));
    if has_servers {
        items.push(Box::new(line()?));
        items.push(Box::new(check("server:".into(), w.auto, data.selected.is_none())?));
        for (_, n) in data.nodes().take(SHOWN) {
            // "&" marks a shortcut key in Windows menus.
            let on = data.selected.as_deref() == Some(&n.id);
            items.push(Box::new(check(format!("server:{}", n.id), &n.name.replace('&', "&&"), on)?));
        }
    }
    items.push(Box::new(line()?));
    for (mode, id, text) in w.modes {
        items.push(Box::new(check(id.into(), text, data.settings.mode == mode)?));
    }
    items.push(Box::new(line()?));
    let smart = data.settings.route == RouteMode::Smart;
    items.push(Box::new(check("route:everything".into(), w.everything, !smart)?));
    items.push(Box::new(check("route:smart".into(), w.smart, smart)?));
    items.push(Box::new(line()?));
    items.push(Box::new(MenuItem::with_id(handle, "quit", w.quit, true, None::<&str>)?));
    let items: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(AsRef::as_ref).collect();
    Menu::with_items(handle, &items)
}

pub fn create(handle: &AppHandle) -> tauri::Result<()> {
    let app = handle.state::<App>();
    TrayIconBuilder::with_id(TRAY)
        .icon(Image::new_owned(draw(Shape::Off), SIZE, SIZE))
        .tooltip("Tunvia")
        .menu(&menu(handle, &app)?)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                crate::show_window(tray.app_handle());
            }
        })
        .on_menu_event(|handle, event| {
            let app = handle.state::<App>();
            let id = event.id().as_ref();
            if let Some(server) = id.strip_prefix("server:") {
                app.select(Some(server.to_owned()).filter(|s| !s.is_empty()));
            } else if let Some(route) = id.strip_prefix("route:") {
                let mut settings = app.data().settings.clone();
                settings.route = if route == "smart" { RouteMode::Smart } else { RouteMode::Everything };
                app.set_settings(settings);
            } else if let Some((mode, ..)) = words(Language::En).modes.into_iter().find(|m| m.1 == id) {
                let mut settings = app.data().settings.clone();
                settings.mode = mode;
                app.set_settings(settings);
            } else if id == "toggle" {
                app.toggle();
            } else if id == "quit" {
                crate::quit(handle);
            }
        })
        .build(handle)?;
    Ok(())
}

/// Called on every change of state, servers, settings or language.
pub fn refresh(handle: &AppHandle) {
    let owned = handle.clone();
    let _ = handle.run_on_main_thread(move || {
        let app = owned.state::<App>();
        let Some(tray) = owned.tray_by_id(TRAY) else { return };
        let _ = tray.set_icon(Some(Image::new_owned(draw(shape(&app.status())), SIZE, SIZE)));
        if let Ok(menu) = menu(&owned, &app) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_differ_without_colour() {
        let alpha = |s: Shape| draw(s).chunks(4).map(|p| p[3]).collect::<Vec<_>>();
        let all = [Shape::Off, Shape::Busy, Shape::On, Shape::Problem].map(alpha);
        for i in 0..all.len() {
            assert_eq!(all[i].len(), (SIZE * SIZE) as usize);
            for j in 0..i {
                let changed = all[i].iter().zip(&all[j]).filter(|(a, b)| a.abs_diff(**b) > 100).count();
                assert!(changed > 100, "{i} and {j} look alike");
            }
        }
    }

    #[test]
    fn menu_words_exist() {
        for l in [Language::En, Language::Si] {
            let w = words(l);
            assert!(w.modes.iter().all(|m| !m.2.is_empty()));
            assert!([w.connect, w.disconnect, w.auto, w.everything, w.smart, w.quit].iter().all(|t| !t.is_empty()));
        }
    }
}
