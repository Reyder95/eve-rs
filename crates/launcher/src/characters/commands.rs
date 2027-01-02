//! The commands the Characters tab calls. Those that ask the server run apart from the window.

use config::ExternalServer;
use tauri::async_runtime;
use tauri::{AppHandle, Manager};

use crate::characters::groups::Move;
use crate::characters::server_sets::{Member, ServerSet};
use crate::characters::view::{self, SetView};
use crate::characters::{self, Characters, EXTERNAL, InUse, Login, groups};
use crate::external;
use crate::game::{self, Clients, CodeLogin};
use crate::server::Server;

/// Every server set, with the one in use updated from its server.
#[tauri::command]
pub async fn server_sets(app: AppHandle) -> Result<Vec<SetView>, String> {
    let work = move || {
        app.state::<Characters>().with(|sets| {
            let in_use = InUse::ask()?;
            characters::refresh(sets, &in_use);

            let mut views = view::all(sets, &in_use);
            view::show_starting(&mut views, &app.state::<Clients>());
            Ok(views)
        })
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub async fn sign_in(
    app: AppHandle,
    set: String,
    account: String,
    password: String,
) -> Result<(), String> {
    let work = move || {
        let login = Login {
            account: &account,
            password: &password,
        };

        app.state::<Characters>()
            .with(|sets| characters::sign_in(sets, &InUse::ask()?, &set, &login))
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub async fn sign_out(app: AppHandle, set: String, account: String) -> Result<(), String> {
    let work = move || {
        app.state::<Characters>()
            .with(|sets| characters::sign_out(sets, &InUse::ask()?, &set, &account))
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub async fn confirm_address(app: AppHandle, set: String, address: String) -> Result<(), String> {
    let work = move || {
        app.state::<Characters>()
            .with(|sets| characters::confirm_address(sets, &InUse::ask()?, &set, &address))
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub async fn create_group(app: AppHandle, set: String, name: String) -> Result<(), String> {
    change_groups(app, set, move |set| groups::create(set, &name)).await
}

#[tauri::command]
pub async fn rename_group(
    app: AppHandle,
    set: String,
    group: u32,
    name: String,
) -> Result<(), String> {
    change_groups(app, set, move |set| groups::rename(set, group, &name)).await
}

#[tauri::command]
pub async fn delete_group(app: AppHandle, set: String, group: u32) -> Result<(), String> {
    let delete = move |set: &mut ServerSet| {
        groups::delete(set, group);
        Ok(())
    };

    change_groups(app, set, delete).await
}

#[tauri::command]
pub async fn add_to_group(
    app: AppHandle,
    set: String,
    group: u32,
    account: String,
    character: i64,
) -> Result<(), String> {
    let member = Member { account, character };
    change_groups(app, set, move |set| groups::add(set, group, member)).await
}

#[tauri::command]
pub async fn remove_from_group(
    app: AppHandle,
    set: String,
    group: u32,
    account: String,
) -> Result<(), String> {
    change_groups(app, set, move |set| groups::remove(set, group, &account)).await
}

/// Drops a dragged character, in its own group or another one.
#[tauri::command]
pub async fn move_member(app: AppHandle, set: String, change: Move) -> Result<(), String> {
    change_groups(app, set, move |set| groups::move_member(set, &change)).await
}

async fn change_groups(
    app: AppHandle,
    set_id: String,
    change: impl FnOnce(&mut ServerSet) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let work = move || {
        app.state::<Characters>()
            .with(|sets| change(characters::find_set(sets, &set_id)?))
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

/// Starts the client logged in to the account. Without a character, it opens on the account's
/// character selection, which is where one is created. The launcher isn't minimized, so another
/// character can be started.
#[tauri::command]
pub async fn play_character(
    app: AppHandle,
    set: String,
    account: String,
    character: Option<i64>,
) -> Result<(), String> {
    let work = move || {
        // The server sets are only in use while the code is made, not while the client starts
        let log_in = || {
            let code = app.state::<Characters>().with(|sets| {
                let in_use = InUse::ask()?;
                characters::login_code(sets, &in_use, &set, &account, character)
            })?;

            Ok(Some(CodeLogin {
                code,
                character,
                set: set.clone(),
                account: account.clone(),
            }))
        };

        game::launch(&app.state::<Clients>(), log_in)
    };

    match async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

/// Sets the launcher to another server. Switching to an external one stops the server if it was
/// started here.
#[tauri::command]
pub async fn switch_server(app: AppHandle, set: String) -> Result<ExternalServer, String> {
    match async_runtime::spawn_blocking(move || switch(&app, &set)).await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

fn switch(app: &AppHandle, set: &str) -> Result<ExternalServer, String> {
    if app.state::<Clients>().any_running() {
        return Err("close the game before switching servers".to_string());
    }

    let id = match set.strip_prefix(EXTERNAL) {
        Some(id) => id,
        None => return external::enable(false),
    };

    let address = app.state::<Characters>().with(|sets| {
        let found = match sets.find(id, true) {
            Some(set) => set.address,
            None => None,
        };

        match found {
            Some(address) => Ok(address),
            None => Err("couldn't find that server set".to_string()),
        }
    })?;

    app.state::<Server>().stop()?;
    external::use_address(address)
}
