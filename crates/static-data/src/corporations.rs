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
        ticker TEXT NOT NULL,
        faction_id INTEGER,
        headquarters_id INTEGER,
        ceo_id INTEGER,
        shares INTEGER NOT NULL,
        tax_rate REAL NOT NULL,
        closed INTEGER NOT NULL
    );";

#[derive(Debug, Clone, PartialEq)]
pub struct Corporation {
    pub id: i64,
    pub name: String,
    /// The short name shown in brackets.
    pub ticker: String,
    /// The empire or pirate faction it belongs to.
    pub faction_id: Option<i64>,
    /// The station it's run from.
    pub headquarters_id: Option<i64>,
    pub ceo_id: Option<i64>,
    pub shares: i64,
    /// The part of its members' income it takes. 0.1 is 10%.
    pub tax_rate: f64,
    pub closed: bool,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO corporations
            (id, name, ticker, faction_id, headquarters_id, ceo_id, shares, tax_rate, closed)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;

    for corporation in data.corporations.values() {
        insert.execute((
            corporation.id,
            &corporation.name,
            &corporation.ticker,
            corporation.faction_id,
            corporation.headquarters_id,
            corporation.ceo_id,
            corporation.shares,
            corporation.tax_rate,
            corporation.closed,
        ))?;
    }

    Ok(())
}

pub fn read(database: &Connection) -> rusqlite::Result<HashMap<i64, Corporation>> {
    let mut query = database.prepare(
        "SELECT id, name, ticker, faction_id, headquarters_id, ceo_id, shares, tax_rate, closed
        FROM corporations",
    )?;

    let mut rows = query.query([])?;
    let mut corporations = HashMap::new();

    while let Some(row) = rows.next()? {
        let corporation = Corporation {
            id: row.get(0)?,
            name: row.get(1)?,
            ticker: row.get(2)?,
            faction_id: row.get(3)?,
            headquarters_id: row.get(4)?,
            ceo_id: row.get(5)?,
            shares: row.get(6)?,
            tax_rate: row.get(7)?,
            closed: row.get(8)?,
        };

        corporations.insert(corporation.id, corporation);
    }

    Ok(corporations)
}
