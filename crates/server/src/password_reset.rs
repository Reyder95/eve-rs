//! Gives an account a new password, for `--reset-password`. It works while the server is running,
//! since the server reads the account from the database at every login.

use rusqlite::Connection;

use crate::accounts::{self, Account};

/// Asks for the new password in the terminal, then saves it.
pub fn run(database: &mut Connection, name: &str) -> Result<(), String> {
    let account = match accounts::find(database, name.trim()) {
        Ok(Some(account)) => account,
        Ok(None) => return Err(format!("the account {name} doesn't exist")),
        Err(error) => return Err(error.to_string()),
    };

    let password = ask(&format!("New password for {}: ", account.name))?;

    if password.is_empty() {
        return Err("no password was entered".to_string());
    }

    if ask("Repeat the password: ")? != password {
        return Err("the passwords don't match".to_string());
    }

    if let Err(error) = save(database, &account, &password) {
        return Err(error.to_string());
    }

    println!("The password for {} was changed", account.name);
    println!("Launchers signed in to it have been signed out");
    Ok(())
}

/// What's typed isn't shown.
fn ask(question: &str) -> Result<String, String> {
    match rpassword::prompt_password(question) {
        Ok(password) => Ok(password),
        Err(error) => Err(format!("couldn't read the password: {error}")),
    }
}

/// Launchers sign in with a key instead of the password, so the account's keys are removed too.
fn save(database: &mut Connection, account: &Account, password: &str) -> rusqlite::Result<()> {
    let hash = password::hash(&account.name, password);
    let changes = database.transaction()?;

    let update = "UPDATE accounts SET password_hash = ?1 WHERE id = ?2";
    changes.execute(update, (hash, account.id))?;
    changes.execute("DELETE FROM sign_ins WHERE account_id = ?1", [account.id])?;

    changes.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::ServerConfig;

    use crate::launcher::sign_ins;
    use crate::services::tests::database;

    #[test]
    fn only_the_new_password_works_after_a_reset() {
        let mut database = database();

        let config = ServerConfig {
            check_passwords: true,
            ..ServerConfig::default()
        };

        let old = password::hash("Scarlet", "old");
        let new = password::hash("Scarlet", "new");
        let scarlet = accounts::find(&database, "scarlet").unwrap().unwrap();
        save(&mut database, &scarlet, "old").unwrap();

        let crimson = accounts::create(&database, "Crimson", &old, true).unwrap();
        let scarlets_key = sign_ins::create(&database, scarlet.id).unwrap();
        let crimsons_key = sign_ins::create(&database, crimson.id).unwrap();

        save(&mut database, &scarlet, "new").unwrap();

        assert!(accounts::log_in(&database, "Scarlet", &new, &config).is_ok());
        assert!(accounts::log_in(&database, "Scarlet", &old, &config).is_err());

        let account = sign_ins::account(&database, &scarlets_key).unwrap();
        assert_eq!(account, None);

        // Other accounts don't change
        let account = sign_ins::account(&database, &crimsons_key).unwrap();
        assert_eq!(account, Some(crimson));
    }

    #[test]
    fn an_account_that_does_not_exist_is_an_error() {
        let mut database = database();
        let error = run(&mut database, "Violet").unwrap_err();

        assert_eq!(error, "the account Violet doesn't exist");
    }
}
