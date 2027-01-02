//! The Characters tab: signing in to accounts, and the characters on each server.
//!
//! Signing in gives a key, which only goes to the server it came from. A server is recognised by
//! its ID, but anything can claim to have an ID, so a known one at a new address gets no keys
//! until the player agrees to it.

pub mod commands;
mod groups;
mod requests;
mod server_sets;
mod view;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::characters::requests::{Description, Failed};
use crate::characters::server_sets::{Account, ServerSet, ServerSets};
use crate::{client, external, server};

/// What the page calls the set of the server beside the launcher.
const LOCAL: &str = "local";

/// What the page's name for an external server's set starts with. Its ID comes after.
const EXTERNAL: &str = "external:";

fn external_id(id: &str) -> String {
    format!("{EXTERNAL}{id}")
}

/// The server sets, read from the file the first time they're needed. Accounts without a
/// character are only kept here, so closing the launcher signs them out.
#[derive(Default)]
pub struct Characters(Mutex<Option<Loaded>>);

struct Loaded {
    sets: ServerSets,
    /// What's in the file, so it's only written when something changes.
    saved: ServerSets,
    path: PathBuf,
}

impl Characters {
    /// Does `work` with the server sets, then saves them if they changed.
    fn with<T>(
        &self,
        work: impl FnOnce(&mut ServerSets) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut guard = match self.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        let mut loaded = match guard.take() {
            Some(loaded) => loaded,
            None => load()?,
        };

        // Saved even if it failed, since it may have found that a key stopped working
        let result = work(&mut loaded.sets);
        let to_save = loaded.sets.to_save();
        let mut saving = Ok(());

        if to_save != loaded.saved {
            saving = server_sets::store(&loaded.path, &to_save);

            if saving.is_ok() {
                loaded.saved = to_save;
            }
        }

        *guard = Some(loaded);
        saving?;
        result
    }
}

fn load() -> Result<Loaded, String> {
    let path = server_sets::file(&client::config_folder()?);
    let sets = server_sets::load(&path)?;

    Ok(Loaded {
        saved: sets.clone(),
        sets,
        path,
    })
}

/// The server the launcher is set to, asked just now.
struct InUse {
    external: bool,
    /// None if an external server is enabled without an address.
    address: Option<SocketAddr>,
    /// None if it didn't answer.
    server: Option<Description>,
    /// Why it can't be used, if something else answered.
    problem: Option<String>,
}

impl InUse {
    fn ask() -> Result<InUse, String> {
        let settings = external::settings()?;

        let address = if settings.enabled {
            settings
                .address
                .map(|address| SocketAddr::new(address, settings.port))
        } else {
            Some(server::proxy_address()?)
        };

        let mut in_use = InUse {
            external: settings.enabled,
            address,
            server: None,
            problem: None,
        };

        if let Some(address) = address {
            match requests::describe(address) {
                Ok(server) => in_use.server = Some(server),
                Err(Failed::NoAnswer) => {}
                Err(failed) => in_use.problem = Some(failed.to_string()),
            }
        }

        Ok(in_use)
    }
}

/// A server that answered, and that its set's keys can be sent to.
struct Ready {
    address: SocketAddr,
    id: String,
    external: bool,
}

/// Checks the server in use is the one the page means. It may have changed since the page was
/// last updated.
fn ready(sets: &ServerSets, in_use: &InUse, set_id: &str) -> Result<Ready, String> {
    let (address, server) = match (in_use.address, &in_use.server) {
        (Some(address), Some(server)) => (address, server),
        _ => match &in_use.problem {
            Some(problem) => return Err(problem.clone()),
            None => return Err(Failed::NoAnswer.to_string()),
        },
    };

    let id_in_use = if in_use.external {
        external_id(&server.id)
    } else {
        LOCAL.to_string()
    };

    if set_id != id_in_use {
        return Err("the launcher is set to a different server".to_string());
    }

    if has_moved(sets, in_use) {
        return Err("the server's new address hasn't been confirmed".to_string());
    }

    Ok(Ready {
        address,
        id: server.id.clone(),
        external: in_use.external,
    })
}

/// Whether the server in use is a known external server at a different address.
fn has_moved(sets: &ServerSets, in_use: &InUse) -> bool {
    let server = match &in_use.server {
        Some(server) => server,
        None => return false,
    };

    if !in_use.external {
        return false;
    }

    match sets.find(&server.id, true) {
        Some(set) => set.address != in_use.address,
        None => false,
    }
}

/// Updates the characters of every account signed in to the server in use.
fn refresh(sets: &mut ServerSets, in_use: &InUse) {
    sets.clear_logins();

    let (address, server) = match (in_use.address, &in_use.server) {
        (Some(address), Some(server)) => (address, server),
        _ => return,
    };

    if !in_use.external {
        sets.last_local = server.id.clone();
    }

    if has_moved(sets, in_use) {
        return;
    }

    let set = match sets.find_mut(&server.id, in_use.external) {
        Some(set) => set,
        None => return,
    };

    for account in &mut set.accounts {
        if account.key.is_empty() {
            continue;
        }

        match requests::characters(address, &account.key) {
            Ok(list) => {
                account.characters = list.characters;
                account.logged_in = list.logged_in;
                account.in_game = list.in_game;
            }
            Err(Failed::NotSignedIn) => account.key.clear(),
            // The last known characters stay until the server answers again
            Err(_) => break,
        }
    }

    set.remove_missing_members();
}

/// The set the page calls `set_id`.
fn find_set<'a>(sets: &'a mut ServerSets, set_id: &str) -> Result<&'a mut ServerSet, String> {
    let last_local = sets.last_local.clone();

    let set = match set_id.strip_prefix(EXTERNAL) {
        Some(id) => sets.find_mut(id, true),
        None => sets.find_mut(&last_local, false),
    };

    match set {
        Some(set) => Ok(set),
        None => Err("couldn't find that server set".to_string()),
    }
}

/// What was typed to sign in.
struct Login<'a> {
    account: &'a str,
    /// Empty if the server doesn't need one.
    password: &'a str,
}

fn sign_in(
    sets: &mut ServerSets,
    in_use: &InUse,
    set_id: &str,
    login: &Login,
) -> Result<(), String> {
    let ready = ready(sets, in_use, set_id)?;

    let hash = if login.password.is_empty() {
        String::new()
    } else {
        password::hash_as_hex(login.account, login.password)
    };

    let account = login.account.trim();

    let signed_in = match requests::sign_in(ready.address, account, &hash) {
        Ok(signed_in) => signed_in,
        Err(failed) => return Err(failed.to_string()),
    };

    let list = match requests::characters(ready.address, &signed_in.key) {
        Ok(list) => list,
        Err(failed) => return Err(failed.to_string()),
    };

    let account = Account {
        name: signed_in.account,
        key: signed_in.key,
        characters: list.characters,
        logged_in: list.logged_in,
        in_game: list.in_game,
    };

    if !ready.external {
        sets.last_local = ready.id.clone();
    }

    let set = match sets.find_mut(&ready.id, ready.external) {
        Some(set) => set,
        None => {
            let address = if ready.external {
                Some(ready.address)
            } else {
                None
            };

            sets.sets.push(ServerSet {
                id: ready.id,
                address,
                accounts: vec![account],
                groups: Vec::new(),
            });

            return Ok(());
        }
    };

    match set.account_mut(&account.name) {
        Some(existing) => {
            // The new key replaces this one, so the server doesn't need to keep it
            if !existing.key.is_empty() {
                let _ = requests::sign_out(ready.address, &existing.key);
            }

            *existing = account;
        }
        None => set.accounts.push(account),
    }

    Ok(())
}

/// Removes the account from the launcher. The server is told if it's the one in use and it
/// answers; otherwise its key is only removed here.
fn sign_out(sets: &mut ServerSets, in_use: &InUse, set_id: &str, name: &str) -> Result<(), String> {
    let address = match ready(sets, in_use, set_id) {
        Ok(ready) => Some(ready.address),
        Err(_) => None,
    };

    let set = find_set(sets, set_id)?;

    if let (Some(address), Some(account)) = (address, set.account_mut(name)) {
        let _ = requests::sign_out(address, &account.key);
    }

    set.accounts.retain(|account| account.name != name);
    set.remove_missing_members();
    Ok(())
}

/// A one-time code that logs the client in to the account.
fn login_code(
    sets: &mut ServerSets,
    in_use: &InUse,
    set_id: &str,
    name: &str,
    character: Option<i64>,
) -> Result<String, String> {
    let ready = ready(sets, in_use, set_id)?;

    let set = match sets.find_mut(&ready.id, ready.external) {
        Some(set) => set,
        None => return Err("couldn't find that server set".to_string()),
    };

    let account = match set.account_mut(name) {
        Some(account) => account,
        None => return Err(format!("not signed in to {name}")),
    };

    match requests::code(ready.address, &account.key, character) {
        Ok(code) => Ok(code),
        Err(failed) => {
            if failed == Failed::NotSignedIn {
                account.key.clear();
            }

            Err(failed.to_string())
        }
    }
}

/// Lets the server's keys be sent to the address it's at now. `address` is the one the player
/// was shown.
fn confirm_address(
    sets: &mut ServerSets,
    in_use: &InUse,
    set_id: &str,
    address: &str,
) -> Result<(), String> {
    let (current, server) = match (in_use.address, &in_use.server) {
        (Some(current), Some(server)) => (current, server),
        _ => return Err(Failed::NoAnswer.to_string()),
    };

    if !in_use.external || set_id != external_id(&server.id) || address != current.to_string() {
        return Err("the launcher is set to a different server".to_string());
    }

    match sets.find_mut(&server.id, true) {
        Some(set) => {
            set.address = Some(current);
            Ok(())
        }
        None => Err("couldn't find that server set".to_string()),
    }
}

#[cfg(test)]
mod tests;
