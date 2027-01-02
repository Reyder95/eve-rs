//! The channels players create. They're saved, and anyone who knows the name can join.

use rusqlite::{Connection, OptionalExtension};

const PREFIX: &str = "player_";

/// The client's text about having too many channels says this number.
pub const MOST_OWNED: i64 = 10;

/// The client's field for the name doesn't take more characters.
const LONGEST_NAME: usize = 60;

#[derive(Debug, PartialEq)]
pub struct PlayerChannel {
    pub id: i64,
    pub owner_id: i64,
    pub name: String,
}

#[derive(Debug, PartialEq)]
pub enum Created {
    /// With the channel's ID.
    Channel(i64),
    NameTaken,
    TooMany,
}

/// What the client calls the channel, which isn't the name players see.
pub fn channel(id: i64) -> String {
    format!("{PREFIX}{id}")
}

/// None if it's another kind of channel.
pub fn id(channel: &str) -> Option<i64> {
    channel.strip_prefix(PREFIX)?.parse().ok()
}

/// The client takes out formatting tags before it sends a name, so one never has `<` or `>`.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= LONGEST_NAME
        && !name
            .chars()
            .any(|it| it.is_control() || matches!(it, '<' | '>'))
}

pub fn create(database: &Connection, owner_id: i64, name: &str) -> rusqlite::Result<Created> {
    if find_by_name(database, name)?.is_some() {
        return Ok(Created::NameTaken);
    }

    let query = "SELECT count(*) FROM chat_channels WHERE owner_id = ?1";
    let count: i64 = database.query_row(query, [owner_id], |row| row.get(0))?;

    if count >= MOST_OWNED {
        return Ok(Created::TooMany);
    }

    let insert = "INSERT INTO chat_channels (owner_id, name) VALUES (?1, ?2)";
    database.execute(insert, (owner_id, name))?;

    Ok(Created::Channel(database.last_insert_rowid()))
}

pub fn find(database: &Connection, id: i64) -> rusqlite::Result<Option<PlayerChannel>> {
    let query = "SELECT id, owner_id, name FROM chat_channels WHERE id = ?1";
    database.query_row(query, [id], read).optional()
}

pub fn find_by_name(database: &Connection, name: &str) -> rusqlite::Result<Option<PlayerChannel>> {
    let query = "SELECT id, owner_id, name FROM chat_channels WHERE name = ?1";
    database.query_row(query, [name], read).optional()
}

pub fn owned_by(database: &Connection, owner_id: i64) -> rusqlite::Result<Vec<PlayerChannel>> {
    let mut query = database
        .prepare("SELECT id, owner_id, name FROM chat_channels WHERE owner_id = ?1 ORDER BY id")?;

    query.query_map([owner_id], read)?.collect()
}

/// Gives false if the character doesn't own such a channel.
pub fn delete(database: &Connection, id: i64, owner_id: i64) -> rusqlite::Result<bool> {
    let delete = "DELETE FROM chat_channels WHERE id = ?1 AND owner_id = ?2";
    let deleted = database.execute(delete, [id, owner_id])?;

    Ok(deleted > 0)
}

fn read(row: &rusqlite::Row) -> rusqlite::Result<PlayerChannel> {
    Ok(PlayerChannel {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        name: row.get(2)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    #[test]
    fn a_name_is_only_used_once() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        let Created::Channel(id) = create(&database, bob, "Boats").unwrap() else {
            panic!("the channel wasn't created");
        };

        assert_eq!(create(&database, ann, "boats"), Ok(Created::NameTaken));

        let boats = PlayerChannel {
            id,
            owner_id: bob,
            name: "Boats".to_string(),
        };

        let found = find_by_name(&database, "BOATS").unwrap();
        assert_eq!(found.as_ref(), Some(&boats));
        assert_eq!(find(&database, id).unwrap(), Some(boats));
        assert_eq!(owned_by(&database, ann).unwrap(), vec![]);
    }

    #[test]
    fn only_the_owner_can_delete_it() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");
        create(&database, bob, "Boats").unwrap();
        let id = owned_by(&database, bob).unwrap()[0].id;

        assert!(!delete(&database, id, ann).unwrap());
        assert!(delete(&database, id, bob).unwrap());
        assert!(!delete(&database, id, bob).unwrap());

        // The name is free again, but not the ID
        let again = create(&database, ann, "Boats").unwrap();
        assert!(matches!(again, Created::Channel(new) if new > id));
    }

    #[test]
    fn a_character_can_not_own_too_many() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        for number in 0..MOST_OWNED {
            let created = create(&database, bob, &format!("Boats {number}")).unwrap();
            assert!(matches!(created, Created::Channel(_)));
        }

        assert_eq!(create(&database, bob, "More boats"), Ok(Created::TooMany));
    }

    #[test]
    fn names_are_checked() {
        for name in ["Boats", "R&D", "Bob's boats", &"é".repeat(60)] {
            assert!(is_valid_name(name), "{name}");
        }

        for name in ["", " ", " Boats", "<b>Boats", "Bo\nats", &"z".repeat(61)] {
            assert!(!is_valid_name(name), "{name}");
        }
    }

    #[test]
    fn channels_have_an_id() {
        assert_eq!(id(&channel(7)), Some(7));
        assert_eq!(id("player_x"), None);
        assert_eq!(id("corp_7"), None);
    }
}
