//! The text players write about their characters.

use rusqlite::Connection;

/// In characters. The client allows 2,500, but formatting tags such as `<b>` can add more.
pub const MAX_LENGTH: usize = 10_000;

/// Empty until the player writes one.
pub fn find(database: &Connection, character_id: i64) -> rusqlite::Result<String> {
    let query = "SELECT biography FROM characters WHERE id = ?1";
    database.query_row(query, [character_id], |row| row.get(0))
}

pub fn save(database: &Connection, character_id: i64, biography: &str) -> rusqlite::Result<()> {
    let update = "UPDATE characters SET biography = ?1 WHERE id = ?2";
    database.execute(update, (biography, character_id))?;

    Ok(())
}
