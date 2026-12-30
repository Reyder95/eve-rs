//! Reading characters from the database.

use rusqlite::{Connection, Row};

const COLUMNS: &str = "id, name, race_id, bloodline_id, gender, ancestry_id, school_id,
    corporation_id, station_id, created_at";

/// A character without its appearance and portrait, which are large and rarely needed.
#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    pub id: i64,
    pub name: String,
    pub race_id: i64,
    pub bloodline_id: i64,
    pub gender: i64,
    pub ancestry_id: i64,
    pub school_id: i64,
    pub corporation_id: i64,
    pub station_id: i64,
    /// Seconds since 1970.
    pub created_at: i64,
}

/// The account's characters, oldest first.
pub fn for_account(database: &Connection, account_id: i64) -> rusqlite::Result<Vec<Character>> {
    let query = format!("SELECT {COLUMNS} FROM characters WHERE account_id = ?1 ORDER BY id");
    let mut query = database.prepare(&query)?;
    let mut rows = query.query([account_id])?;
    let mut characters = Vec::new();

    while let Some(row) = rows.next()? {
        let character = read_character(row)?;
        characters.push(character);
    }

    Ok(characters)
}

pub fn find(database: &Connection, id: i64) -> rusqlite::Result<Option<Character>> {
    let query = format!("SELECT {COLUMNS} FROM characters WHERE id = ?1");

    match database.query_row(&query, [id], read_character) {
        Ok(character) => Ok(Some(character)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_character(row: &Row) -> rusqlite::Result<Character> {
    Ok(Character {
        id: row.get(0)?,
        name: row.get(1)?,
        race_id: row.get(2)?,
        bloodline_id: row.get(3)?,
        gender: row.get(4)?,
        ancestry_id: row.get(5)?,
        school_id: row.get(6)?,
        corporation_id: row.get(7)?,
        station_id: row.get(8)?,
        created_at: row.get(9)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    #[test]
    fn each_account_has_its_own_characters() {
        let database = database();
        let other = accounts::create(&database, "Crimson", b"hash", true).unwrap();

        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, other.id, "Ann");
        let cat = create_character(&database, ACCOUNT_ID, "Cat");

        let mut ids = Vec::new();

        for character in for_account(&database, ACCOUNT_ID).unwrap() {
            ids.push(character.id);
        }

        assert_eq!(ids, vec![bob, cat]);
        assert_eq!(for_account(&database, other.id).unwrap()[0].id, ann);
    }

    #[test]
    fn a_character_is_found_by_its_id() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let bob = find(&database, id).unwrap().unwrap();

        assert_eq!(bob.name, "Bob");
        assert_eq!(bob.race_id, 2);
        assert_eq!(bob.bloodline_id, 14);
        assert_eq!(bob.gender, 0);
        assert_eq!(bob.ancestry_id, 64);
        assert_eq!(bob.school_id, 30);
        assert_eq!(bob.corporation_id, 5);
        assert_eq!(bob.station_id, 2000);

        assert_eq!(find(&database, id + 1).unwrap(), None);
    }
}
