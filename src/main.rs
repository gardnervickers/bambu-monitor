mod config;
mod hub;
mod status;
mod tls;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_positioner::{Position, WindowExt};

use crate::hub::{Hub, Snapshot};

/// When the popover last hid itself on losing focus. Clicking the tray icon
/// while it is open blurs it first, so the click must not reopen it.
struct LastHidden(Mutex<Option<Instant>>);

#[tauri::command]
fn get_state(hub: State<'_, Arc<Hub>>, window: tauri::WebviewWindow) -> Snapshot {
    Snapshot { visible: window.is_visible().unwrap_or(false), ..hub.snapshot() }
}

#[tauri::command]
fn set_streaming(hub: State<'_, Arc<Hub>>, on: bool) {
    hub.set_streaming(on);
}

#[tauri::command]
async fn printer_command(hub: State<'_, Arc<Hub>>, id: usize, action: String) -> Result<(), String> {
    hub.command(id, &action).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn open_config(hub: State<'_, Arc<Hub>>) -> Result<(), String> {
    std::process::Command::new("open")
        .arg("-t")
        .arg(hub.config_path())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Sizes the popover to its content so it never shows dead space.
#[tauri::command]
fn fit_height(window: tauri::WebviewWindow, height: f64) {
    let width = window
        .inner_size()
        .ok()
        .zip(window.scale_factor().ok())
        .map_or(420.0, |(size, scale)| f64::from(size.width) / scale);
    let _ = window.set_size(tauri::LogicalSize::new(width, height.clamp(200.0, 900.0)));
}

/// Switches between the compact popover and a larger camera view.
#[tauri::command]
fn set_expanded(window: tauri::WebviewWindow, expanded: bool) {
    let width = if expanded { 760.0 } else { 420.0 };
    let height = window
        .inner_size()
        .ok()
        .zip(window.scale_factor().ok())
        .map_or(640.0, |(size, scale)| f64::from(size.height) / scale);
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.move_window(Position::TrayBottomCenter);
}

#[tauri::command]
fn reload(app: AppHandle) {
    app.restart();
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    app.state::<Arc<Hub>>().set_streaming(false);
    let _ = app.emit("visibility", false);
}

fn toggle(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    if window.is_visible().unwrap_or(false) {
        hide(app);
        return;
    }
    let recently_hidden = app
        .state::<LastHidden>()
        .0
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < Duration::from_millis(250));
    if recently_hidden {
        return;
    }
    let _ = window.move_window(Position::TrayBottomCenter);
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit("visibility", true);
}

fn main() {
    let _ = rustls::crypto::ring::default_provider().install_default();

    tauri::Builder::default()
        .plugin(tauri_plugin_positioner::init())
        .manage(LastHidden(Mutex::new(None)))
        .invoke_handler(tauri::generate_handler![get_state, set_streaming, printer_command, open_config, fit_height, set_expanded, reload, quit])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let config_path = config::default_path(app.path().app_config_dir()?);
            let (config, error) = match config::load(&config_path) {
                Ok(c) => (c, None),
                Err(e) => (config::Config::default(), Some(format!("{e:#}"))),
            };
            let hub = Hub::new(app.handle().clone(), config, config_path, error);
            app.manage(hub.clone());

            let quit = MenuItem::with_id(app, "quit", "Quit Bambu Monitor", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;
            TrayIconBuilder::with_id("main")
                .icon(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .icon_as_template(true)
                .tooltip("Bambu Monitor")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if event.id == "quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle(tray.app_handle());
                    }
                })
                .build(app)?;

            hub.start();

            let window = app.get_webview_window("main").expect("main window is configured");
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let WindowEvent::Focused(false) = event {
                    *handle.state::<LastHidden>().0.lock().unwrap() = Some(Instant::now());
                    hide(&handle);
                }
            });

            // For development: open the popover at launch, without a tray click.
            if std::env::var_os("BAMBU_MONITOR_SHOW").is_some() {
                let _ = window.move_window(Position::TopRight);
                let _ = window.show();
                let _ = app.emit("visibility", true);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Bambu Monitor");
}
