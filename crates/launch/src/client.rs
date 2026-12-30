//! The client's own settings, in `start.ini` in its `tq` folder.
//!
//! A client set up for this server names it there and uses the Placebo crypto pack, which is
//! what this server speaks. A client set up for CCP's servers is never started.

use std::fs;
use std::net::IpAddr;
use std::path::{self, Path, PathBuf};

pub const START_INI: &str = "start.ini";

const CRYPTO_PACK: &str = "Placebo";

/// The client's `tq` folder, given that or its install folder. Always a full path, since it goes
/// in the settings and the firewall rules.
pub fn find_folder(given: &Path) -> Result<PathBuf, String> {
    let full = match path::absolute(given) {
        Ok(full) => full,
        Err(error) => return Err(format!("couldn't use {}: {error}", given.display())),
    };

    for folder in [full.join("tq"), full.clone()] {
        if folder.join(START_INI).is_file() {
            return Ok(folder);
        }
    }

    Err(format!(
        "couldn't find a client in {}. The tq folder needs to contain start.ini",
        full.display()
    ))
}

/// Checks the client in `client_folder` connects to `server_address`. Says what's wrong if it
/// doesn't, in words a person can act on.
pub fn check(client_folder: &Path, server_address: IpAddr) -> Result<(), String> {
    if client_folder.as_os_str().is_empty() {
        let reason = "clientFolder isn't set in config/start.json. Set it to the client's tq \
                      folder, which contains start.ini";

        return Err(reason.to_string());
    }

    let path = client_folder.join(START_INI);

    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            let reason = format!(
                "couldn't read {}: {error}. Check that clientFolder is the client's tq folder",
                path.display()
            );

            return Err(reason);
        }
    };

    check_settings(&text, server_address)
}

/// The same check, on the text of `start.ini`.
fn check_settings(text: &str, server_address: IpAddr) -> Result<(), String> {
    let wanted = server_address.to_string();

    match setting(text, "server") {
        Some(server) => {
            if server != wanted {
                let reason =
                    format!("start.ini has server = {server}, but needs server = {wanted}");

                return Err(reason);
            }
        }
        None => {
            let reason = format!("start.ini has no server setting. Add server = {wanted}");
            return Err(reason);
        }
    }

    match setting(text, "cryptoPack") {
        Some(pack) => {
            if pack != CRYPTO_PACK {
                let reason = format!(
                    "start.ini has cryptoPack = {pack}, but needs cryptoPack = {CRYPTO_PACK}"
                );

                return Err(reason);
            }
        }
        None => {
            let reason =
                format!("start.ini has no cryptoPack setting. Add cryptoPack = {CRYPTO_PACK}");

            return Err(reason);
        }
    }

    Ok(())
}

/// A setting's value from lines like `name = value`. The name's case doesn't matter, and if a
/// name comes twice the last one counts.
fn setting(text: &str, name: &str) -> Option<String> {
    let mut found = None;

    for line in text.lines() {
        let (key, value) = match line.split_once('=') {
            Some(parts) => parts,
            None => continue,
        };

        if key.trim().eq_ignore_ascii_case(name) {
            found = Some(value.trim().to_string());
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const THIS_COMPUTER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    // Part of the start.ini of a client set up for this server
    const SET_UP: &str = "[main]\nversion = 24.02\ncryptoPack = Placebo\n\
                          server = 127.0.0.1\nport=26000\n";

    #[test]
    fn either_folder_finds_the_client() {
        let install = std::env::temp_dir().join("eve-rs-launch-folders");
        let tq = install.join("tq");
        fs::create_dir_all(&tq).unwrap();
        fs::write(tq.join(START_INI), "").unwrap();

        assert_eq!(find_folder(&install), Ok(tq.clone()));
        assert_eq!(find_folder(&tq), Ok(tq));
        assert!(find_folder(&std::env::temp_dir().join("eve-rs-no-client")).is_err());
    }

    #[test]
    fn a_client_set_up_for_this_server_passes() {
        assert_eq!(check_settings(SET_UP, THIS_COMPUTER), Ok(()));
    }

    #[test]
    fn a_client_pointed_elsewhere_is_refused() {
        let text = SET_UP.replace("127.0.0.1", "87.237.34.200");
        let error = check_settings(&text, THIS_COMPUTER).unwrap_err();
        assert!(error.contains("server = 87.237.34.200"), "{error}");

        let text = SET_UP.replace("server = 127.0.0.1\n", "");
        let error = check_settings(&text, THIS_COMPUTER).unwrap_err();
        assert!(error.contains("no server setting"), "{error}");
    }

    #[test]
    fn only_the_placebo_crypto_pack_will_do() {
        let text = SET_UP.replace("Placebo", "CryptoAPI");
        let error = check_settings(&text, THIS_COMPUTER).unwrap_err();
        assert!(error.contains("cryptoPack = CryptoAPI"), "{error}");

        let text = SET_UP.replace("cryptoPack = Placebo\n", "");
        let error = check_settings(&text, THIS_COMPUTER).unwrap_err();
        assert!(error.contains("Add cryptoPack = Placebo"), "{error}");
    }

    #[test]
    fn another_server_address_works_once_both_name_it() {
        let friend: IpAddr = "192.168.1.20".parse().unwrap();
        let text = SET_UP.replace("127.0.0.1", "192.168.1.20");

        assert_eq!(check_settings(&text, friend), Ok(()));
        assert!(check_settings(SET_UP, friend).is_err());
    }

    #[test]
    fn an_unset_or_wrong_folder_says_what_to_do() {
        let error = check(Path::new(""), THIS_COMPUTER).unwrap_err();
        assert!(error.contains("clientFolder isn't set"), "{error}");

        let folder = std::env::temp_dir().join("eve-rs-no-client-here");
        let error = check(&folder, THIS_COMPUTER).unwrap_err();
        assert!(error.contains("start.ini"), "{error}");
    }
}
