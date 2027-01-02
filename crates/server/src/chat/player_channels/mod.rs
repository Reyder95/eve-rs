//! The channels players create. They're saved, and anyone who knows the name can join, unless the
//! owner closes the channel or sets a password.

pub mod password;
pub mod rights;

use rusqlite::{Connection, OptionalExtension};

const PREFIX: &str = "player_";

/// The client's text about having too many channels says this number.
pub const MOST_OWNED: i64 = 10;

/// The client's field for the name doesn't take more characters.
const LONGEST_NAME: usize = 60;

const SELECT: &str = "SELECT id, owner_id, name, message, access, password FROM chat_channels";

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerChannel {
    pub id: i64,
    /// Who created it. This character always stays an owner.
    pub owner_id: i64,
    pub name: String,
    /// The message of the day. It can have formatting tags.
    pub message: String,
    pub access: Access,
    /// A salted hash. None lets everyone in without one.
    pub password: Option<Vec<u8>>,
}

/// What players without any rights in the channel can do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Access {
    Open,
    /// They can join, but not speak.
    Moderated,
    /// They can't join.
    MembersOnly,
}

impl Access {
    fn name(self) -> &'static str {
        match self {
            Access::Open => "open",
            Access::Moderated => "moderated",
            Access::MembersOnly => "members",
        }
    }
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
    let query = format!("{SELECT} WHERE id = ?1");
    database.query_row(&query, [id], read).optional()
}

pub fn find_by_name(database: &Connection, name: &str) -> rusqlite::Result<Option<PlayerChannel>> {
    let query = format!("{SELECT} WHERE name = ?1");
    database.query_row(&query, [name], read).optional()
}

/// The ones the character created, and the ones another owner made it an owner of.
pub fn owned_by(database: &Connection, owner_id: i64) -> rusqlite::Result<Vec<PlayerChannel>> {
    let query = format!(
        "{SELECT} WHERE owner_id = ?1 OR id IN (
            SELECT channel_id FROM chat_channel_rights WHERE subject_id = ?1 AND rights = 'owner'
        ) ORDER BY id"
    );

    database
        .prepare(&query)?
        .query_map([owner_id], read)?
        .collect()
}

/// Saves everything an owner can change.
pub fn save(database: &Connection, channel: &PlayerChannel) -> rusqlite::Result<()> {
    let update = "UPDATE chat_channels SET name = ?1, message = ?2, access = ?3, password = ?4
        WHERE id = ?5";

    database.execute(
        update,
        (
            &channel.name,
            &channel.message,
            channel.access.name(),
            &channel.password,
            channel.id,
        ),
    )?;

    Ok(())
}

pub fn delete(database: &Connection, id: i64) -> rusqlite::Result<()> {
    database.execute("DELETE FROM chat_channels WHERE id = ?1", [id])?;
    Ok(())
}

fn read(row: &rusqlite::Row) -> rusqlite::Result<PlayerChannel> {
    let access: String = row.get(4)?;

    let access = match access.as_str() {
        "open" => Access::Open,
        "moderated" => Access::Moderated,
        _ => Access::MembersOnly,
    };

    Ok(PlayerChannel {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        name: row.get(2)?,
        message: row.get(3)?,
        access,
        password: row.get(5)?,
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
            message: String::new(),
            access: Access::Open,
            password: None,
        };

        let found = find_by_name(&database, "BOATS").unwrap();
        assert_eq!(found.as_ref(), Some(&boats));
        assert_eq!(find(&database, id).unwrap(), Some(boats));
        assert_eq!(owned_by(&database, ann).unwrap(), vec![]);
    }

    #[test]
    fn changes_are_saved_and_a_deleted_channel_is_gone() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");
        create(&database, bob, "Boats").unwrap();

        let mut boats = owned_by(&database, bob).unwrap().remove(0);
        boats.name = "Ships".to_string();
        boats.message = "Ahoy".to_string();
        boats.access = Access::MembersOnly;
        boats.password = Some(vec![1, 2]);
        save(&database, &boats).unwrap();

        // Ann is an owner too, and then the channel is in her list
        rights::set(&database, boats.id, ann, rights::Rights::Owner).unwrap();
        assert_eq!(owned_by(&database, ann).unwrap(), vec![boats.clone()]);

        delete(&database, boats.id).unwrap();
        assert_eq!(find(&database, boats.id).unwrap(), None);
        assert_eq!(rights::find(&database, boats.id, ann).unwrap(), None);

        // The name is free again, but not the ID
        let again = create(&database, ann, "Ships").unwrap();
        assert!(matches!(again, Created::Channel(new) if new > boats.id));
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
