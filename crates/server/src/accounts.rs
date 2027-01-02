//! Accounts: who can log in.
//!
//! The client never sends the password itself, only a hash of it. The hash an account is created
//! with becomes its password.

use std::fmt;

use config::ServerConfig;
use rusqlite::{Connection, Row};

use crate::clock;

const COLUMNS: &str = "id, name, password_hash, created_at, omega, gm";

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub password_hash: Vec<u8>,
    /// Seconds since 1970.
    pub created_at: i64,
    /// Omega, or Alpha with its limits.
    pub omega: bool,
    /// A GM can use commands, such as creating items.
    pub gm: bool,
}

#[derive(Debug, PartialEq)]
pub struct LoggedIn {
    pub account: Account,
    pub created: bool,
}

#[derive(Debug)]
pub enum Refused {
    UnknownAccount(String),
    WrongPassword(String),
    /// A login code that was already used, has expired or never existed.
    BadCode,
    Database(rusqlite::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::UnknownAccount(name) => write!(
                f,
                "account {name} doesn't exist, and autoCreateAccounts is off in config/server.json"
            ),
            Refused::WrongPassword(name) => write!(f, "wrong password for {name}"),
            Refused::BadCode => write!(f, "the login code was already used or has expired"),
            Refused::Database(error) => write!(f, "database error: {error}"),
        }
    }
}

impl Refused {
    /// The code the client shows a dialog for. A database failure is the server's fault, not the
    /// player's, so it has none: the log has the reason.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Refused::UnknownAccount(_) => Some("LoginAuthFailed"),
            Refused::WrongPassword(_) => Some("LoginAuthFailed"),
            Refused::BadCode => Some("LoginAuthFailed"),
            Refused::Database(_) => None,
        }
    }
}

/// The account with this name, whatever its case.
pub fn find(database: &Connection, name: &str) -> rusqlite::Result<Option<Account>> {
    let query = format!("SELECT {COLUMNS} FROM accounts WHERE name = ?1");

    match database.query_row(&query, [name], read_account) {
        Ok(account) => Ok(Some(account)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn find_by_id(database: &Connection, id: i64) -> rusqlite::Result<Option<Account>> {
    let query = format!("SELECT {COLUMNS} FROM accounts WHERE id = ?1");

    match database.query_row(&query, [id], read_account) {
        Ok(account) => Ok(Some(account)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn create(
    database: &Connection,
    name: &str,
    password_hash: &[u8],
    omega: bool,
) -> rusqlite::Result<Account> {
    let created_at = clock::unix_seconds();

    let insert = "INSERT INTO accounts (name, password_hash, created_at, omega)
        VALUES (?1, ?2, ?3, ?4)";

    database.execute(insert, (name, password_hash, created_at, omega))?;

    Ok(Account {
        id: database.last_insert_rowid(),
        name: name.to_string(),
        password_hash: password_hash.to_vec(),
        created_at,
        omega,
        gm: false,
    })
}

pub fn set_gm(database: &Connection, id: i64, gm: bool) -> rusqlite::Result<()> {
    database.execute("UPDATE accounts SET gm = ?1 WHERE id = ?2", (gm, id))?;
    Ok(())
}

/// Whether the character belongs to a GM's account.
pub fn is_gm(database: &Connection, character_id: i64) -> rusqlite::Result<bool> {
    database.query_row(
        "SELECT gm FROM accounts WHERE id = (SELECT account_id FROM characters WHERE id = ?1)",
        [character_id],
        |row| row.get(0),
    )
}

/// Whether the character belongs to an Omega account.
pub fn is_omega(database: &Connection, character_id: i64) -> rusqlite::Result<bool> {
    database.query_row(
        "SELECT omega FROM accounts WHERE id = (SELECT account_id FROM characters WHERE id = ?1)",
        [character_id],
        |row| row.get(0),
    )
}

/// Finds the account and checks its password, or makes a new account, as the config says.
pub fn log_in(
    database: &Connection,
    name: &str,
    password_hash: &[u8],
    config: &ServerConfig,
) -> Result<LoggedIn, Refused> {
    let found = match find(database, name) {
        Ok(found) => found,
        Err(error) => return Err(Refused::Database(error)),
    };

    match found {
        Some(account) => {
            if config.account.check_passwords && account.password_hash != password_hash {
                return Err(Refused::WrongPassword(account.name));
            }

            Ok(LoggedIn {
                account,
                created: false,
            })
        }
        None => {
            if !config.account.auto_create_accounts {
                return Err(Refused::UnknownAccount(name.to_string()));
            }

            let omega = !config.account.alpha_clones;

            match create(database, name, password_hash, omega) {
                Ok(account) => Ok(LoggedIn {
                    account,
                    created: true,
                }),
                Err(error) => Err(Refused::Database(error)),
            }
        }
    }
}

fn read_account(row: &Row) -> rusqlite::Result<Account> {
    let id = row.get(0)?;
    let name = row.get(1)?;
    let password_hash = row.get(2)?;
    let created_at = row.get(3)?;
    let omega = row.get(4)?;
    let gm = row.get(5)?;

    Ok(Account {
        id,
        name,
        password_hash,
        created_at,
        omega,
        gm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;

    fn new_database() -> Connection {
        let mut database = Connection::open_in_memory().unwrap();
        database::migrate(&mut database, database::MIGRATIONS).unwrap();
        database
    }

    fn refused(result: Result<LoggedIn, Refused>) -> String {
        match result {
            Err(refused) => refused.to_string(),
            Ok(logged_in) => panic!("expected a refusal, got {logged_in:?}"),
        }
    }

    #[test]
    fn a_created_account_can_be_found_by_any_case() {
        let database = new_database();
        let created = create(&database, "Scarlet", b"hash", true).unwrap();

        let found = find(&database, "sCARLET").unwrap();

        assert_eq!(found, Some(created));
        assert_eq!(find(&database, "Someone else").unwrap(), None);
    }

    #[test]
    fn the_same_name_logs_in_to_the_same_account() {
        let database = new_database();
        let config = ServerConfig::default();

        let first = log_in(&database, "Scarlet", b"hash", &config).unwrap();
        let second = log_in(&database, "scarlet", b"hash", &config).unwrap();

        assert!(first.created);
        assert!(!second.created);
        assert_eq!(first.account.id, second.account.id);
        assert_eq!(second.account.name, "Scarlet");
    }

    #[test]
    fn each_new_name_gets_its_own_account() {
        let database = new_database();
        let config = ServerConfig::default();

        let first = log_in(&database, "Scarlet", b"hash", &config).unwrap();
        let second = log_in(&database, "Crimson", b"hash", &config).unwrap();

        assert_ne!(first.account.id, second.account.id);
    }

    #[test]
    fn changing_the_clone_setting_only_affects_new_accounts() {
        let database = new_database();
        let omega = ServerConfig::default();

        let mut alpha = ServerConfig::default();
        alpha.account.alpha_clones = true;

        log_in(&database, "Scarlet", b"hash", &omega).unwrap();
        log_in(&database, "Crimson", b"hash", &alpha).unwrap();

        // Each logs in again with the setting the other way round
        let scarlet = log_in(&database, "Scarlet", b"hash", &alpha).unwrap();
        let crimson = log_in(&database, "Crimson", b"hash", &omega).unwrap();

        assert!(scarlet.account.omega);
        assert!(!crimson.account.omega);
    }

    #[test]
    fn the_first_password_is_the_one_that_counts() {
        let database = new_database();

        let mut config = ServerConfig::default();
        config.account.check_passwords = true;

        log_in(&database, "Scarlet", b"first", &config).unwrap();

        assert_eq!(
            refused(log_in(&database, "Scarlet", b"second", &config)),
            "wrong password for Scarlet"
        );

        assert!(log_in(&database, "Scarlet", b"first", &config).is_ok());
    }

    #[test]
    fn any_password_works_by_default() {
        let database = new_database();
        let config = ServerConfig::default();
        log_in(&database, "Scarlet", b"first", &config).unwrap();

        assert!(log_in(&database, "Scarlet", b"second", &config).is_ok());
    }

    #[test]
    fn unknown_names_are_refused_when_accounts_are_not_made_automatically() {
        let database = new_database();

        let mut config = ServerConfig::default();
        config.account.auto_create_accounts = false;

        assert_eq!(
            refused(log_in(&database, "Scarlet", b"hash", &config)),
            "account Scarlet doesn't exist, and autoCreateAccounts is off in config/server.json"
        );

        assert_eq!(find(&database, "Scarlet").unwrap(), None);
    }
}
