//! Where characters come from: races, the bloodlines in them, and the schools they start at.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Connection;

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE races (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        ship_type_id INTEGER REFERENCES types (id)
    );
    CREATE TABLE race_skills (
        race_id INTEGER NOT NULL REFERENCES races (id),
        skill_type_id INTEGER NOT NULL REFERENCES types (id),
        level INTEGER NOT NULL,
        PRIMARY KEY (race_id, skill_type_id)
    );
    CREATE TABLE bloodlines (
        id INTEGER PRIMARY KEY,
        race_id INTEGER NOT NULL REFERENCES races (id),
        name TEXT NOT NULL
    );
    CREATE TABLE schools (
        id INTEGER PRIMARY KEY,
        race_id INTEGER NOT NULL REFERENCES races (id),
        corporation_id INTEGER NOT NULL,
        station_id INTEGER REFERENCES stations (id),
        name TEXT NOT NULL
    );";

#[derive(Debug, Clone, PartialEq)]
pub struct Race {
    pub id: i64,
    pub name: String,
    /// The ship its new characters get. Races that can't be played don't have one.
    pub ship_type_id: Option<i64>,
    /// The skills its new characters have: the level by type ID. A level of 0 is a skill that's
    /// known but not trained.
    pub skills: BTreeMap<i64, i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bloodline {
    pub id: i64,
    pub race_id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct School {
    pub id: i64,
    pub race_id: i64,
    /// The NPC corporation its new characters are in.
    pub corporation_id: i64,
    /// The station its new characters start in. Schools that can't be picked don't have one.
    pub station_id: Option<i64>,
    pub name: String,
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    fill_races(database, data)?;
    fill_bloodlines(database, data)?;
    fill_schools(database, data)
}

fn fill_races(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO races (id, name, ship_type_id) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    let query = "INSERT INTO race_skills (race_id, skill_type_id, level) VALUES (?1, ?2, ?3)";
    let mut insert_skill = database.prepare(query)?;

    for race in data.races.values() {
        insert.execute((race.id, &race.name, race.ship_type_id))?;

        for (type_id, level) in &race.skills {
            insert_skill.execute((race.id, type_id, level))?;
        }
    }

    Ok(())
}

fn fill_bloodlines(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO bloodlines (id, race_id, name) VALUES (?1, ?2, ?3)";
    let mut insert = database.prepare(query)?;

    for bloodline in data.bloodlines.values() {
        insert.execute((bloodline.id, bloodline.race_id, &bloodline.name))?;
    }

    Ok(())
}

fn fill_schools(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let mut insert = database.prepare(
        "INSERT INTO schools (id, race_id, corporation_id, station_id, name)
        VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;

    for school in data.schools.values() {
        insert.execute((
            school.id,
            school.race_id,
            school.corporation_id,
            school.station_id,
            &school.name,
        ))?;
    }

    Ok(())
}

pub fn read_races(database: &Connection) -> rusqlite::Result<HashMap<i64, Race>> {
    let mut query = database.prepare("SELECT id, name, ship_type_id FROM races")?;
    let mut rows = query.query([])?;
    let mut races = HashMap::new();

    while let Some(row) = rows.next()? {
        let id = row.get(0)?;

        let race = Race {
            id,
            name: row.get(1)?,
            ship_type_id: row.get(2)?,
            skills: read_race_skills(database, id)?,
        };

        races.insert(race.id, race);
    }

    Ok(races)
}

fn read_race_skills(database: &Connection, race_id: i64) -> rusqlite::Result<BTreeMap<i64, i64>> {
    let query = "SELECT skill_type_id, level FROM race_skills WHERE race_id = ?1";
    let mut query = database.prepare(query)?;
    let mut rows = query.query([race_id])?;
    let mut skills = BTreeMap::new();

    while let Some(row) = rows.next()? {
        skills.insert(row.get(0)?, row.get(1)?);
    }

    Ok(skills)
}

pub fn read_bloodlines(database: &Connection) -> rusqlite::Result<HashMap<i64, Bloodline>> {
    let mut query = database.prepare("SELECT id, race_id, name FROM bloodlines")?;
    let mut rows = query.query([])?;
    let mut bloodlines = HashMap::new();

    while let Some(row) = rows.next()? {
        let bloodline = Bloodline {
            id: row.get(0)?,
            race_id: row.get(1)?,
            name: row.get(2)?,
        };

        bloodlines.insert(bloodline.id, bloodline);
    }

    Ok(bloodlines)
}

pub fn read_schools(database: &Connection) -> rusqlite::Result<HashMap<i64, School>> {
    let mut query =
        database.prepare("SELECT id, race_id, corporation_id, station_id, name FROM schools")?;

    let mut rows = query.query([])?;
    let mut schools = HashMap::new();

    while let Some(row) = rows.next()? {
        let school = School {
            id: row.get(0)?,
            race_id: row.get(1)?,
            corporation_id: row.get(2)?,
            station_id: row.get(3)?,
            name: row.get(4)?,
        };

        schools.insert(school.id, school);
    }

    Ok(schools)
}
