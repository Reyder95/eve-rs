//! The launcher. The page in `ui` is what's shown, and calls the commands here.

// No console window behind the launcher in a release build
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod client;

use tauri::WebviewWindow;
use tauri::async_runtime;

use crate::client::ClientStatus;

fn main() {
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![client_status, choose_client])
        .run(tauri::generate_context!());

    if let Err(error) = result {
        println!("Couldn't start the launcher: {error}");
    }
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
