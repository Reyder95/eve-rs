//! The ship each character is in, starting with the one they get when they're made.

use rusqlite::Connection;
use static_data::StaticData;

use crate::characters::saved;
use crate::items;

/// The type of the capsule a character is in when they have no ship.
pub const CAPSULE: i64 = 670;

/// Puts a new ship in the station's hangar, with the character in it.
pub fn give(
    database: &Connection,
    character_id: i64,
    ship_type_id: i64,
    station_id: i64,
) -> rusqlite::Result<()> {
    let ship_id = items::create_assembled(
        database,
        ship_type_id,
        character_id,
        station_id,
        items::HANGAR_FLAG,
    )?;

    board(database, character_id, ship_id)
}

/// Puts the character in a ship they already have.
pub fn board(database: &Connection, character_id: i64, ship_id: i64) -> rusqlite::Result<()> {
    let update = "UPDATE characters SET ship_id = ?1 WHERE id = ?2";
    database.execute(update, (ship_id, character_id))?;

    Ok(())
}

/// The name of an item that's a character's ship. None if there's no such item, or nobody by
/// its owner's ID.
pub fn find_name(
    database: &Connection,
    game_data: &StaticData,
    ship_id: i64,
) -> rusqlite::Result<Option<String>> {
    let ship = match items::find(database, ship_id)? {
        Some(ship) => ship,
        None => return Ok(None),
    };

    if let Some(name) = items::find_name(database, ship_id)? {
        return Ok(Some(name));
    }

    match saved::find(database, ship.owner_id)? {
        Some(owner) => Ok(Some(name(&owner.name, ship.type_id, game_data))),
        None => Ok(None),
    }
}

/// What a ship is called until its owner renames it, like "Bob's Reaper".
pub fn name(owner: &str, ship_type_id: i64, game_data: &StaticData) -> String {
    match game_data.types.get(&ship_type_id) {
        Some(ship_type) => format!("{owner}'s {}", ship_type.name),
        None => format!("{owner}'s ship"),
    }
}

/// Gives a ship to every character that was made before there were ships, and returns how many
/// there were.
pub fn give_missing(database: &Connection, game_data: &StaticData) -> rusqlite::Result<usize> {
    let transaction = database.unchecked_transaction()?;
    let mut given = 0;

    for (character_id, race_id, station_id) in without_ship(&transaction)? {
        let ship_type_id = match game_data.races.get(&race_id) {
            Some(race) => race.ship_type_id,
            None => None,
        };

        if let Some(ship_type_id) = ship_type_id {
            give(&transaction, character_id, ship_type_id, station_id)?;
            given += 1;
        }
    }

    transaction.commit()?;
    Ok(given)
}

/// Each one's ID, race and station.
fn without_ship(database: &Connection) -> rusqlite::Result<Vec<(i64, i64, i64)>> {
    let query = "SELECT id, race_id, station_id FROM characters WHERE ship_id IS NULL";
    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;
    let mut characters = Vec::new();

    while let Some(row) = rows.next()? {
        characters.push((row.get(0)?, row.get(1)?, row.get(2)?));
    }

    Ok(characters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    #[test]
    fn a_character_without_a_ship_gets_one() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");

        // The way characters were before there were items
        database
            .execute_batch("UPDATE characters SET ship_id = NULL; DELETE FROM items;")
            .unwrap();

        assert_eq!(give_missing(&database, &game_data()).unwrap(), 1);
        assert_eq!(give_missing(&database, &game_data()).unwrap(), 0);

        let bob = saved::find(&database, id).unwrap().unwrap();
        let ship = items::find(&database, bob.ship_id.unwrap()).unwrap();
        let ship = ship.unwrap();

        assert_eq!(ship.type_id, 100);
        assert_eq!(ship.owner_id, id);
        assert_eq!(ship.location_id, 2000);
        assert_eq!(ship.flag_id, items::HANGAR_FLAG);
    }
}
