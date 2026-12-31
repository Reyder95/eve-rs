//! The notes players write about characters, items and places. Only the character who wrote a
//! note can see it.

use rusqlite::Connection;

/// In characters. The client shortens longer notes to this.
pub const MAX_LENGTH: usize = 5_000;

/// Empty if the character has no note about it.
pub fn find(database: &Connection, character_id: i64, subject_id: i64) -> rusqlite::Result<String> {
    let query = "SELECT note FROM notes WHERE character_id = ?1 AND subject_id = ?2";

    match database.query_row(query, [character_id, subject_id], |row| row.get(0)) {
        Ok(note) => Ok(note),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(String::new()),
        Err(error) => Err(error),
    }
}

/// Replaces the note the character had. An empty one is deleted.
pub fn save(
    database: &Connection,
    character_id: i64,
    subject_id: i64,
    note: &str,
) -> rusqlite::Result<()> {
    if note.is_empty() {
        let delete = "DELETE FROM notes WHERE character_id = ?1 AND subject_id = ?2";
        database.execute(delete, (character_id, subject_id))?;

        return Ok(());
    }

    let insert = "INSERT OR REPLACE INTO notes (character_id, subject_id, note)
        VALUES (?1, ?2, ?3)";

    database.execute(insert, (character_id, subject_id, note))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    #[test]
    fn each_character_has_their_own_notes() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        save(&database, bob, ann, "Owes me a boat").unwrap();
        save(&database, bob, ann, "Paid me back").unwrap();

        assert_eq!(find(&database, bob, ann).unwrap(), "Paid me back");
        assert_eq!(find(&database, bob, bob).unwrap(), "");
        assert_eq!(find(&database, ann, ann).unwrap(), "");
    }

    #[test]
    fn an_empty_note_is_deleted() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        save(&database, bob, 2000, "Good harbour").unwrap();
        save(&database, bob, 2000, "").unwrap();

        let query = "SELECT count(*) FROM notes";
        let count: i64 = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert_eq!(count, 0);
    }
}
