//! Patching and restoring a whole client: its files, firewall rules, certificates and settings.
//!
//! The patcher and the launcher both use this. `on_step` gets each step as it starts, with how
//! much is done so far as a percentage.

use std::path::{Path, PathBuf};

use config::{ServerConfig, StartConfig};
use launch::firewall;

use crate::certificates;
use crate::files::{self, State};

/// The settings patching reads, and changes once the client is patched.
pub struct Settings {
    pub folder: PathBuf,
    pub start: StartConfig,
    pub server: ServerConfig,
}

/// What patching changed besides the client.
pub struct Patched {
    /// The server only reads its certificates when it starts.
    pub certificates_changed: bool,
    /// The certificates folder the server used before, if it was a different one.
    pub previous_certificates: Option<PathBuf>,
}

pub fn load_settings(folder: PathBuf) -> Result<Settings, String> {
    let start = match config::load(&config::start_file(&folder)) {
        Ok(start) => start,
        Err(error) => return Err(error.to_string()),
    };

    let server = match config::load(&config::server_file(&folder)) {
        Ok(server) => server,
        Err(error) => return Err(error.to_string()),
    };

    Ok(Settings {
        folder,
        start,
        server,
    })
}

/// Where patching saves the certificates.
pub fn certificates_folder(config_folder: &Path) -> PathBuf {
    // Never the folder in certificatesFolder, which may belong to something else
    ServerConfig::default().certificates_in(config_folder)
}

/// Checks every file is clean or has its clean original, without changing anything.
pub fn check_files(client: &Path, settings: &Settings) -> Result<(), String> {
    for file in files::all() {
        let state = files::state(client, file, settings.start.server_address, None)?;

        if state == State::Unknown {
            return Err(format!(
                "{} doesn't match a clean client of build 3724492, and no clean original was \
                 found. No files were changed",
                file.path
            ));
        }
    }

    Ok(())
}

pub fn patch(
    client: &Path,
    settings: Settings,
    on_step: &dyn Fn(u8, &str),
) -> Result<Patched, String> {
    on_step(5, "Checking the client files");
    check_files(client, &settings)?;

    // Before the files, so a client set up for this server is never without them
    on_step(
        20,
        "Checking Windows Firewall. Adding rules requires administrator permission",
    );
    firewall::block(client)?;

    on_step(50, "Preparing the server's certificates");
    let certificates_folder = certificates_folder(&settings.folder);
    let had_certificates = certificates::authority_in(&certificates_folder)?.is_some();
    let authority = certificates::find_or_make(&certificates_folder)?;

    on_step(65, "Patching the client files");
    let changes = files::changes(client, settings.start.server_address, &authority)?;
    files::apply(client, &changes)?;

    on_step(85, "Saving the settings");
    let previous_certificates = save_settings(client, settings)?;

    Ok(Patched {
        certificates_changed: !had_certificates || previous_certificates.is_some(),
        previous_certificates,
    })
}

/// Sets Start.bat and the launcher to this client, and the server to the certificates it trusts.
/// Gives the certificates folder the server used before, if it was a different one.
fn save_settings(client: &Path, settings: Settings) -> Result<Option<PathBuf>, String> {
    let mut start = settings.start;
    start.client_folder = client.to_path_buf();

    if let Err(error) = config::store(&config::start_file(&settings.folder), &start) {
        return Err(error.to_string());
    }

    let mut server = settings.server;

    let old = server.general.certificates_folder;

    if old.as_os_str().is_empty() {
        return Ok(None);
    }

    server.general.certificates_folder = PathBuf::new();

    if let Err(error) = config::store(&config::server_file(&settings.folder), &server) {
        return Err(error.to_string());
    }

    Ok(Some(old))
}

/// Restores the client's original files and removes its firewall rules. Gives false if there
/// weren't any rules.
pub fn undo(client: &Path, on_step: &dyn Fn(u8, &str)) -> Result<bool, String> {
    on_step(10, "Restoring the original client files");
    files::undo(client, &files::all())?;

    // After the files, so a client set up for this server is never without them
    on_step(
        40,
        "Removing the firewall rules. This requires administrator permission",
    );
    firewall::unblock(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    fn saved(name: &str, certificates_folder: &str) -> (Option<PathBuf>, Settings) {
        let folder = env::temp_dir().join(format!("eve-rs-setup-{name}"));
        let _ = fs::remove_dir_all(&folder);

        let mut server = ServerConfig::default();
        server.general.certificates_folder = PathBuf::from(certificates_folder);

        let settings = Settings {
            folder: folder.clone(),
            start: StartConfig::default(),
            server,
        };

        let previous = save_settings(Path::new("D:/EVE/tq"), settings).unwrap();
        (previous, load_settings(folder).unwrap())
    }

    #[test]
    fn the_client_folder_is_saved() {
        let (previous, settings) = saved("client", "");

        assert_eq!(previous, None);
        assert_eq!(settings.start.client_folder, PathBuf::from("D:/EVE/tq"));
    }

    #[test]
    fn another_certificates_folder_is_replaced() {
        let (previous, settings) = saved("certificates", "C:/certs");

        assert_eq!(previous, Some(PathBuf::from("C:/certs")));
        let folder = settings.server.general.certificates_folder;
        assert_eq!(folder, PathBuf::new());
    }
}
