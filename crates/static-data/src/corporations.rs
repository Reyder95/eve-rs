//! The corporations that aren't run by players.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::StaticData;

/// The headquarters don't have to exist: two of the corporations have a station that's missing
/// from the SDE.
pub const TABLES: &str = "
    CREATE TABLE corporations (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        faction_id INTEGER,
        headquarters_id INTEGER
    );";

#[derive(Debug, Clone, PartialEq)]
pub struct Corporation {
    pub id: i64,
    pub name: String,
    /// The empire or pirate faction it belongs to.
    pub faction_id: Option<i64>,
    /// The station it's run from.
    pub headquarters_id: Option<i64>,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO corporations (id, name, faction_id, headquarters_id)
        VALUES (?1, ?2, ?3, ?4)",
    )?;

    for corporation in data.corporations.values() {
        insert.execute((
            corporation.id,
            &corporation.name,
            corporation.faction_id,
            corporation.headquarters_id,
        ))?;
    }

    Ok(())
}

pub fn read(database: &Connection) -> rusqlite::Result<HashMap<i64, Corporation>> {
    let mut query =
        database.prepare("SELECT id, name, faction_id, headquarters_id FROM corporations")?;

    let mut rows = query.query([])?;
    let mut corporations = HashMap::new();

    while let Some(row) = rows.next()? {
        let corporation = Corporation {
            id: row.get(0)?,
            name: row.get(1)?,
            faction_id: row.get(2)?,
            headquarters_id: row.get(3)?,
        };

        corporations.insert(corporation.id, corporation);
    }

    Ok(corporations)
}
