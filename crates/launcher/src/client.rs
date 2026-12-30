//! The client folder in `config/start.json`, and the state of the client in it.

use std::path::{Path, PathBuf};

use config::{ServerConfig, StartConfig};
use launch::firewall;
use patch::certificates;
use patch::files::{self, State};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClientState {
    NotSelected,
    NotPatched,
    Patched,
    /// Can't be used or patched, such as another build.
    Invalid,
}

#[derive(Debug, Serialize)]
pub struct ClientStatus {
    folder: PathBuf,
    state: ClientState,
    message: String,
}

pub fn status() -> Result<ClientStatus, String> {
    let config_folder = config_folder()?;
    let start = load_start(&config_folder)?;
    Ok(status_of(&start, &config_folder))
}

/// Saves `folder` as the client folder, if there's a client in it.
pub fn choose(folder: &Path) -> Result<ClientStatus, String> {
    let config_folder = config_folder()?;
    let mut start = load_start(&config_folder)?;
    start.client_folder = launch::client::find_folder(folder)?;

    match config::store(&config::start_file(&config_folder), &start) {
        Ok(()) => Ok(status_of(&start, &config_folder)),
        Err(error) => Err(error.to_string()),
    }
}

fn config_folder() -> Result<PathBuf, String> {
    match config::beside_exe(config::CONFIG_FOLDER) {
        Ok(folder) => Ok(folder),
        Err(error) => Err(format!("couldn't find the config folder: {error}")),
    }
}

fn load_start(config_folder: &Path) -> Result<StartConfig, String> {
    match config::load(&config::start_file(config_folder)) {
        Ok(start) => Ok(start),
        Err(error) => Err(error.to_string()),
    }
}

fn status_of(start: &StartConfig, config_folder: &Path) -> ClientStatus {
    let (state, message) = check(start, config_folder);

    ClientStatus {
        folder: start.client_folder.clone(),
        state,
        message,
    }
}

fn check(start: &StartConfig, config_folder: &Path) -> (ClientState, String) {
    if start.client_folder.as_os_str().is_empty() {
        let message = "No client folder selected".to_string();
        return (ClientState::NotSelected, message);
    }

    // The patcher always uses this folder, whatever certificatesFolder is set to
    let certificates_folder = ServerConfig::default().certificates_in(config_folder);

    let authority = match certificates::authority_in(&certificates_folder) {
        Ok(authority) => authority,
        Err(reason) => return (ClientState::Invalid, reason),
    };

    let mut patched = true;

    for file in files::all() {
        let state = files::state(
            &start.client_folder,
            file,
            start.server_address,
            authority.as_deref(),
        );

        match state {
            Ok(State::Patched) => {}
            Ok(State::Clean | State::Changed) => patched = false,
            Ok(State::Unknown) => {
                let message = format!(
                    "{} doesn't match a clean client of build 3724492",
                    file.path
                );

                return (ClientState::Invalid, message);
            }
            Err(reason) => return (ClientState::Invalid, reason),
        }
    }

    if !patched {
        return (ClientState::NotPatched, "Not patched".to_string());
    }

    // Patching adds the firewall rules, so a client without them has to be patched again
    match firewall::check(&start.client_folder) {
        Ok(()) => (ClientState::Patched, "Patched".to_string()),
        Err(reason) => (ClientState::NotPatched, reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn no_folder_is_not_selected() {
        let (state, _) = check(&StartConfig::default(), &env::temp_dir());
        assert_eq!(state, ClientState::NotSelected);
    }

    #[test]
    fn a_folder_without_a_client_is_invalid() {
        let start = StartConfig {
            client_folder: env::temp_dir().join("eve-rs-launcher-no-client"),
            ..StartConfig::default()
        };

        let (state, message) = check(&start, &env::temp_dir());

        assert_eq!(state, ClientState::Invalid);
        assert!(message.contains("start.ini"), "{message}");
    }
}
