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
    ) WITHOUT ROWID;

    CREATE TABLE attribute_rules (
        attribute_id INTEGER PRIMARY KEY,
        default_value REAL NOT NULL,
        stacks INTEGER NOT NULL,
        highest_id INTEGER,
        lowest_id INTEGER
    );";

/// One type's stats, by attribute ID. They're in order, so answers are the same every time.
pub type Attributes = BTreeMap<i64, f64>;

/// How one attribute is worked out, for every type.
#[derive(Debug, Clone, PartialEq)]
pub struct AttributeRule {
    /// The value for types that don't have the attribute.
    pub default: f64,
    /// Whether every module that changes it counts in full. If not, each one after the strongest
    /// counts for less.
    pub stacks: bool,
    /// The attribute of the same item with the highest value this one can have.
    pub highest_id: Option<i64>,
    /// The attribute of the same item with the lowest value this one can have.
    pub lowest_id: Option<i64>,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO type_attributes (type_id, attribute_id, value) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    for (type_id, attributes) in &data.attributes {
        for (attribute_id, value) in attributes {
            insert.execute((type_id, attribute_id, value))?;
        }
    }

    let query = "INSERT INTO attribute_rules
        (attribute_id, default_value, stacks, highest_id, lowest_id) VALUES (?1, ?2, ?3, ?4, ?5)";

    let mut insert = database.prepare(query)?;

    for (id, rule) in &data.attribute_rules {
        insert.execute((
            id,
            rule.default,
            rule.stacks,
            rule.highest_id,
            rule.lowest_id,
        ))?;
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

pub fn read_rules(database: &Connection) -> rusqlite::Result<HashMap<i64, AttributeRule>> {
    let query =
        "SELECT attribute_id, default_value, stacks, highest_id, lowest_id FROM attribute_rules";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;
    let mut rules = HashMap::new();

    while let Some(row) = rows.next()? {
        let id = row.get(0)?;

        let rule = AttributeRule {
            default: row.get(1)?,
            stacks: row.get(2)?,
            highest_id: row.get(3)?,
            lowest_id: row.get(4)?,
        };

        rules.insert(id, rule);
    }

    Ok(rules)
}
