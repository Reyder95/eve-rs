//! Reading characters from the database.

use rusqlite::{Connection, Row};

/// Each character, along with the type of the ship it's in and its skill points.
const SELECT: &str =
    "SELECT characters.id, characters.name, race_id, bloodline_id, gender, ancestry_id,
        school_id, corporation_id, station_id, ship_id, items.type_id, created_at,
        (SELECT coalesce(sum(points), 0) FROM skills WHERE character_id = characters.id),
        coalesce(left_at, created_at)
    FROM characters LEFT JOIN items ON items.id = ship_id";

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
    /// The ship it's in, which is an item.
    pub ship_id: Option<i64>,
    pub ship_type_id: Option<i64>,
    /// Seconds since 1970.
    pub created_at: i64,
    /// The points in all of its skills together.
    pub skill_points: i64,
    /// When it last left the game, or was created if it never has. In seconds since 1970.
    pub left_at: i64,
}

/// The account's characters, oldest first.
pub fn for_account(database: &Connection, account_id: i64) -> rusqlite::Result<Vec<Character>> {
    let query = format!("{SELECT} WHERE account_id = ?1 ORDER BY characters.id");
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
    let query = format!("{SELECT} WHERE characters.id = ?1");

    match database.query_row(&query, [id], read_character) {
        Ok(character) => Ok(Some(character)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Capital letters don't matter.
pub fn find_by_name(database: &Connection, name: &str) -> rusqlite::Result<Option<Character>> {
    let query = format!("{SELECT} WHERE characters.name = ?1");

    match database.query_row(&query, [name], read_character) {
        Ok(character) => Ok(Some(character)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The ID and name of every character.
pub fn names(database: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut query = database.prepare("SELECT id, name FROM characters")?;
    let mut rows = query.query([])?;
    let mut names = Vec::new();

    while let Some(row) = rows.next()? {
        names.push((row.get(0)?, row.get(1)?));
    }

    Ok(names)
}

/// The character's face, body and clothes, encoded the way the client sent them.
pub fn find_appearance(database: &Connection, id: i64) -> rusqlite::Result<Option<Vec<u8>>> {
    let query = "SELECT appearance FROM characters WHERE id = ?1";

    match database.query_row(query, [id], |row| row.get(0)) {
        Ok(appearance) => Ok(Some(appearance)),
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
        ship_id: row.get(9)?,
        ship_type_id: row.get(10)?,
        created_at: row.get(11)?,
        skill_points: row.get(12)?,
        left_at: row.get(13)?,
    })
}

/// Saves when the character left the game, in seconds since 1970.
pub fn set_left(database: &Connection, id: i64, time: i64) -> rusqlite::Result<()> {
    let query = "UPDATE characters SET left_at = ?2 WHERE id = ?1";
    database.execute(query, (id, time))?;

    Ok(())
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
        assert_eq!(bob.ship_id, Some(1_000_000_000_001));
        assert_eq!(bob.ship_type_id, Some(100));

        assert_eq!(find(&database, id + 1).unwrap(), None);

        assert_eq!(find_by_name(&database, "bob").unwrap(), Some(bob));
        assert_eq!(find_by_name(&database, "Bobby").unwrap(), None);
    }

    #[test]
    fn the_time_a_character_left_is_saved() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let bob = find(&database, id).unwrap().unwrap();

        assert_eq!(bob.left_at, bob.created_at);

        set_left(&database, id, 5000).unwrap();
        assert_eq!(find(&database, id).unwrap().unwrap().left_at, 5000);
    }
}
