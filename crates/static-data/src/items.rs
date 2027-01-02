//! What every item is: categories, the groups in them, and the types in those.

use std::collections::HashMap;

use rusqlite::{Connection, Row};

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE categories (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        published INTEGER NOT NULL
    );
    CREATE TABLE groups (
        id INTEGER PRIMARY KEY,
        category_id INTEGER NOT NULL REFERENCES categories (id),
        name TEXT NOT NULL,
        published INTEGER NOT NULL
    );
    CREATE TABLE types (
        id INTEGER PRIMARY KEY,
        group_id INTEGER NOT NULL REFERENCES groups (id),
        name TEXT NOT NULL,
        published INTEGER NOT NULL,
        mass REAL NOT NULL,
        volume REAL NOT NULL,
        packaged_volume REAL NOT NULL,
        capacity REAL NOT NULL,
        radius REAL NOT NULL,
        portion_size INTEGER NOT NULL,
        base_price REAL NOT NULL,
        market_group_id INTEGER
    );";

/// The broadest kind of thing, such as Ship or Module.
#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub published: bool,
}

/// A kind of thing inside a category, such as Frigate.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub id: i64,
    pub category_id: i64,
    pub name: String,
    pub published: bool,
}

/// One item, such as the Rifter. EVE calls these types.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemType {
    pub id: i64,
    pub group_id: i64,
    pub name: String,
    /// Whether players can get one.
    pub published: bool,
    /// In kilograms.
    pub mass: f64,
    /// In cubic metres, like the packaged volume and the capacity.
    pub volume: f64,
    /// The room it takes up while it's packaged, which is far less for a ship.
    pub packaged_volume: f64,
    pub capacity: f64,
    /// In metres.
    pub radius: f64,
    /// How many are made, or reprocessed, at a time.
    pub portion_size: i64,
    /// In ISK, for a whole portion.
    pub base_price: f64,
    /// None if it can't be sold on the market.
    pub market_group_id: Option<i64>,
}

impl ItemType {
    /// The base price of a single one, in ISK.
    pub fn unit_price(&self) -> f64 {
        self.base_price / self.portion_size.max(1) as f64
    }
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    fill_categories(database, data)?;
    fill_groups(database, data)?;
    fill_types(database, data)
}

fn fill_categories(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO categories (id, name, published) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    for category in data.categories.values() {
        insert.execute((category.id, &category.name, category.published))?;
    }

    Ok(())
}

fn fill_groups(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO groups (id, category_id, name, published) VALUES (?1, ?2, ?3, ?4)";
    let mut insert = database.prepare(query)?;

    for group in data.groups.values() {
        insert.execute((group.id, group.category_id, &group.name, group.published))?;
    }

    Ok(())
}

fn fill_types(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO types (id, group_id, name, published, mass, volume, packaged_volume,
            capacity, radius, portion_size, base_price, market_group_id)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;

    for item in data.types.values() {
        insert.execute((
            item.id,
            item.group_id,
            &item.name,
            item.published,
            item.mass,
            item.volume,
            item.packaged_volume,
            item.capacity,
            item.radius,
            item.portion_size,
            item.base_price,
            item.market_group_id,
        ))?;
    }

    Ok(())
}

pub fn read_categories(database: &Connection) -> rusqlite::Result<HashMap<i64, Category>> {
    let mut query = database.prepare("SELECT id, name, published FROM categories")?;
    let mut rows = query.query([])?;
    let mut categories = HashMap::new();

    while let Some(row) = rows.next()? {
        let category = Category {
            id: row.get(0)?,
            name: row.get(1)?,
            published: row.get(2)?,
        };

        categories.insert(category.id, category);
    }

    Ok(categories)
}

pub fn read_groups(database: &Connection) -> rusqlite::Result<HashMap<i64, Group>> {
    let mut query = database.prepare("SELECT id, category_id, name, published FROM groups")?;
    let mut rows = query.query([])?;
    let mut groups = HashMap::new();

    while let Some(row) = rows.next()? {
        let group = Group {
            id: row.get(0)?,
            category_id: row.get(1)?,
            name: row.get(2)?,
            published: row.get(3)?,
        };

        groups.insert(group.id, group);
    }

    Ok(groups)
}

pub fn read_types(database: &Connection) -> rusqlite::Result<HashMap<i64, ItemType>> {
    let mut query = database.prepare(
        "SELECT id, group_id, name, published, mass, volume, packaged_volume, capacity, radius,
            portion_size, base_price, market_group_id
        FROM types",
    )?;

    let mut rows = query.query([])?;
    let mut types = HashMap::new();

    while let Some(row) = rows.next()? {
        let item = read_type(row)?;
        types.insert(item.id, item);
    }

    Ok(types)
}

fn read_type(row: &Row) -> rusqlite::Result<ItemType> {
    Ok(ItemType {
        id: row.get(0)?,
        group_id: row.get(1)?,
        name: row.get(2)?,
        published: row.get(3)?,
        mass: row.get(4)?,
        volume: row.get(5)?,
        packaged_volume: row.get(6)?,
        capacity: row.get(7)?,
        radius: row.get(8)?,
        portion_size: row.get(9)?,
        base_price: row.get(10)?,
        market_group_id: row.get(11)?,
    })
}
