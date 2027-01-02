//! What each character keeps in the Notepad. Only the character who wrote it can see it.

use rusqlite::{Connection, OptionalExtension};

/// How many entries a character can have.
pub const MAX_ENTRIES: i64 = 1_000;

#[derive(Debug, PartialEq)]
pub struct Entry {
    pub label: String,
    pub text: String,
}

/// The ID and label of everything the character has, oldest first. The client puts a long folder
/// list back together in this order.
pub fn labels(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut query =
        database.prepare("SELECT id, label FROM notepad WHERE character_id = ?1 ORDER BY id")?;

    query
        .query_map([character_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

pub fn find(database: &Connection, character_id: i64, id: i64) -> rusqlite::Result<Option<Entry>> {
    let query = "SELECT label, text FROM notepad WHERE id = ?1 AND character_id = ?2";

    database
        .query_row(query, [id, character_id], |row| {
            Ok(Entry {
                label: row.get(0)?,
                text: row.get(1)?,
            })
        })
        .optional()
}

/// The new entry's ID. None if the character already has the most entries allowed.
pub fn add(
    database: &Connection,
    character_id: i64,
    label: &str,
    text: &str,
) -> rusqlite::Result<Option<i64>> {
    let query = "SELECT count(*) FROM notepad WHERE character_id = ?1";
    let count: i64 = database.query_row(query, [character_id], |row| row.get(0))?;

    if count >= MAX_ENTRIES {
        return Ok(None);
    }

    let insert = "INSERT INTO notepad (character_id, label, text) VALUES (?1, ?2, ?3)";
    database.execute(insert, (character_id, label, text))?;

    Ok(Some(database.last_insert_rowid()))
}

/// Without a text, only the label changes. False if the character has no such entry.
pub fn edit(
    database: &Connection,
    character_id: i64,
    id: i64,
    label: &str,
    text: Option<&str>,
) -> rusqlite::Result<bool> {
    let update = "UPDATE notepad SET label = ?1, text = coalesce(?2, text)
        WHERE id = ?3 AND character_id = ?4";

    let changed = database.execute(update, (label, text, id, character_id))?;
    Ok(changed > 0)
}

pub fn remove(database: &Connection, character_id: i64, id: i64) -> rusqlite::Result<()> {
    let delete = "DELETE FROM notepad WHERE id = ?1 AND character_id = ?2";
    database.execute(delete, [id, character_id])?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    #[test]
    fn nobody_can_reach_the_notes_of_others() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        let id = add(&database, bob, "N:Boats", "Dinghy").unwrap().unwrap();

        assert_eq!(labels(&database, ann).unwrap(), vec![]);
        assert_eq!(find(&database, ann, id).unwrap(), None);
        assert!(!edit(&database, ann, id, "N:Mine", None).unwrap());
        remove(&database, ann, id).unwrap();

        let boats = Entry {
            label: "N:Boats".to_string(),
            text: "Dinghy".to_string(),
        };

        assert_eq!(find(&database, bob, id).unwrap(), Some(boats));
    }

    #[test]
    fn an_id_is_not_used_again() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        let first = add(&database, bob, "N:Boats", "").unwrap().unwrap();
        remove(&database, bob, first).unwrap();
        let second = add(&database, bob, "N:Ropes", "").unwrap().unwrap();

        assert_ne!(first, second);

        let left = vec![(second, "N:Ropes".to_string())];
        assert_eq!(labels(&database, bob).unwrap(), left);
    }

    #[test]
    fn there_is_a_limit_for_each_character() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        for _ in 0..MAX_ENTRIES {
            assert!(add(&database, bob, "N:Boats", "").unwrap().is_some());
        }

        assert_eq!(add(&database, bob, "N:Boats", "").unwrap(), None);
        assert!(add(&database, ann, "N:Boats", "").unwrap().is_some());
    }
}
