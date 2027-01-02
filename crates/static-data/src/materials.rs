//! What items are made of, which is what reprocessing them gives back.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE type_materials (
        type_id INTEGER NOT NULL REFERENCES types (id),
        material_id INTEGER NOT NULL REFERENCES types (id),
        quantity INTEGER NOT NULL,
        PRIMARY KEY (type_id, material_id)
    ) WITHOUT ROWID;";

/// One of the types something is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub type_id: i64,
    /// How many are in one portion of it.
    pub quantity: i64,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO type_materials (type_id, material_id, quantity) VALUES (?1, ?2, ?3)",
    )?;

    for (type_id, materials) in &data.materials {
        for material in materials {
            insert.execute((type_id, material.type_id, material.quantity))?;
        }
    }

    Ok(())
}

pub fn read(database: &Connection) -> rusqlite::Result<HashMap<i64, Vec<Material>>> {
    let mut query = database.prepare(
        "SELECT type_id, material_id, quantity FROM type_materials ORDER BY type_id, material_id",
    )?;

    let mut rows = query.query([])?;
    let mut materials: HashMap<i64, Vec<Material>> = HashMap::new();

    while let Some(row) = rows.next()? {
        let material = Material {
            type_id: row.get(1)?,
            quantity: row.get(2)?,
        };

        materials.entry(row.get(0)?).or_default().push(material);
    }

    Ok(materials)
}
