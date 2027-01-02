//! Getting the game data ready when the server starts.
//!
//! It's loaded from `static.db` in the data folder. If that isn't there, or was made by another
//! version of the server, it's made from CCP's Static Data Export (SDE), a zip in the same folder.
//! The zip is downloaded if it isn't there, and kept, so it's only ever downloaded once.

use std::path::Path;

use static_data::{STATIC_FILE, StaticData, StaticDataError};

/// How to get the SDE, so the tests can do without the real one.
struct Sde {
    download: fn(&Path) -> Result<(), String>,
    read: fn(&Path) -> Result<StaticData, String>,
}

pub fn load(data_folder: &Path) -> Result<StaticData, String> {
    let sde = Sde {
        download: sde::download,
        read: sde::read,
    };

    load_or_make(data_folder, &sde)
}

fn load_or_make(data_folder: &Path, sde: &Sde) -> Result<StaticData, String> {
    let file = data_folder.join(STATIC_FILE);

    match static_data::load(&file) {
        Ok(data) => {
            if data.build == sde::BUILD {
                return Ok(data);
            }

            println!("The game data is for another build: Remaking it...");
        }
        Err(StaticDataError::Missing(_)) => println!("There's no game data yet"),
        Err(StaticDataError::OtherVersion(_)) => {
            println!("The game data is from another version: Remaking it...")
        }
        Err(error) => {
            return Err(format!(
                "couldn't load the game data at {}: {error}. If there's a file in that location, \
                 delete it and rerun.",
                file.display()
            ));
        }
    }

    make(data_folder, &file, sde)
}

fn make(data_folder: &Path, file: &Path, sde: &Sde) -> Result<StaticData, String> {
    let zip = data_folder.join(sde::ZIP_FILE);

    if !zip.exists() {
        println!("Downloading it from CCP:");
        println!("  {}", sde::ADDRESS);

        if let Err(error) = (sde.download)(&zip) {
            return Err(format!(
                "couldn't download the game data: {error}\nCheck your internet connection and \
                 start the server again. Or download it yourself from\n  {}\nand put the zip in\n  {}",
                sde::ADDRESS,
                data_folder.display()
            ));
        }
    }

    println!("Making the game data from {}", zip.display());
    println!("This may take a moment...");

    let data = match (sde.read)(&zip) {
        Ok(data) => data,
        Err(error) => {
            return Err(format!(
                "couldn't make the game data: {error}\nDeleting the zip makes the server download \
                 it again:\n  {}",
                zip.display()
            ));
        }
    };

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
            attributes: HashMap::new(),
            attribute_rules: HashMap::new(),
            effects: HashMap::new(),
            type_effects: HashMap::new(),
            materials: HashMap::new(),
            regions: HashMap::new(),
            constellations: HashMap::new(),
            solar_systems: HashMap::new(),
            stations: HashMap::new(),
            corporations: HashMap::new(),
            races: HashMap::new(),
            bloodlines: HashMap::new(),
            schools: HashMap::new(),
        }
    }

    fn good_download(zip: &Path) -> Result<(), String> {
        fs::write(zip, "").unwrap();
        Ok(())
    }

    fn failed_download(_: &Path) -> Result<(), String> {
        Err("no internet".to_string())
    }

    fn unwanted_download(_: &Path) -> Result<(), String> {
        panic!("nothing should be downloaded")
    }

    fn good_zip(_: &Path) -> Result<StaticData, String> {
        Ok(data_for(sde::BUILD))
    }

    fn unwanted_zip(_: &Path) -> Result<StaticData, String> {
        panic!("the zip shouldn't be read")
    }

    /// For when the zip is already in the folder.
    const ZIP_ONLY: Sde = Sde {
        download: unwanted_download,
        read: good_zip,
    };

    /// For when neither should be needed.
    const NEITHER: Sde = Sde {
        download: unwanted_download,
        read: unwanted_zip,
    };

    #[test]
    fn it_is_downloaded_once_and_then_loaded() {
        let folder = test_folder("once");

        let both = Sde {
            download: good_download,
            read: good_zip,
        };

        let made = load_or_make(&folder, &both).unwrap();
        let loaded = load_or_make(&folder, &NEITHER).unwrap();

        assert_eq!(made, data_for(sde::BUILD));
        assert_eq!(loaded, made);
        assert!(folder.join(sde::ZIP_FILE).exists());
    }

    #[test]
    fn a_zip_that_is_already_there_is_used() {
        let folder = test_folder("zip");
        fs::write(folder.join(sde::ZIP_FILE), "").unwrap();

        assert!(load_or_make(&folder, &ZIP_ONLY).is_ok());
    }

    #[test]
    fn a_damaged_zip_is_left_alone() {
        let folder = test_folder("damaged-zip");
        let zip = folder.join(sde::ZIP_FILE);
        fs::write(&zip, "not a zip").unwrap();

        let real_reader = Sde {
            download: unwanted_download,
            read: sde::read,
        };

        let error = load_or_make(&folder, &real_reader).unwrap_err();

        assert!(error.contains("Deleting the zip"), "{error}");
        assert!(zip.exists());
    }

    #[test]
    fn data_for_another_build_is_made_again() {
        let folder = test_folder("build");
        fs::write(folder.join(sde::ZIP_FILE), "").unwrap();
        static_data::write(&folder.join(STATIC_FILE), &data_for(sde::BUILD - 1)).unwrap();

        let data = load_or_make(&folder, &ZIP_ONLY).unwrap();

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

        load_or_make(&folder, &ZIP_ONLY).unwrap();

        assert!(static_data::load(&file).is_ok());
    }

    #[test]
    fn a_failed_download_says_what_to_do() {
        let folder = test_folder("no-internet");

        let offline = Sde {
            download: failed_download,
            read: unwanted_zip,
        };

        let error = load_or_make(&folder, &offline).unwrap_err();

        assert!(error.contains("no internet"), "{error}");
        assert!(error.contains(sde::ADDRESS), "{error}");
        assert!(error.contains(&folder.display().to_string()), "{error}");
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let folder = test_folder("broken");
        let file = folder.join(STATIC_FILE);
        fs::write(&file, "not a database, whatever its name says").unwrap();

        let error = load_or_make(&folder, &NEITHER).unwrap_err();

        assert!(error.contains("delete it and rerun"), "{error}");
        assert!(file.exists());
    }
}
