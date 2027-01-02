//! The game data that doesn't change while playing, such as what each item is.
//!
//! It's kept in its own SQLite file, `static.db`, apart from the players' database. The file is
//! always written whole, and never changed after that.

mod attributes;
mod corporations;
mod effects;
mod items;
mod map;
mod materials;
mod origins;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

pub use crate::attributes::{AttributeRule, Attributes};
pub use crate::corporations::Corporation;
pub use crate::effects::{Effect, Modifier, Owner, Target};
pub use crate::items::{Category, Group, ItemType};
pub use crate::map::{Constellation, Position, Region, SolarSystem, Station};
pub use crate::materials::Material;
pub use crate::origins::{Bloodline, Race, School};

pub const STATIC_FILE: &str = "static.db";

/// Goes up whenever any table changes. A file with another version has to be made again.
const VERSION: u32 = 10;

const SOURCE_TABLE: &str = "CREATE TABLE source (build INTEGER NOT NULL);";

/// Everything in the file. Each map goes by ID.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StaticData {
    /// The build of the game the data was made from.
    pub build: i64,
    pub categories: HashMap<i64, Category>,
    pub groups: HashMap<i64, Group>,
    pub types: HashMap<i64, ItemType>,
    /// By type ID. Types without any stats aren't in it.
    pub attributes: HashMap<i64, Attributes>,
    /// By attribute ID.
    pub attribute_rules: HashMap<i64, AttributeRule>,
    pub effects: HashMap<i64, Effect>,
    /// The IDs of each type's effects, in order. Types without any aren't in it.
    pub type_effects: HashMap<i64, Vec<i64>>,
    /// By type ID. Types that aren't made of anything aren't in it.
    pub materials: HashMap<i64, Vec<Material>>,
    pub regions: HashMap<i64, Region>,
    pub constellations: HashMap<i64, Constellation>,
    pub solar_systems: HashMap<i64, SolarSystem>,
    pub stations: HashMap<i64, Station>,
    pub corporations: HashMap<i64, Corporation>,
    pub races: HashMap<i64, Race>,
    pub bloodlines: HashMap<i64, Bloodline>,
    pub schools: HashMap<i64, School>,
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
                "the game data at {} was made by another version of eve-rs",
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
    transaction.execute_batch(SOURCE_TABLE)?;
    transaction.execute_batch(items::TABLES)?;
    transaction.execute_batch(attributes::TABLES)?;
    transaction.execute_batch(effects::TABLES)?;
    transaction.execute_batch(materials::TABLES)?;
    transaction.execute_batch(map::TABLES)?;
    transaction.execute_batch(corporations::TABLES)?;
    transaction.execute_batch(origins::TABLES)?;

    transaction.pragma_update(None, "user_version", VERSION)?;

    transaction.execute("INSERT INTO source (build) VALUES (?1)", [data.build])?;
    items::fill(&transaction, data)?;
    attributes::fill(&transaction, data)?;
    effects::fill(&transaction, data)?;
    materials::fill(&transaction, data)?;
    map::fill(&transaction, data)?;
    corporations::fill(&transaction, data)?;
    origins::fill(&transaction, data)?;

    transaction.commit()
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
    let categories = items::read_categories(database)?;
    let groups = items::read_groups(database)?;
    let types = items::read_types(database)?;
    let attributes = attributes::read(database)?;
    let attribute_rules = attributes::read_rules(database)?;
    let effects = effects::read(database)?;
    let type_effects = effects::read_types(database)?;
    let materials = materials::read(database)?;
    let regions = map::read_regions(database)?;
    let constellations = map::read_constellations(database)?;
    let solar_systems = map::read_solar_systems(database)?;
    let stations = map::read_stations(database)?;
    let corporations = corporations::read(database)?;
    let races = origins::read_races(database)?;
    let bloodlines = origins::read_bloodlines(database)?;
    let schools = origins::read_schools(database)?;

    Ok(StaticData {
        build,
        categories,
        groups,
        types,
        attributes,
        attribute_rules,
        effects,
        type_effects,
        materials,
        regions,
        constellations,
        solar_systems,
        stations,
        corporations,
        races,
        bloodlines,
        schools,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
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

    #[expect(clippy::too_many_lines, reason = "test data")]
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

        let wood = Material {
            type_id: 100,
            quantity: 12,
        };

        let mut modifiers = Vec::new();

        for (owner, target) in [
            (Owner::Item, Target::Itself),
            (Owner::Ship, Target::Fitted),
            (Owner::Structure, Target::FittedGroup(10)),
            (Owner::Target, Target::FittedWithSkill(Some(100))),
            (Owner::Other, Target::FittedWithSkill(None)),
            (Owner::Character, Target::OwnedWithSkill(None)),
        ] {
            modifiers.push(Modifier {
                owner,
                target,
                attribute_id: 9,
                source_id: 70,
                operation: 6,
            });
        }

        let effect = Effect {
            id: 11,
            category_id: 0,
            name: "rowingBonus".to_string(),
            modifiers,
        };

        let shield = AttributeRule {
            default: 0.5,
            stacks: true,
            highest_id: None,
            lowest_id: Some(8),
        };

        let speed = AttributeRule {
            default: 0.0,
            stacks: false,
            highest_id: Some(71),
            lowest_id: None,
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

        // Its headquarters doesn't exist, which is allowed
        let corporation = Corporation {
            id: 5,
            name: "Boat Club".to_string(),
            ticker: "BOAT".to_string(),
            faction_id: Some(50),
            headquarters_id: Some(2999),
            ceo_id: Some(3000),
            shares: 1000,
            tax_rate: 0.25,
            closed: true,
        };

        let race = Race {
            id: 3,
            name: "Lakelander".to_string(),
            ship_type_id: Some(100),
            skills: BTreeMap::from([(100, 3)]),
        };

        let bloodline = Bloodline {
            id: 30,
            race_id: 3,
            name: "Rower".to_string(),
        };

        let school = School {
            id: 300,
            race_id: 3,
            corporation_id: 5,
            station_id: Some(2000),
            name: "Boat School".to_string(),
        };

        StaticData {
            build: 7,
            categories: HashMap::from([(1, category)]),
            groups: HashMap::from([(10, group)]),
            types: HashMap::from([(100, item)]),
            attributes: HashMap::from([(100, Attributes::from([(9, 150.0), (70, 4.35)]))]),
            attribute_rules: HashMap::from([(9, shield), (70, speed)]),
            effects: HashMap::from([(11, effect)]),
            type_effects: HashMap::from([(100, vec![11])]),
            materials: HashMap::from([(100, vec![wood])]),
            regions: HashMap::from([(2, region)]),
            constellations: HashMap::from([(20, constellation)]),
            solar_systems: HashMap::from([(200, system)]),
            stations: HashMap::from([(2000, station)]),
            corporations: HashMap::from([(5, corporation)]),
            races: HashMap::from([(3, race)]),
            bloodlines: HashMap::from([(30, bloodline)]),
            schools: HashMap::from([(300, school)]),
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
        data.schools.clear();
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
    fn a_school_needs_its_station() {
        let path = test_file("no-station");

        let mut data = sample();
        data.stations.clear();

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
