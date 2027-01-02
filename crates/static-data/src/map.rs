//! New Eden: regions, the constellations in them, their solar systems, and the stations there.

use std::collections::HashMap;

use rusqlite::{Connection, Row};

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE regions (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL
    );
    CREATE TABLE constellations (
        id INTEGER PRIMARY KEY,
        region_id INTEGER NOT NULL REFERENCES regions (id),
        name TEXT NOT NULL
    );
    CREATE TABLE solar_systems (
        id INTEGER PRIMARY KEY,
        constellation_id INTEGER NOT NULL REFERENCES constellations (id),
        name TEXT NOT NULL,
        security REAL NOT NULL
    );
    CREATE TABLE stations (
        id INTEGER PRIMARY KEY,
        solar_system_id INTEGER NOT NULL REFERENCES solar_systems (id),
        type_id INTEGER NOT NULL REFERENCES types (id),
        owner_id INTEGER NOT NULL,
        operation_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        x REAL NOT NULL,
        y REAL NOT NULL,
        z REAL NOT NULL
    );";

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constellation {
    pub id: i64,
    pub region_id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolarSystem {
    pub id: i64,
    pub constellation_id: i64,
    pub name: String,
    /// From -1 to 1, before the rounding players see.
    pub security: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub id: i64,
    pub solar_system_id: i64,
    pub type_id: i64,
    /// The NPC corporation it belongs to.
    pub owner_id: i64,
    /// What the station is for, such as a factory. It decides which services it has.
    pub operation_id: i64,
    pub name: String,
    pub position: Position,
}

/// A place in a solar system, in metres from its star.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    fill_regions(database, data)?;
    fill_constellations(database, data)?;
    fill_solar_systems(database, data)?;
    fill_stations(database, data)
}

fn fill_regions(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO regions (id, name) VALUES (?1, ?2)";
    let mut insert = database.prepare(query)?;

    for region in data.regions.values() {
        insert.execute((region.id, &region.name))?;
    }

    Ok(())
}

fn fill_constellations(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO constellations (id, region_id, name) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    for constellation in data.constellations.values() {
        insert.execute((
            constellation.id,
            constellation.region_id,
            &constellation.name,
        ))?;
    }

    Ok(())
}

fn fill_solar_systems(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO solar_systems (id, constellation_id, name, security)
        VALUES (?1, ?2, ?3, ?4)",
    )?;

    for system in data.solar_systems.values() {
        insert.execute((
            system.id,
            system.constellation_id,
            &system.name,
            system.security,
        ))?;
    }

    Ok(())
}

fn fill_stations(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO stations (id, solar_system_id, type_id, owner_id, operation_id, name,
            x, y, z)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;

    for station in data.stations.values() {
        insert.execute((
            station.id,
            station.solar_system_id,
            station.type_id,
            station.owner_id,
            station.operation_id,
            &station.name,
            station.position.x,
            station.position.y,
            station.position.z,
        ))?;
    }

    Ok(())
}

pub fn read_regions(database: &Connection) -> rusqlite::Result<HashMap<i64, Region>> {
    let mut query = database.prepare("SELECT id, name FROM regions")?;
    let mut rows = query.query([])?;
    let mut regions = HashMap::new();

    while let Some(row) = rows.next()? {
        let region = Region {
            id: row.get(0)?,
            name: row.get(1)?,
        };

        regions.insert(region.id, region);
    }

    Ok(regions)
}

pub fn read_constellations(database: &Connection) -> rusqlite::Result<HashMap<i64, Constellation>> {
    let mut query = database.prepare("SELECT id, region_id, name FROM constellations")?;
    let mut rows = query.query([])?;
    let mut constellations = HashMap::new();

    while let Some(row) = rows.next()? {
        let constellation = Constellation {
            id: row.get(0)?,
            region_id: row.get(1)?,
            name: row.get(2)?,
        };

        constellations.insert(constellation.id, constellation);
    }

    Ok(constellations)
}

pub fn read_solar_systems(database: &Connection) -> rusqlite::Result<HashMap<i64, SolarSystem>> {
    let select = "SELECT id, constellation_id, name, security FROM solar_systems";
    let mut query = database.prepare(select)?;
    let mut rows = query.query([])?;
    let mut systems = HashMap::new();

    while let Some(row) = rows.next()? {
        let system = SolarSystem {
            id: row.get(0)?,
            constellation_id: row.get(1)?,
            name: row.get(2)?,
            security: row.get(3)?,
        };

        systems.insert(system.id, system);
    }

    Ok(systems)
}

pub fn read_stations(database: &Connection) -> rusqlite::Result<HashMap<i64, Station>> {
    let mut query = database.prepare(
        "SELECT id, solar_system_id, type_id, owner_id, operation_id, name, x, y, z
        FROM stations",
    )?;

    let mut rows = query.query([])?;
    let mut stations = HashMap::new();

    while let Some(row) = rows.next()? {
        let station = read_station(row)?;
        stations.insert(station.id, station);
    }

    Ok(stations)
}

fn read_station(row: &Row) -> rusqlite::Result<Station> {
    let position = Position {
        x: row.get(6)?,
        y: row.get(7)?,
        z: row.get(8)?,
    };

    Ok(Station {
        id: row.get(0)?,
        solar_system_id: row.get(1)?,
        type_id: row.get(2)?,
        owner_id: row.get(3)?,
        operation_id: row.get(4)?,
        name: row.get(5)?,
        position,
    })
}
