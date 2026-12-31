//! Saved fittings: a type of ship, with the modules and cargo it should have.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::clock;

#[derive(Debug, Clone, PartialEq)]
pub struct Fitting {
    pub name: String,
    pub description: String,
    pub ship_type_id: i64,
    pub items: Vec<FittingItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FittingItem {
    pub type_id: i64,
    /// The slot it goes in, or the cargo hold.
    pub flag_id: i64,
    pub quantity: i64,
}

#[derive(Debug, PartialEq)]
pub struct SavedFitting {
    pub id: i64,
    /// In seconds since 1970.
    pub saved_at: i64,
    pub fitting: Fitting,
}

pub fn for_owner(database: &Connection, owner_id: i64) -> rusqlite::Result<Vec<SavedFitting>> {
    let mut items = items_for_owner(database, owner_id)?;

    let query = "SELECT id, name, description, ship_type_id, saved_at FROM fittings
        WHERE owner_id = ?1 ORDER BY id";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([owner_id])?;
    let mut fittings = Vec::new();

    while let Some(row) = rows.next()? {
        let id = row.get(0)?;

        let fitting = Fitting {
            name: row.get(1)?,
            description: row.get(2)?,
            ship_type_id: row.get(3)?,
            items: items.remove(&id).unwrap_or_default(),
        };

        fittings.push(SavedFitting {
            id,
            saved_at: row.get(4)?,
            fitting,
        });
    }

    Ok(fittings)
}

/// The items of all the owner's fittings, by the fitting's ID.
fn items_for_owner(
    database: &Connection,
    owner_id: i64,
) -> rusqlite::Result<HashMap<i64, Vec<FittingItem>>> {
    let query = "SELECT fitting_id, type_id, flag_id, quantity FROM fitting_items
        JOIN fittings ON fittings.id = fitting_id
        WHERE owner_id = ?1 ORDER BY fitting_items.id";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([owner_id])?;
    let mut items: HashMap<i64, Vec<FittingItem>> = HashMap::new();

    while let Some(row) = rows.next()? {
        let item = FittingItem {
            type_id: row.get(1)?,
            flag_id: row.get(2)?,
            quantity: row.get(3)?,
        };

        items.entry(row.get(0)?).or_default().push(item);
    }

    Ok(items)
}

pub fn count(database: &Connection, owner_id: i64) -> rusqlite::Result<usize> {
    let query = "SELECT count(*) FROM fittings WHERE owner_id = ?1";
    let count: i64 = database.query_row(query, [owner_id], |row| row.get(0))?;

    Ok(count as usize)
}

/// Saves a new fitting, and returns its ID.
pub fn save(database: &Connection, owner_id: i64, fitting: &Fitting) -> rusqlite::Result<i64> {
    let insert = "INSERT INTO fittings (owner_id, name, description, ship_type_id, saved_at)
        VALUES (?1, ?2, ?3, ?4, ?5)";

    let values = (
        owner_id,
        &fitting.name,
        &fitting.description,
        fitting.ship_type_id,
        clock::unix_seconds(),
    );

    database.execute(insert, values)?;

    let id = database.last_insert_rowid();
    save_items(database, id, &fitting.items)?;

    Ok(id)
}

fn save_items(database: &Connection, id: i64, items: &[FittingItem]) -> rusqlite::Result<()> {
    let insert = "INSERT INTO fitting_items (fitting_id, type_id, flag_id, quantity)
        VALUES (?1, ?2, ?3, ?4)";

    for item in items {
        database.execute(insert, (id, item.type_id, item.flag_id, item.quantity))?;
    }

    Ok(())
}

/// Changes a fitting to another one. It keeps its ID. False if the owner doesn't have it.
pub fn replace(
    database: &Connection,
    owner_id: i64,
    id: i64,
    fitting: &Fitting,
) -> rusqlite::Result<bool> {
    let update = "UPDATE fittings
        SET name = ?1, description = ?2, ship_type_id = ?3, saved_at = ?4
        WHERE id = ?5 AND owner_id = ?6";

    let values = (
        &fitting.name,
        &fitting.description,
        fitting.ship_type_id,
        clock::unix_seconds(),
        id,
        owner_id,
    );

    if database.execute(update, values)? == 0 {
        return Ok(false);
    }

    database.execute("DELETE FROM fitting_items WHERE fitting_id = ?1", [id])?;
    save_items(database, id, &fitting.items)?;

    Ok(true)
}

/// False if the owner doesn't have it.
pub fn rename(
    database: &Connection,
    owner_id: i64,
    id: i64,
    name: &str,
    description: &str,
) -> rusqlite::Result<bool> {
    let update = "UPDATE fittings SET name = ?1, description = ?2 WHERE id = ?3 AND owner_id = ?4";
    let renamed = database.execute(update, (name, description, id, owner_id))?;

    Ok(renamed > 0)
}

/// Its items are deleted with it. False if the owner doesn't have it.
pub fn delete(database: &Connection, owner_id: i64, id: i64) -> rusqlite::Result<bool> {
    let delete = "DELETE FROM fittings WHERE id = ?1 AND owner_id = ?2";
    let deleted = database.execute(delete, [id, owner_id])?;

    Ok(deleted > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::database;

    const BOB: i64 = 90_000_001;
    const ANN: i64 = 90_000_002;

    fn fitting(name: &str) -> Fitting {
        let cannon = FittingItem {
            type_id: 110,
            flag_id: 27,
            quantity: 1,
        };

        let rope = FittingItem {
            type_id: 101,
            flag_id: 5,
            quantity: 3,
        };

        Fitting {
            name: name.to_string(),
            description: "For pirates".to_string(),
            ship_type_id: 100,
            items: vec![cannon, rope],
        }
    }

    #[test]
    fn each_owner_has_their_own_fittings() {
        let database = database();
        let first = save(&database, BOB, &fitting("First")).unwrap();
        let second = save(&database, BOB, &fitting("Second")).unwrap();

        let saved = for_owner(&database, BOB).unwrap();

        assert_eq!(saved.len(), 2);
        assert_eq!(count(&database, BOB).unwrap(), 2);
        assert_eq!((saved[0].id, saved[1].id), (first, second));
        assert_eq!(saved[0].fitting, fitting("First"));
        assert_eq!(saved[1].fitting, fitting("Second"));

        assert_eq!(for_owner(&database, ANN).unwrap(), vec![]);
    }

    #[test]
    fn a_fitting_can_be_replaced_and_renamed() {
        let database = database();
        let id = save(&database, BOB, &fitting("First")).unwrap();

        let mut smaller = fitting("Smaller");
        smaller.items.pop();

        assert!(replace(&database, BOB, id, &smaller).unwrap());
        assert_eq!(for_owner(&database, BOB).unwrap()[0].fitting, smaller);

        assert!(rename(&database, BOB, id, "Tiny", "").unwrap());

        let saved = &for_owner(&database, BOB).unwrap()[0];
        assert_eq!(saved.fitting.name, "Tiny");
        assert_eq!(saved.fitting.description, "");
        assert_eq!(saved.fitting.items, smaller.items);
    }

    #[test]
    fn someone_elses_fitting_cannot_be_changed() {
        let database = database();
        let id = save(&database, BOB, &fitting("First")).unwrap();

        assert!(!replace(&database, ANN, id, &fitting("Mine")).unwrap());
        assert!(!rename(&database, ANN, id, "Mine", "").unwrap());
        assert!(!delete(&database, ANN, id).unwrap());

        let saved = for_owner(&database, BOB).unwrap();
        assert_eq!(saved[0].fitting, fitting("First"));
    }

    #[test]
    fn a_deleted_fitting_leaves_nothing_behind() {
        let database = database();
        let id = save(&database, BOB, &fitting("First")).unwrap();

        assert!(delete(&database, BOB, id).unwrap());
        assert_eq!(for_owner(&database, BOB).unwrap(), vec![]);

        let query = "SELECT count(*) FROM fitting_items";
        let items: i64 = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert_eq!(items, 0);
        assert!(save(&database, BOB, &fitting("Second")).unwrap() > id);
    }
}
