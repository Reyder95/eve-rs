//! Items: everything that's owned and is somewhere, such as ships and what's inside them.

use rusqlite::{Connection, Row};

/// The flag of what's in a station's hangar.
pub const HANGAR_FLAG: i64 = 4;

/// The flag of what's in a ship's cargo hold.
pub const CARGO_FLAG: i64 = 5;

/// The flag of what's in a container.
pub const CONTAINER_FLAG: i64 = 0;

/// The flag of what's in an audit log container, where items can also be locked.
pub const UNLOCKED_FLAG: i64 = 64;

/// The flag of the character flying a ship.
pub const PILOT_FLAG: i64 = 57;

/// The most in one stack, which is the largest quantity the client can read.
pub const LARGEST_STACK: i64 = i32::MAX as i64;

/// The client removes an item that's moved here.
pub const TRASH_LOCATION: i64 = 6;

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

/// An item that was moved or assembled, or whose quantity changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// None for a new item.
    pub before: Option<Item>,
    pub after: Item,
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

/// Saves a new stack of packaged items.
pub fn create_stack(
    database: &Connection,
    type_id: i64,
    owner_id: i64,
    location_id: i64,
    flag_id: i64,
    quantity: i64,
) -> rusqlite::Result<Item> {
    let insert = "INSERT INTO items (type_id, owner_id, location_id, flag_id, quantity, assembled)
        VALUES (?1, ?2, ?3, ?4, ?5, 0)";

    database.execute(insert, (type_id, owner_id, location_id, flag_id, quantity))?;

    Ok(Item {
        id: database.last_insert_rowid(),
        type_id,
        owner_id,
        location_id,
        flag_id,
        quantity,
        assembled: false,
    })
}

/// Moves a whole item. It keeps its ID. A module goes offline.
pub fn change_location(
    database: &Connection,
    item: &Item,
    location_id: i64,
    flag_id: i64,
) -> rusqlite::Result<Change> {
    let update = "UPDATE items SET location_id = ?1, flag_id = ?2, online = 0 WHERE id = ?3";
    database.execute(update, (location_id, flag_id, item.id))?;

    Ok(Change {
        before: Some(item.clone()),
        after: Item {
            location_id,
            flag_id,
            ..item.clone()
        },
    })
}

pub fn change_quantity(
    database: &Connection,
    item: &Item,
    quantity: i64,
) -> rusqlite::Result<Change> {
    let update = "UPDATE items SET quantity = ?1 WHERE id = ?2";
    database.execute(update, (quantity, item.id))?;

    Ok(Change {
        before: Some(item.clone()),
        after: Item {
            quantity,
            ..item.clone()
        },
    })
}

/// Assembles a packaged item. It keeps its ID. The item must not be a stack of more than one.
pub fn assemble(database: &Connection, item: &Item) -> rusqlite::Result<Change> {
    database.execute("UPDATE items SET assembled = 1 WHERE id = ?1", [item.id])?;

    Ok(Change {
        before: Some(item.clone()),
        after: Item {
            assembled: true,
            ..item.clone()
        },
    })
}

/// Assembles one packaged item where it is, and returns its ID. One that comes off a stack is a new
/// item.
pub fn assemble_one(
    database: &Connection,
    item: &Item,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<i64> {
    if item.quantity == 1 {
        record(changes, assemble(database, item)?);
        return Ok(item.id);
    }

    let rest = change_quantity(database, item, item.quantity - 1)?;

    let part = create_stack(
        database,
        item.type_id,
        item.owner_id,
        item.location_id,
        item.flag_id,
        1,
    )?;

    let assembled = assemble(database, &part)?;

    record(changes, rest);

    changes.push(Change {
        before: None,
        after: assembled.after,
    });

    Ok(part.id)
}

/// Puts a module online or offline.
pub fn set_online(database: &Connection, id: i64, online: bool) -> rusqlite::Result<()> {
    database.execute("UPDATE items SET online = ?1 WHERE id = ?2", (online, id))?;
    Ok(())
}

/// The IDs of the modules that are online in one place.
pub fn online_in(database: &Connection, location_id: i64) -> rusqlite::Result<Vec<i64>> {
    let query = "SELECT id FROM items WHERE location_id = ?1 AND online = 1 ORDER BY id";
    let mut query = database.prepare(query)?;
    let mut rows = query.query([location_id])?;
    let mut ids = Vec::new();

    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
    }

    Ok(ids)
}

/// Saves the name a player gave an item.
pub fn rename(database: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    database.execute("UPDATE items SET name = ?1 WHERE id = ?2", (name, id))?;
    Ok(())
}

/// The name a player gave the item. None if it was never renamed or doesn't exist.
pub fn find_name(database: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let query = "SELECT name FROM items WHERE id = ?1";

    match database.query_row(query, [id], |row| row.get(0)) {
        Ok(name) => Ok(name),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Packages an assembled item. It keeps its ID, but not the name a player gave it.
pub fn repackage(database: &Connection, item: &Item) -> rusqlite::Result<Change> {
    let update = "UPDATE items SET assembled = 0, name = NULL WHERE id = ?1";
    database.execute(update, [item.id])?;

    Ok(Change {
        before: Some(item.clone()),
        after: Item {
            assembled: false,
            ..item.clone()
        },
    })
}

/// Deletes the item. In the change it's in the trash, which is how the client learns that it's
/// gone.
pub fn remove(database: &Connection, item: &Item) -> rusqlite::Result<Change> {
    database.execute("DELETE FROM items WHERE id = ?1", [item.id])?;

    Ok(Change {
        before: Some(item.clone()),
        after: Item {
            location_id: TRASH_LOCATION,
            ..item.clone()
        },
    })
}

/// Adds to the changes made so far. An item that's already in there keeps only what it was at
/// first and what it is now.
pub fn record(changes: &mut Vec<Change>, change: Change) {
    for earlier in changes.iter_mut() {
        if earlier.after.id == change.after.id {
            earlier.after = change.after;
            return;
        }
    }

    changes.push(change);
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

/// Everything this owner has, wherever it is.
pub fn owned_by(database: &Connection, owner_id: i64) -> rusqlite::Result<Vec<Item>> {
    let query = format!("SELECT {COLUMNS} FROM items WHERE owner_id = ?1 ORDER BY id");
    let mut query = database.prepare(&query)?;

    query.query_map([owner_id], read_item)?.collect()
}

/// This owner's items of one type, in one place with one flag.
pub fn of_type(
    database: &Connection,
    type_id: i64,
    owner_id: i64,
    location_id: i64,
    flag_id: i64,
) -> rusqlite::Result<Vec<Item>> {
    let query = format!(
        "SELECT {COLUMNS} FROM items
        WHERE location_id = ?1 AND owner_id = ?2 AND flag_id = ?3 AND type_id = ?4 ORDER BY id"
    );

    let mut query = database.prepare(&query)?;
    let mut rows = query.query([location_id, owner_id, flag_id, type_id])?;
    let mut items = Vec::new();

    while let Some(row) = rows.next()? {
        let item = read_item(row)?;
        items.push(item);
    }

    Ok(items)
}

/// How many of each type this owner has in all places together: (type, quantity).
pub fn totals(database: &Connection, owner_id: i64) -> rusqlite::Result<Vec<(i64, i64)>> {
    let query = "SELECT type_id, sum(quantity) FROM items WHERE owner_id = ?1 GROUP BY type_id";
    let mut query = database.prepare(query)?;
    let mut rows = query.query([owner_id])?;
    let mut totals = Vec::new();

    while let Some(row) = rows.next()? {
        totals.push((row.get(0)?, row.get(1)?));
    }

    Ok(totals)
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
    fn changes_are_saved() {
        let database = database();
        let stack = create_stack(&database, 101, 1, 2000, HANGAR_FLAG, 50).unwrap();

        assert_eq!(find(&database, stack.id).unwrap(), Some(stack.clone()));

        let moved = change_location(&database, &stack, 7, CARGO_FLAG).unwrap();

        assert_eq!(moved.before, Some(stack.clone()));
        assert_eq!(moved.after.location_id, 7);
        assert_eq!(moved.after.flag_id, CARGO_FLAG);
        assert_eq!(
            find(&database, stack.id).unwrap(),
            Some(moved.after.clone())
        );

        let smaller = change_quantity(&database, &moved.after, 20).unwrap();

        assert_eq!(smaller.after.quantity, 20);
        assert_eq!(find(&database, stack.id).unwrap(), Some(smaller.after));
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
