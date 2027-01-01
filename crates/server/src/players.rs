//! Who is logged in. An account is only logged in once: a new login replaces the one before it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::Notify;

/// The logins, by account ID.
#[derive(Default)]
pub struct Players(Mutex<HashMap<i64, Player>>);

struct Player {
    connection: usize,
    character_id: Option<i64>,
    replaced: Arc<Notify>,
}

/// An account that's logged in.
#[derive(Debug, PartialEq)]
pub struct Online {
    /// None while no character is selected.
    pub character_id: Option<i64>,
}

/// One connection's login. Dropping it logs the account out.
pub struct Login<'a> {
    players: &'a Players,
    account_id: i64,
    connection: usize,
    replaced: Arc<Notify>,
}

impl Players {
    /// Logs the account in, and tells the login it replaces, if there is one.
    pub fn log_in(&self, account_id: i64, connection: usize) -> Login<'_> {
        let replaced = Arc::new(Notify::new());

        let player = Player {
            connection,
            character_id: None,
            replaced: replaced.clone(),
        };

        if let Some(previous) = self.lock().insert(account_id, player) {
            previous.replaced.notify_one();
        }

        Login {
            players: self,
            account_id,
            connection,
            replaced,
        }
    }

    pub fn find(&self, account_id: i64) -> Option<Online> {
        let players = self.lock();
        let player = players.get(&account_id)?;

        Some(Online {
            character_id: player.character_id,
        })
    }

    /// Whether the character is in the game.
    pub fn is_playing(&self, character_id: i64) -> bool {
        for player in self.lock().values() {
            if player.character_id == Some(character_id) {
                return true;
            }
        }

        false
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i64, Player>> {
        match self.0.lock() {
            Ok(players) => players,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Login<'_> {
    /// Waits until another login replaces this one.
    pub async fn replaced(&self) {
        self.replaced.notified().await;
    }

    pub fn set_character(&self, character_id: Option<i64>) {
        let mut players = self.players.lock();

        if let Some(player) = players.get_mut(&self.account_id) {
            // The account may belong to a newer login by now
            if player.connection == self.connection {
                player.character_id = character_id;
            }
        }
    }
}

impl Drop for Login<'_> {
    fn drop(&mut self) {
        let mut players = self.players.lock();

        let newest = match players.get(&self.account_id) {
            Some(player) => player.connection,
            None => return,
        };

        if newest == self.connection {
            players.remove(&self.account_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_online_until_its_login_ends() {
        let players = Players::default();
        assert_eq!(players.find(1), None);

        let login = players.log_in(1, 10);
        assert_eq!(players.find(1), Some(Online { character_id: None }));

        login.set_character(Some(5));
        let online = Online {
            character_id: Some(5),
        };

        assert_eq!(players.find(1), Some(online));
        assert_eq!(players.find(2), None);
        assert!(players.is_playing(5));
        assert!(!players.is_playing(6));

        drop(login);
        assert_eq!(players.find(1), None);
        assert!(!players.is_playing(5));
    }

    #[tokio::test]
    async fn a_new_login_replaces_the_one_before_it() {
        let players = Players::default();
        let first = players.log_in(1, 10);
        let second = players.log_in(1, 11);

        first.replaced().await;
        second.set_character(Some(5));

        // The first login can't change the second one anymore
        first.set_character(Some(6));
        drop(first);

        let online = Online {
            character_id: Some(5),
        };

        assert_eq!(players.find(1), Some(online));
    }
}
