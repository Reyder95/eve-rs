//! The stats of each type, such as a ship's shield and speed. EVE calls these attributes.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Connection;

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE type_attributes (
        type_id INTEGER NOT NULL REFERENCES types (id),
        attribute_id INTEGER NOT NULL,
        value REAL NOT NULL,
        PRIMARY KEY (type_id, attribute_id)
    ) WITHOUT ROWID;";

/// One type's stats, by attribute ID. They're in order, so answers are the same every time.
pub type Attributes = BTreeMap<i64, f64>;

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO type_attributes (type_id, attribute_id, value) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    for (type_id, attributes) in &data.attributes {
        for (attribute_id, value) in attributes {
            insert.execute((type_id, attribute_id, value))?;
        }
    }

    Ok(())
}

pub fn read(database: &Connection) -> rusqlite::Result<HashMap<i64, Attributes>> {
    let mut query = database.prepare("SELECT type_id, attribute_id, value FROM type_attributes")?;
    let mut rows = query.query([])?;
    let mut attributes: HashMap<i64, Attributes> = HashMap::new();

    while let Some(row) = rows.next()? {
        let type_id = row.get(0)?;
        let attribute_id = row.get(1)?;
        let value = row.get(2)?;

        attributes
            .entry(type_id)
            .or_default()
            .insert(attribute_id, value);
    }

    Ok(attributes)
}
