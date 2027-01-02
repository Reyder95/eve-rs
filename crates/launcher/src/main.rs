//! The launcher. The page in `ui` is what's shown, and calls the commands here.

// No console window behind the launcher in a release build
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod characters;
mod client;
mod external;
mod force_stop;
mod game;
#[cfg(windows)]
mod job;
mod server;
mod tray;
mod usage;

use config::ExternalServer;
use serde::Serialize;
use tauri::async_runtime;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindow};

use crate::characters::{Characters, commands};
use crate::client::ClientStatus;
use crate::game::Clients;
use crate::server::{Server, ServerState, ServerStatus};

/// Sent to the page with each line the server prints.
const SERVER_LOG_EVENT: &str = "server-log";

/// Sent to the page with each step of patching or restoring the client.
const CLIENT_STEP_EVENT: &str = "client-step";

#[derive(Clone, Serialize)]
struct ClientStep<'a> {
    percent: u8,
    text: &'a str,
}

fn main() {
    // Opening the launcher again shows this one, and the second one closes. It has to be the first
    // plugin, so the second one closes before it does anything else
    let one_launcher = tauri_plugin_single_instance::init(|app, _args, _folder| {
        tray::show_window(app);
    });

    let result = tauri::Builder::default()
        .plugin(one_launcher)
        .manage(Server::default())
        .manage(Clients::default())
        .manage(Characters::default())
        .invoke_handler(tauri::generate_handler![
            client_status,
            choose_client,
            patch_client,
            restore_client,
            server_status,
            start_server,
            stop_server,
            force_stop_server,
            external_server,
            enable_external_server,
            set_external_server,
            start_game,
            hide_to_tray,
            commands::server_sets,
            commands::sign_in,
            commands::sign_out,
            commands::confirm_address,
            commands::create_group,
            commands::rename_group,
            commands::delete_group,
            commands::add_to_group,
            commands::remove_from_group,
            commands::move_member,
            commands::play_character,
            commands::switch_server
        ])
        .build(tauri::generate_context!());

    let app = match result {
        Ok(app) => app,
        Err(error) => {
            println!("Couldn't start the launcher: {error}");
            return;
        }
    };

    app.run(|app, event| {
        // The server's output goes to the launcher, so it can't run without it
        if let RunEvent::Exit = event {
            let _ = app.state::<Server>().stop();
        }
    });
}

#[tauri::command]
async fn client_status() -> Result<ClientStatus, String> {
    // Checking the firewall takes a second or two, so it runs apart from the window
    match async_runtime::spawn_blocking(client::status).await {
        Ok(status) => status,
        Err(error) => Err(error.to_string()),
    }
}

/// Opens Windows' folder picker. Returns None if it was cancelled.
#[tauri::command]
async fn choose_client(window: WebviewWindow) -> Result<Option<ClientStatus>, String> {
    let picker = rfd::AsyncFileDialog::new()
        .set_title("Select the EVE client folder")
        .set_parent(&window);

    let folder = match picker.pick_folder().await {
        Some(folder) => folder.path().to_path_buf(),
        None => return Ok(None),
    };

    match async_runtime::spawn_blocking(move || client::choose(&folder)).await {
        Ok(Ok(status)) => Ok(Some(status)),
        Ok(Err(reason)) => Err(reason),
        Err(error) => Err(error.to_string()),
    }
}

/// Gives notes to show once the client is patched.
#[tauri::command]
async fn patch_client(app: AppHandle) -> Result<Vec<String>, String> {
    match async_runtime::spawn_blocking(move || patch(&app)).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

fn patch(app: &AppHandle) -> Result<Vec<String>, String> {
    let patched = client::patch(&|percent, text| show_step(app, percent, text))?;
    let mut notes = Vec::new();

    if let Some(folder) = patched.previous_certificates {
        notes.push(format!(
            "The server is set to the new certificates. The previous certificates folder was {}. \
             Clients patched with the previous certificates need certificatesFolder set to it",
            folder.display()
        ));
    }

    if !patched.certificates_changed {
        return Ok(notes);
    }

    // The client is patched either way, so a server that can't restart is only a note
    match restart_server(app) {
        Ok(Some(note)) => notes.push(note),
        Ok(None) => {}
        Err(reason) => notes.push(format!("The server didn't restart: {reason}")),
    }

    Ok(notes)
}

/// Restarts the server if it was started here. Gives a note if it's running but wasn't.
fn restart_server(app: &AppHandle) -> Result<Option<String>, String> {
    let server = app.state::<Server>();
    let status = server.status()?;

    if status.started_here {
        show_step(app, 90, "Restarting the server");
        server.stop()?;
        start(app)?;
        return Ok(None);
    }

    match status.state {
        ServerState::Running | ServerState::Starting => {
            let note = "Restart the server to use the new certificates".to_string();
            Ok(Some(note))
        }
        ServerState::Off | ServerState::Failed => Ok(None),
    }
}

/// Gives notes to show once the client is restored.
#[tauri::command]
async fn restore_client(app: AppHandle) -> Result<Vec<String>, String> {
    let restore = move || client::restore(&|percent, text| show_step(&app, percent, text));

    match async_runtime::spawn_blocking(restore).await {
        Ok(Ok(true)) => Ok(Vec::new()),
        Ok(Ok(false)) => Ok(vec!["No firewall rules to remove".to_string()]),
        Ok(Err(reason)) => Err(reason),
        Err(error) => Err(error.to_string()),
    }
}

fn show_step(app: &AppHandle, percent: u8, text: &str) {
    let _ = app.emit(CLIENT_STEP_EVENT, ClientStep { percent, text });
}

/// The external server's status if it's enabled, otherwise the status of the one here.
#[tauri::command]
async fn server_status(app: AppHandle) -> Result<ServerStatus, String> {
    match async_runtime::spawn_blocking(move || status(&app)).await {
        Ok(status) => status,
        Err(error) => Err(error.to_string()),
    }
}

fn status(app: &AppHandle) -> Result<ServerStatus, String> {
    let external = external::settings()?;

    if external.enabled {
        return Ok(external::status(&external));
    }

    app.state::<Server>().status()
}

#[tauri::command]
async fn start_server(app: AppHandle) -> Result<(), String> {
    match async_runtime::spawn_blocking(move || start(&app)).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

fn start(app: &AppHandle) -> Result<(), String> {
    if external::settings()?.enabled {
        return Err("an external server is enabled in Settings".to_string());
    }

    let server = app.state::<Server>();

    match server.status()?.state {
        ServerState::Running | ServerState::Starting => {
            return Err("the server is already running".to_string());
        }
        ServerState::Off | ServerState::Failed => {}
    }

    let page = app.clone();

    server.start(server::command()?, move |line| {
        let _ = page.emit(SERVER_LOG_EVENT, line);
    })
}

#[tauri::command]
async fn stop_server(app: AppHandle) -> Result<(), String> {
    match async_runtime::spawn_blocking(move || app.state::<Server>().stop()).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

/// Stops a server on this computer that wasn't started here.
#[tauri::command]
async fn force_stop_server() -> Result<(), String> {
    match async_runtime::spawn_blocking(force_stop).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

fn force_stop() -> Result<(), String> {
    if external::settings()?.enabled {
        return Err("an external server can't be stopped from here".to_string());
    }

    force_stop::stop(server::proxy_address()?)
}

#[tauri::command]
async fn external_server() -> Result<ExternalServer, String> {
    match async_runtime::spawn_blocking(external::settings).await {
        Ok(settings) => settings,
        Err(error) => Err(error.to_string()),
    }
}

/// Enabling it stops the server if it was started here.
#[tauri::command]
async fn enable_external_server(app: AppHandle, enabled: bool) -> Result<ExternalServer, String> {
    let enable = move || {
        if enabled {
            app.state::<Server>().stop()?;
        }

        external::enable(enabled)
    };

    match async_runtime::spawn_blocking(enable).await {
        Ok(settings) => settings,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
async fn set_external_server(address: String, port: String) -> Result<ExternalServer, String> {
    match async_runtime::spawn_blocking(move || external::set(&address, &port)).await {
        Ok(settings) => settings,
        Err(error) => Err(error.to_string()),
    }
}

/// Starts the game, then minimizes the launcher once the game's window opens.
#[tauri::command]
async fn start_game(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    let launch = move || game::launch(&app.state::<Clients>(), || Ok(None));

    match async_runtime::spawn_blocking(launch).await {
        Ok(result) => result?,
        Err(error) => return Err(error.to_string()),
    }

    game::minimize_launcher(&window);
    Ok(())
}

#[tauri::command]
fn hide_to_tray(app: AppHandle) -> Result<(), String> {
    match tray::hide_window(&app) {
        Ok(()) => Ok(()),
        Err(error) => Err(format!("couldn't minimize to the system tray: {error}")),
    }
}
