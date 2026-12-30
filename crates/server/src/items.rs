//! Items: everything that's owned and is somewhere, such as ships and what's inside them.

use rusqlite::{Connection, Row};

/// The flag of what's in a station's hangar.
pub const HANGAR_FLAG: i64 = 4;

/// The flag of the character flying a ship.
pub const PILOT_FLAG: i64 = 57;

const COLUMNS: &str = "id, type_id, owner_id, location_id, flag_id, quantity, assembled";

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: i64,
    pub type_id: i64,
    pub owner_id: i64,
    /// The station, character or other item it's in.
    pub location_id: i64,
    /// Which place in there, such as the hangar or a module slot.
    pub flag_id: i64,
    pub quantity: i64,
    /// In use, like a ship that can be flown. Assembled items don't stack.
    pub assembled: bool,
}

/// Saves one new assembled item, and returns its ID.
pub fn create_assembled(
    database: &Connection,
    type_id: i64,
    owner_id: i64,
    location_id: i64,
    flag_id: i64,
) -> rusqlite::Result<i64> {
    let insert = "INSERT INTO items (type_id, owner_id, location_id, flag_id, quantity, assembled)
        VALUES (?1, ?2, ?3, ?4, 1, 1)";

    database.execute(insert, (type_id, owner_id, location_id, flag_id))?;

    Ok(database.last_insert_rowid())
}

pub fn find(database: &Connection, id: i64) -> rusqlite::Result<Option<Item>> {
    let query = format!("SELECT {COLUMNS} FROM items WHERE id = ?1");

    match database.query_row(&query, [id], read_item) {
        Ok(item) => Ok(Some(item)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// What this owner has in one place. Others can have items there too, like in a station.
pub fn in_location(
    database: &Connection,
    location_id: i64,
    owner_id: i64,
) -> rusqlite::Result<Vec<Item>> {
    let query =
        format!("SELECT {COLUMNS} FROM items WHERE location_id = ?1 AND owner_id = ?2 ORDER BY id");

    let mut query = database.prepare(&query)?;
    let mut rows = query.query([location_id, owner_id])?;
    let mut items = Vec::new();

    while let Some(row) = rows.next()? {
        let item = read_item(row)?;
        items.push(item);
    }

    Ok(items)
}

fn read_item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        type_id: row.get(1)?,
        owner_id: row.get(2)?,
        location_id: row.get(3)?,
        flag_id: row.get(4)?,
        quantity: row.get(5)?,
        assembled: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::database;

    #[test]
    fn an_item_is_saved() {
        let database = database();
        let id = create_assembled(&database, 100, 1, 2000, HANGAR_FLAG).unwrap();

        let expected = Item {
            id: 1_000_000_000_001,
            type_id: 100,
            owner_id: 1,
            location_id: 2000,
            flag_id: 4,
            quantity: 1,
            assembled: true,
        };

        assert_eq!(find(&database, id).unwrap(), Some(expected));
        assert_eq!(find(&database, id + 1).unwrap(), None);
    }

    #[test]
    fn owners_only_see_their_own_items() {
        let database = database();
        let mine = create_assembled(&database, 100, 1, 2000, HANGAR_FLAG).unwrap();

        create_assembled(&database, 100, 2, 2000, HANGAR_FLAG).unwrap();
        create_assembled(&database, 100, 1, 2001, HANGAR_FLAG).unwrap();

        let items = in_location(&database, 2000, 1).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, mine);
    }
}
