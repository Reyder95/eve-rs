//! Turns CCP's Static Data Export (SDE) into the game data file the server reads.

mod map;
mod sde;

use std::env;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use static_data::STATIC_FILE;

const USAGE: &str = "Usage: convert <SDE zip> [data folder]
Makes static.db, the game data the server reads, from the zip CCP publishes. The data folder is
the one beside this program unless another is given.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.is_empty() || args.len() > 2 {
        println!("{USAGE}");
        process::exit(1);
    }

    let zip = PathBuf::from(&args[0]);

    let folder = match args.get(1) {
        Some(folder) => PathBuf::from(folder),
        None => match config::beside_exe(config::DATA_FOLDER) {
            Ok(folder) => folder,
            Err(error) => {
                println!("Couldn't work out where the data folder is: {error}");
                process::exit(1);
            }
        },
    };

    if let Err(reason) = convert(&zip, &folder.join(STATIC_FILE)) {
        println!("Stopped: {reason}");
        process::exit(1);
    }
}

fn convert(zip: &Path, output: &Path) -> Result<(), String> {
    println!("Reading {}", zip.display());
    let started = Instant::now();
    let data = sde::read(zip)?;
    println!("  took {:.1} seconds", started.elapsed().as_secs_f64());

    println!("Writing {}", output.display());
    let started = Instant::now();

    if let Err(error) = static_data::write(output, &data) {
        return Err(format!("couldn't write {}: {error}", output.display()));
    }

    println!("  took {:.1} seconds", started.elapsed().as_secs_f64());

    // Read back the way the server will, to be sure the file is good
    let started = Instant::now();

    let loaded = match static_data::load(output) {
        Ok(loaded) => loaded,
        Err(error) => return Err(format!("couldn't read it back: {error}")),
    };

    let load_time = started.elapsed().as_millis();

    if loaded != data {
        return Err("what was read back isn't what was written".to_string());
    }

    println!("Read it back in {load_time} ms, and it's all there:");
    println!("  build {}", loaded.build);
    println!("  {} categories", loaded.categories.len());
    println!("  {} groups", loaded.groups.len());
    println!("  {} types", loaded.types.len());
    println!("  {} regions", loaded.regions.len());
    println!("  {} constellations", loaded.constellations.len());
    println!("  {} solar systems", loaded.solar_systems.len());
    println!("  {} stations", loaded.stations.len());
    Ok(())
}
