//! The picture of each character, as a JPEG.

use rusqlite::{Connection, OptionalExtension};

/// None if the character's client never sent one.
pub fn find(database: &Connection, character_id: i64) -> rusqlite::Result<Option<Vec<u8>>> {
    let query = "SELECT picture FROM portraits WHERE character_id = ?1";

    database
        .query_row(query, [character_id], |row| row.get(0))
        .optional()
}

/// Replaces the picture the character had before.
pub fn save(database: &Connection, character_id: i64, picture: &[u8]) -> rusqlite::Result<()> {
    let insert = "INSERT OR REPLACE INTO portraits (character_id, picture) VALUES (?1, ?2)";
    database.execute(insert, (character_id, picture))?;

    Ok(())
}
