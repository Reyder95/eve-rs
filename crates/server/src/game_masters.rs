//! Makes an account a GM or a normal player again, for `--make-gm` and `--remove-gm`. It works
//! while the server is running, and changes the account's next login.

use rusqlite::Connection;

use crate::accounts::{self, Account};

pub fn add(database: &Connection, name: &str) -> Result<(), String> {
    let account = find(database, name)?;

    if let Err(error) = accounts::set_gm(database, account.id, true) {
        return Err(error.to_string());
    }

    println!("{} is a GM from the next login", account.name);
    Ok(())
}

pub fn remove(database: &Connection, name: &str) -> Result<(), String> {
    let account = find(database, name)?;

    if let Err(error) = accounts::set_gm(database, account.id, false) {
        return Err(error.to_string());
    }

    println!("{} isn't a GM from the next login", account.name);
    Ok(())
}

fn find(database: &Connection, name: &str) -> Result<Account, String> {
    match accounts::find(database, name.trim()) {
        Ok(Some(account)) => Ok(account),
        Ok(None) => Err(format!("the account {name} doesn't exist")),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::database;

    fn is_gm(database: &Connection) -> bool {
        accounts::find(database, "Scarlet").unwrap().unwrap().gm
    }

    #[test]
    fn accounts_are_only_gms_when_they_are_made_one() {
        let database = database();
        assert!(!is_gm(&database));

        add(&database, "scarlet").unwrap();
        assert!(is_gm(&database));

        remove(&database, "Scarlet").unwrap();
        assert!(!is_gm(&database));
    }

    #[test]
    fn unknown_accounts_are_reported() {
        let expected = Err("the account Ruby doesn't exist".to_string());

        assert_eq!(add(&database(), "Ruby"), expected);
        assert_eq!(remove(&database(), "Ruby"), expected);
    }
}
