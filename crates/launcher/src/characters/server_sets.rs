//! The accounts and characters saved for each server, in `config/server-sets.json`.
//!
//! The file has the keys that sign the launcher in, but never a password.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "server-sets.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerSets {
    /// The ID of the last server beside the launcher. Its set is the one called Local.
    pub last_local: String,
    pub sets: Vec<ServerSet>,
}

/// One server's accounts. Servers are recognised by their ID, since an address can change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSet {
    pub id: String,
    /// Where an external server was last used, or None for a server beside the launcher.
    pub address: Option<SocketAddr>,
    pub accounts: Vec<Account>,
    /// Missing from files saved before there were groups.
    #[serde(default)]
    pub groups: Vec<Group>,
}

/// Characters that are started together. They're all on different accounts, since an account can
/// only be logged in once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Different from the server set's other groups.
    pub id: u32,
    pub name: String,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    /// The account's name.
    pub account: String,
    /// The character's ID.
    pub character: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    /// Empty once the server stops accepting it.
    pub key: String,
    pub characters: Vec<Character>,
    /// Whether a client is logged in to it. Like `in_game`, it's only known while the server
    /// answers, so it isn't saved.
    #[serde(skip)]
    pub logged_in: bool,
    /// The ID of the character being played.
    #[serde(skip)]
    pub in_game: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub id: i64,
    pub name: String,
    pub ship: Option<String>,
    pub station: Option<String>,
}

impl ServerSets {
    pub fn find(&self, id: &str, external: bool) -> Option<&ServerSet> {
        self.sets
            .iter()
            .find(|set| set.id == id && set.address.is_some() == external)
    }

    pub fn find_mut(&mut self, id: &str, external: bool) -> Option<&mut ServerSet> {
        self.sets
            .iter_mut()
            .find(|set| set.id == id && set.address.is_some() == external)
    }

    /// The external server last used at this address.
    pub fn at_address(&self, address: SocketAddr) -> Option<&ServerSet> {
        let mut found = None;

        for set in &self.sets {
            if set.address == Some(address) {
                found = Some(set);
            }
        }

        found
    }

    /// Clears which accounts are logged in.
    pub fn clear_logins(&mut self) {
        for set in &mut self.sets {
            for account in &mut set.accounts {
                account.logged_in = false;
                account.in_game = None;
            }
        }
    }

    /// What goes in the file. A server is only saved once an account on it has a character.
    pub fn to_save(&self) -> ServerSets {
        let mut kept = ServerSets::default();

        for set in &self.sets {
            let mut set = set.clone();
            set.accounts
                .retain(|account| !account.characters.is_empty());

            if set.accounts.is_empty() {
                continue;
            }

            if set.address.is_none() && set.id == self.last_local {
                kept.last_local = self.last_local.clone();
            }

            kept.sets.push(set);
        }

        kept.clear_logins();
        kept
    }
}

impl ServerSet {
    pub fn account_mut(&mut self, name: &str) -> Option<&mut Account> {
        self.accounts
            .iter_mut()
            .find(|account| account.name == name)
    }

    pub fn has_character(&self, account_name: &str, character_id: i64) -> bool {
        for account in &self.accounts {
            if account.name != account_name {
                continue;
            }

            for character in &account.characters {
                if character.id == character_id {
                    return true;
                }
            }
        }

        false
    }

    /// Takes the characters that don't exist anymore out of the groups.
    pub fn remove_missing_members(&mut self) {
        let mut groups = std::mem::take(&mut self.groups);

        for group in &mut groups {
            group
                .members
                .retain(|member| self.has_character(&member.account, member.character));
        }

        self.groups = groups;
    }
}

pub fn file(config_folder: &Path) -> PathBuf {
    config_folder.join(FILE)
}

/// Doesn't create the file, since it only exists once there's something to save.
pub fn load(path: &Path) -> Result<ServerSets, String> {
    if !path.exists() {
        return Ok(ServerSets::default());
    }

    match config::load(path) {
        Ok(sets) => Ok(sets),
        Err(error) => Err(error.to_string()),
    }
}

pub fn store(path: &Path, sets: &ServerSets) -> Result<(), String> {
    match config::store(path, sets) {
        Ok(()) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    fn account(name: &str, characters: Vec<Character>) -> Account {
        Account {
            name: name.to_string(),
            key: "key".to_string(),
            characters,
            logged_in: false,
            in_game: None,
        }
    }

    fn bob() -> Character {
        Character {
            id: 1,
            name: "Bob".to_string(),
            ship: None,
            station: None,
        }
    }

    #[test]
    fn only_accounts_with_characters_are_saved() {
        let empty = ServerSet {
            id: "empty".to_string(),
            address: None,
            accounts: vec![account("Scarlet", Vec::new())],
            groups: Vec::new(),
        };

        let mut sets = ServerSets {
            last_local: "empty".to_string(),
            sets: vec![empty],
        };

        assert_eq!(sets.to_save(), ServerSets::default());

        sets.sets[0].accounts.push(account("Crimson", vec![bob()]));
        let saved = sets.to_save();

        assert_eq!(saved.last_local, "empty");
        assert_eq!(saved.sets[0].accounts, [account("Crimson", vec![bob()])]);
    }

    #[test]
    fn what_is_saved_loads_again() {
        let path = env::temp_dir().join("eve-rs-server-sets-test.json");
        let _ = fs::remove_file(&path);

        assert_eq!(load(&path), Ok(ServerSets::default()));
        assert!(!path.exists());

        let miners = Group {
            id: 1,
            name: "Miners".to_string(),
            members: vec![Member {
                account: "Scarlet".to_string(),
                character: 1,
            }],
        };

        let sets = ServerSets {
            last_local: String::new(),
            sets: vec![ServerSet {
                id: "7e".to_string(),
                address: Some(SocketAddr::from(([192, 168, 1, 20], 26002))),
                accounts: vec![account("Scarlet", vec![bob()])],
                groups: vec![miners],
            }],
        };

        store(&path, &sets).unwrap();
        assert_eq!(load(&path), Ok(sets));

        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_without_groups_still_loads() {
        let path = env::temp_dir().join("eve-rs-server-sets-old-test.json");
        let old =
            "{\"lastLocal\":\"7e\",\"sets\":[{\"id\":\"7e\",\"address\":null,\"accounts\":[]}]}";
        fs::write(&path, old).unwrap();

        let sets = load(&path).unwrap();
        assert!(sets.sets[0].groups.is_empty());

        fs::remove_file(&path).unwrap();
    }
}
