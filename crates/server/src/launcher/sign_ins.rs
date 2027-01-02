//! The accounts launchers are signed in to.
//!
//! A launcher that signs in gets a random key, which it uses from then on instead of the
//! password. The database only has a hash of each key, so a copy of the database can't be used
//! to sign in.

use aws_lc_rs::digest;
use rusqlite::Connection;

use crate::accounts::{self, Account};
use crate::{clock, random};

const KEY_BYTES: usize = 32;

/// Signs a launcher in to the account and gives its key.
pub fn create(database: &Connection, account_id: i64) -> Result<String, String> {
    let key = random::hex(KEY_BYTES)?;
    let insert = "INSERT INTO sign_ins (key_hash, account_id, created_at) VALUES (?1, ?2, ?3)";
    let values = (hash(&key), account_id, clock::unix_seconds());

    match database.execute(insert, values) {
        Ok(_) => Ok(key),
        Err(error) => Err(error.to_string()),
    }
}

/// The account the key is for, or `None` if the key doesn't work.
pub fn account(database: &Connection, key: &str) -> rusqlite::Result<Option<Account>> {
    let query = "SELECT account_id FROM sign_ins WHERE key_hash = ?1";

    match database.query_row(query, [hash(key)], |row| row.get(0)) {
        Ok(account_id) => accounts::find_by_id(database, account_id),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Signs the launcher with this key out. A key that doesn't work changes nothing.
pub fn remove(database: &Connection, key: &str) -> rusqlite::Result<()> {
    database.execute("DELETE FROM sign_ins WHERE key_hash = ?1", [hash(key)])?;
    Ok(())
}

fn hash(key: &str) -> Vec<u8> {
    let hash = digest::digest(&digest::SHA256, key.as_bytes());
    hash.as_ref().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, database};

    #[test]
    fn a_key_works_until_its_launcher_signs_out() {
        let database = database();
        let first = create(&database, ACCOUNT_ID).unwrap();
        let second = create(&database, ACCOUNT_ID).unwrap();

        let found = account(&database, &first).unwrap().unwrap();
        assert_eq!(found.id, ACCOUNT_ID);

        remove(&database, &first).unwrap();

        assert_eq!(account(&database, &first).unwrap(), None);
        assert!(account(&database, &second).unwrap().is_some());
    }

    #[test]
    fn the_database_does_not_have_the_key() {
        let database = database();
        let key = create(&database, ACCOUNT_ID).unwrap();

        let query = "SELECT key_hash FROM sign_ins";
        let kept: Vec<u8> = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert_eq!(kept, hash(&key));
        assert_ne!(kept, key.as_bytes());
    }
}
