//! The game data that doesn't change while playing, such as what each item is.
//!
//! It's kept in its own SQLite file, `static.db`, apart from the players' database. The convert
//! tool writes the whole file, and everything else only reads it.

mod map;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, Row};

pub use crate::map::{Constellation, Position, Region, SolarSystem, Station};

pub const STATIC_FILE: &str = "static.db";

/// Goes up whenever any table changes. A file with another version has to be made again.
const VERSION: u32 = 2;

const TABLES: &str = "
    CREATE TABLE source (
        build INTEGER NOT NULL
    );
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

/// Everything in the file. Each map goes by ID.
#[derive(Debug, Clone, PartialEq)]
pub struct StaticData {
    /// The build of the game the data was made from.
    pub build: i64,
    pub categories: HashMap<i64, Category>,
    pub groups: HashMap<i64, Group>,
    pub types: HashMap<i64, ItemType>,
    pub regions: HashMap<i64, Region>,
    pub constellations: HashMap<i64, Constellation>,
    pub solar_systems: HashMap<i64, SolarSystem>,
    pub stations: HashMap<i64, Station>,
}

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
    pub base_price: f64,
    /// None if it can't be sold on the market.
    pub market_group_id: Option<i64>,
}

#[derive(Debug)]
pub enum StaticDataError {
    Missing(PathBuf),
    OtherVersion(PathBuf),
    Io(io::Error),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for StaticDataError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            StaticDataError::Missing(path) => {
                write!(f, "there's no game data at {}", path.display())
            }
            StaticDataError::OtherVersion(path) => write!(
                f,
                "the game data at {} was made for another version of eve-rs. Make it again with \
                 the convert tool",
                path.display()
            ),
            StaticDataError::Io(error) => write!(f, "{error}"),
            StaticDataError::Sqlite(error) => write!(f, "{error}"),
        }
    }
}

/// Writes the whole file, over the one that's there.
pub fn write(path: &Path, data: &StaticData) -> Result<(), StaticDataError> {
    // Written beside it first, so stopping halfway can't leave half a file
    let temporary = beside(path);

    if let Err(error) = prepare(&temporary) {
        return Err(StaticDataError::Io(error));
    }

    if let Err(error) = fill(&temporary, data) {
        return Err(StaticDataError::Sqlite(error));
    }

    match fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => Err(StaticDataError::Io(error)),
    }
}

fn beside(path: &Path) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_os_string();
    name.push(".new");
    PathBuf::from(name)
}

/// Makes the folder, and clears away what an earlier try left behind.
fn prepare(temporary: &Path) -> io::Result<()> {
    if let Some(folder) = temporary.parent() {
        fs::create_dir_all(folder)?;
    }

    if temporary.exists() {
        fs::remove_file(temporary)?;
    }

    Ok(())
}

fn fill(path: &Path, data: &StaticData) -> rusqlite::Result<()> {
    let mut database = Connection::open(path)?;

    // Has SQLite refuse anything that points at something missing, like a type with no group
    database.execute_batch("PRAGMA foreign_keys = ON;")?;

    let transaction = database.transaction()?;
    transaction.execute_batch(TABLES)?;
    transaction.execute_batch(map::TABLES)?;
    transaction.pragma_update(None, "user_version", VERSION)?;
    transaction.execute("INSERT INTO source (build) VALUES (?1)", [data.build])?;

    fill_categories(&transaction, data)?;
    fill_groups(&transaction, data)?;
    fill_types(&transaction, data)?;
    map::fill(&transaction, data)?;

    transaction.commit()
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

/// Reads the whole file into memory.
pub fn load(path: &Path) -> Result<StaticData, StaticDataError> {
    if !path.exists() {
        return Err(StaticDataError::Missing(path.to_path_buf()));
    }

    let database = match Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(database) => database,
        Err(error) => return Err(StaticDataError::Sqlite(error)),
    };

    let version = match version(&database) {
        Ok(version) => version,
        Err(error) => return Err(StaticDataError::Sqlite(error)),
    };

    if version != VERSION {
        return Err(StaticDataError::OtherVersion(path.to_path_buf()));
    }

    match read_all(&database) {
        Ok(data) => Ok(data),
        Err(error) => Err(StaticDataError::Sqlite(error)),
    }
}

fn version(database: &Connection) -> rusqlite::Result<u32> {
    database.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn read_all(database: &Connection) -> rusqlite::Result<StaticData> {
    let build = database.query_row("SELECT build FROM source", [], |row| row.get(0))?;
    let categories = read_categories(database)?;
    let groups = read_groups(database)?;
    let types = read_types(database)?;
    let regions = map::read_regions(database)?;
    let constellations = map::read_constellations(database)?;
    let solar_systems = map::read_solar_systems(database)?;
    let stations = map::read_stations(database)?;

    Ok(StaticData {
        build,
        categories,
        groups,
        types,
        regions,
        constellations,
        solar_systems,
        stations,
    })
}

fn read_categories(database: &Connection) -> rusqlite::Result<HashMap<i64, Category>> {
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

fn read_groups(database: &Connection) -> rusqlite::Result<HashMap<i64, Group>> {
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

fn read_types(database: &Connection) -> rusqlite::Result<HashMap<i64, ItemType>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::process;

    /// A file in a folder of its own, which starts out missing.
    fn test_file(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("eve-rs-static-{}-{name}", process::id()));

        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }

        folder.join(STATIC_FILE)
    }

    fn sample() -> StaticData {
        let category = Category {
            id: 1,
            name: "Boat".to_string(),
            published: true,
        };

        let group = Group {
            id: 10,
            category_id: 1,
            name: "Rowing Boat".to_string(),
            published: true,
        };

        let item = ItemType {
            id: 100,
            group_id: 10,
            name: "Dinghy".to_string(),
            published: true,
            mass: 80.5,
            volume: 6.0,
            packaged_volume: 2.0,
            capacity: 1.5,
            radius: 3.0,
            portion_size: 1,
            base_price: 250.0,
            market_group_id: None,
        };

        let region = Region {
            id: 2,
            name: "The Lakes".to_string(),
        };

        let constellation = Constellation {
            id: 20,
            region_id: 2,
            name: "North Shore".to_string(),
        };

        let system = SolarSystem {
            id: 200,
            constellation_id: 20,
            name: "Little Bay".to_string(),
            security: -0.25,
        };

        let station = Station {
            id: 2000,
            solar_system_id: 200,
            type_id: 100,
            owner_id: 5,
            operation_id: 6,
            name: "Little Bay II - Boat Club".to_string(),
            position: Position {
                x: 1.5,
                y: -2.5,
                z: 3.5,
            },
        };

        StaticData {
            build: 7,
            categories: HashMap::from([(1, category)]),
            groups: HashMap::from([(10, group)]),
            types: HashMap::from([(100, item)]),
            regions: HashMap::from([(2, region)]),
            constellations: HashMap::from([(20, constellation)]),
            solar_systems: HashMap::from([(200, system)]),
            stations: HashMap::from([(2000, station)]),
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let path = test_file("round-trip");
        let data = sample();

        write(&path, &data).unwrap();

        assert_eq!(load(&path).unwrap(), data);
        assert!(!beside(&path).exists());
    }

    #[test]
    fn writing_again_replaces_the_file() {
        let path = test_file("again");
        write(&path, &sample()).unwrap();

        let mut data = sample();
        data.build = 8;
        data.stations.clear();
        write(&path, &data).unwrap();

        assert_eq!(load(&path).unwrap(), data);
    }

    #[test]
    fn a_type_needs_its_group_and_the_old_file_stays() {
        let path = test_file("no-group");
        write(&path, &sample()).unwrap();

        let mut data = sample();
        data.groups.clear();

        match write(&path, &data) {
            Err(StaticDataError::Sqlite(_)) => {}
            other => panic!("expected SQLite to refuse it, got {other:?}"),
        }

        assert_eq!(load(&path).unwrap(), sample());
    }

    #[test]
    fn a_station_needs_its_solar_system() {
        let path = test_file("no-system");

        let mut data = sample();
        data.solar_systems.clear();

        match write(&path, &data) {
            Err(StaticDataError::Sqlite(_)) => {}
            other => panic!("expected SQLite to refuse it, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_is_said_so_and_not_made() {
        let path = test_file("missing");

        match load(&path) {
            Err(StaticDataError::Missing(missing)) => assert_eq!(missing, path),
            other => panic!("expected it to be missing, got {other:?}"),
        }

        assert!(!path.exists());
    }

    #[test]
    fn a_file_from_another_version_is_refused() {
        let path = test_file("version");
        write(&path, &sample()).unwrap();

        let database = Connection::open(&path).unwrap();

        database
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();

        drop(database);

        match load(&path) {
            Err(StaticDataError::OtherVersion(_)) => {}
            other => panic!("expected another version, got {other:?}"),
        }
    }
}
