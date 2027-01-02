//! The ID launchers recognise this server by, since its address can change.

use rusqlite::Connection;

use crate::random;

const ID_BYTES: usize = 16;

/// The server's ID, made the first time it's asked for.
pub fn load(database: &Connection) -> Result<String, String> {
    match find(database) {
        Ok(Some(id)) => return Ok(id),
        Ok(None) => {}
        Err(error) => return Err(error.to_string()),
    }

    let id = random::hex(ID_BYTES)?;

    match database.execute("INSERT INTO server (id) VALUES (?1)", [&id]) {
        Ok(_) => Ok(id),
        Err(error) => Err(error.to_string()),
    }
}

fn find(database: &Connection) -> rusqlite::Result<Option<String>> {
    match database.query_row("SELECT id FROM server", [], |row| row.get(0)) {
        Ok(id) => Ok(Some(id)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::database;

    #[test]
    fn a_server_keeps_its_id() {
        let database = database();
        let id = load(&database).unwrap();

        assert_eq!(id.len(), 32);
        assert_eq!(load(&database).unwrap(), id);
    }
}
