//! The icon in the system tray, shown while the launcher's window is hidden.

use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::server::Server;

const TRAY: &str = "launcher";
const WINDOW: &str = "main";

const OPEN: &str = "open";
const QUIT: &str = "quit";

/// Hides the window and shows the icon.
pub fn hide_window(app: &AppHandle) -> tauri::Result<()> {
    // The icon comes first, so there's always a way back to the window
    match app.tray_by_id(TRAY) {
        Some(tray) => tray.set_visible(true)?,
        None => create(app)?,
    }

    match app.get_webview_window(WINDOW) {
        Some(window) => window.hide(),
        None => Ok(()),
    }
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, OPEN, "Open Launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;

    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("eve-rs")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(pressed)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }

    tray.build(app)?;
    Ok(())
}

fn pressed(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        OPEN => show_window(app),
        QUIT => quit(app),
        _ => {}
    }
}

/// Shows the window, wherever it is, and hides the icon.
pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }

    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_visible(false);
    }
}

fn quit(app: &AppHandle) {
    if !app.state::<Server>().started_here() {
        app.exit(0);
        return;
    }

    // Quitting stops the server, so the page asks first
    show_window(app);

    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.close();
    }
}
