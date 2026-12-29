//! Getting the game data ready when the server starts.
//!
//! It's loaded from `static.db` in the data folder. If that isn't there, or was made by another
//! version of the server, it's made from CCP's Static Data Export (SDE), a zip in the same folder.

use std::path::Path;

use static_data::{STATIC_FILE, StaticData, StaticDataError};

/// Reads the SDE from a zip. Always `sde::read`, except in the tests.
type ReadZip = fn(&Path) -> Result<StaticData, String>;

pub fn load(data_folder: &Path) -> Result<StaticData, String> {
    load_or_make(data_folder, sde::read)
}

fn load_or_make(data_folder: &Path, read_zip: ReadZip) -> Result<StaticData, String> {
    let file = data_folder.join(STATIC_FILE);

    match static_data::load(&file) {
        Ok(data) => {
            if data.build == sde::BUILD {
                return Ok(data);
            }

            println!("The game data is for another build, so it has to be made again");
        }
        Err(StaticDataError::Missing(_)) => println!("There's no game data yet"),
        Err(StaticDataError::OtherVersion(_)) => {
            println!("The game data is from another version, so it has to be made again")
        }
        Err(error) => {
            return Err(format!(
                "couldn't load the game data at {}: {error}. If you delete that file, the server \
                 makes a new one",
                file.display()
            ));
        }
    }

    make(data_folder, &file, read_zip)
}

fn make(data_folder: &Path, file: &Path, read_zip: ReadZip) -> Result<StaticData, String> {
    let zip = data_folder.join(sde::ZIP_FILE);

    if !zip.exists() {
        return Err(format!(
            "the server needs CCP's game data. Download it from\n  {}\nand put the zip in\n  {}",
            sde::ADDRESS,
            data_folder.display()
        ));
    }

    println!("Making the game data from {}", zip.display());
    println!("This takes a moment, but only happens once");

    let data = read_zip(&zip)?;

    match static_data::write(file, &data) {
        Ok(()) => Ok(data),
        Err(error) => Err(format!("couldn't write {}: {error}", file.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;

    /// An empty data folder.
    fn test_folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("eve-rs-game-data-{}-{name}", process::id()));

        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }

        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn data_for(build: i64) -> StaticData {
        StaticData {
            build,
            categories: HashMap::new(),
            groups: HashMap::new(),
            types: HashMap::new(),
            regions: HashMap::new(),
            constellations: HashMap::new(),
            solar_systems: HashMap::new(),
            stations: HashMap::new(),
        }
    }

    fn good_zip(_: &Path) -> Result<StaticData, String> {
        Ok(data_for(sde::BUILD))
    }

    fn unwanted_zip(_: &Path) -> Result<StaticData, String> {
        panic!("the zip shouldn't be read")
    }

    #[test]
    fn it_is_made_once_and_then_loaded() {
        let folder = test_folder("once");
        fs::write(folder.join(sde::ZIP_FILE), "").unwrap();

        let made = load_or_make(&folder, good_zip).unwrap();
        let loaded = load_or_make(&folder, unwanted_zip).unwrap();

        assert_eq!(made, data_for(sde::BUILD));
        assert_eq!(loaded, made);
    }

    #[test]
    fn data_for_another_build_is_made_again() {
        let folder = test_folder("build");
        fs::write(folder.join(sde::ZIP_FILE), "").unwrap();
        static_data::write(&folder.join(STATIC_FILE), &data_for(sde::BUILD - 1)).unwrap();

        let data = load_or_make(&folder, good_zip).unwrap();

        assert_eq!(data.build, sde::BUILD);
    }

    #[test]
    fn data_from_another_version_is_made_again() {
        let folder = test_folder("version");
        let file = folder.join(STATIC_FILE);
        fs::write(folder.join(sde::ZIP_FILE), "").unwrap();
        static_data::write(&file, &data_for(sde::BUILD)).unwrap();

        let database = rusqlite::Connection::open(&file).unwrap();
        database.pragma_update(None, "user_version", 0).unwrap();
        drop(database);

        load_or_make(&folder, good_zip).unwrap();

        assert!(static_data::load(&file).is_ok());
    }

    #[test]
    fn without_a_zip_it_says_where_to_get_one() {
        let folder = test_folder("no-zip");
        let error = load_or_make(&folder, unwanted_zip).unwrap_err();

        assert!(error.contains(sde::ADDRESS), "{error}");
        assert!(error.contains(&folder.display().to_string()), "{error}");
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let folder = test_folder("broken");
        let file = folder.join(STATIC_FILE);
        fs::write(&file, "not a database, whatever its name says").unwrap();

        let error = load_or_make(&folder, unwanted_zip).unwrap_err();

        assert!(error.contains("delete that file"), "{error}");
        assert!(file.exists());
    }
}
