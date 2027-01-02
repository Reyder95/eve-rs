//! Reads CCP's Static Data Export (SDE): a zip of files with one JSON object on each line.
//!
//! Only the fields the server uses are read. The SDE leaves a number out when it's the usual
//! one, which is 0 for everything here except a type's radius, where it's 1.

mod attributes;
mod corporations;
mod download;
mod effects;
mod map;
mod materials;
mod origins;

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use static_data::{Category, Group, ItemType, StaticData};
use zip::ZipArchive;

pub use crate::download::download;

/// The SDE that goes with the client this server is for. CCP doesn't make one for every client
/// build, and this one has the same items as the client.
pub const BUILD: i64 = 3720952;

/// What CCP calls the zip for `BUILD`, and where it is.
pub const ZIP_FILE: &str = "eve-online-static-data-3720952-jsonl.zip";
pub const ADDRESS: &str = "https://developers.eveonline.com/static-data/tranquility/eve-online-static-data-3720952-jsonl.zip";

#[derive(Deserialize)]
struct SourceLine {
    #[serde(rename = "buildNumber")]
    build: i64,
}

/// A name in each of the game's languages. The server only needs the English one, since the
/// client has its own copy of them all.
#[derive(Deserialize)]
struct Name {
    en: String,
}

#[derive(Deserialize)]
struct CategoryLine {
    #[serde(rename = "_key")]
    id: i64,
    name: Name,
    published: bool,
}

#[derive(Deserialize)]
struct GroupLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "categoryID")]
    category_id: i64,
    name: Name,
    published: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TypeLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "groupID")]
    group_id: i64,
    name: Name,
    published: bool,
    #[serde(default)]
    mass: f64,
    #[serde(default)]
    volume: f64,
    #[serde(default)]
    packaged_volume: f64,
    #[serde(default)]
    capacity: f64,
    #[serde(default = "usual_radius")]
    radius: f64,
    portion_size: i64,
    #[serde(default)]
    base_price: f64,
    #[serde(rename = "marketGroupID")]
    market_group_id: Option<i64>,
}

fn usual_radius() -> f64 {
    1.0
}

/// Reads the zip at `path`, which has to be the SDE for `BUILD`.
pub fn read(path: &Path) -> Result<StaticData, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) => return Err(format!("couldn't open {}: {error}", path.display())),
    };

    let mut archive = match ZipArchive::new(file) {
        Ok(archive) => archive,
        Err(error) => return Err(format!("couldn't read {}: {error}", path.display())),
    };

    read_archive(&mut archive)
}

fn read_archive<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<StaticData, String> {
    let build = read_build(archive)?;

    if build != BUILD {
        return Err(format!(
            "the SDE is for build {build}, but the server needs build {BUILD}"
        ));
    }

    let categories = read_categories(archive)?;
    let groups = read_groups(archive)?;
    let types = read_types(archive)?;
    let stats = attributes::read(archive)?;
    let attribute_rules = attributes::read_rules(archive)?;
    let effects = effects::read(archive)?;
    let materials = materials::read(archive)?;
    let regions = map::read_regions(archive)?;
    let constellations = map::read_constellations(archive)?;
    let solar_systems = map::read_solar_systems(archive)?;
    let stations = map::read_stations(archive, &solar_systems)?;
    let corporations = corporations::read(archive)?;
    let races = origins::read_races(archive)?;
    let bloodlines = origins::read_bloodlines(archive)?;
    let schools = origins::read_schools(archive)?;

    Ok(StaticData {
        build,
        categories,
        groups,
        types,
        attributes: stats.attributes,
        attribute_rules,
        effects,
        type_effects: stats.effects,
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

fn read_build<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<i64, String> {
    let lines: Vec<SourceLine> = read_lines(archive, "_sde.jsonl")?;

    match lines.first() {
        Some(line) => Ok(line.build),
        None => Err("_sde.jsonl doesn't have a build number".to_string()),
    }
}

fn read_categories<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Category>, String> {
    let lines: Vec<CategoryLine> = read_lines(archive, "categories.jsonl")?;
    let mut categories = HashMap::new();

    for line in lines {
        let category = Category {
            id: line.id,
            name: line.name.en,
            published: line.published,
        };

        categories.insert(category.id, category);
    }

    Ok(categories)
}

fn read_groups<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<HashMap<i64, Group>, String> {
    let lines: Vec<GroupLine> = read_lines(archive, "groups.jsonl")?;
    let mut groups = HashMap::new();

    for line in lines {
        let group = Group {
            id: line.id,
            category_id: line.category_id,
            name: line.name.en,
            published: line.published,
        };

        groups.insert(group.id, group);
    }

    Ok(groups)
}

fn read_types<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, ItemType>, String> {
    let lines: Vec<TypeLine> = read_lines(archive, "types.jsonl")?;
    let mut types = HashMap::new();

    for line in lines {
        let item = ItemType {
            id: line.id,
            group_id: line.group_id,
            name: line.name.en,
            published: line.published,
            mass: line.mass,
            volume: line.volume,
            packaged_volume: line.packaged_volume,
            capacity: line.capacity,
            radius: line.radius,
            portion_size: line.portion_size,
            base_price: line.base_price,
            market_group_id: line.market_group_id,
        };

        types.insert(item.id, item);
    }

    Ok(types)
}

/// Every line of one file in the zip.
fn read_lines<R, T>(archive: &mut ZipArchive<R>, name: &str) -> Result<Vec<T>, String>
where
    R: Read + Seek,
    T: DeserializeOwned,
{
    let file = match archive.by_name(name) {
        Ok(file) => file,
        Err(error) => return Err(format!("couldn't find {name} in the SDE: {error}")),
    };

    let mut out = Vec::new();

    for (index, line) in BufReader::new(file).lines().enumerate() {
        let number = index + 1;

        let line = match line {
            Ok(line) => line,
            Err(error) => return Err(format!("couldn't read {name}, line {number}: {error}")),
        };

        match serde_json::from_str(&line) {
            Ok(value) => out.push(value),
            Err(error) => {
                return Err(format!("{name}, line {number} is invalid: {error}"));
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    const CATEGORY: &str = r#"{"_key": 1, "name": {"en": "Boat", "de": "Boot"},
        "published": true}"#;

    const GROUP: &str = r#"{"_key": 10, "categoryID": 1, "name": {"en": "Rowing Boat"},
        "published": false, "anchored": false}"#;

    const TYPE: &str = r#"{"_key": 100, "groupID": 10, "name": {"en": "Dinghy"}, "mass": 80.5,
        "volume": 6.0, "packagedVolume": 2.0, "capacity": 1.5, "radius": 3.0, "portionSize": 5,
        "basePrice": 250.0, "marketGroupID": 7, "published": true}"#;

    /// An SDE with these files in it, each given as its name and what it says.
    pub fn archive(files: &[(&str, String)]) -> ZipArchive<Cursor<Vec<u8>>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

        for (name, text) in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();

            writer.write_all(text.as_bytes()).unwrap();
        }

        ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    /// An SDE with an empty map and no races, which have tests of their own.
    fn sde(build: i64, types: &str) -> ZipArchive<Cursor<Vec<u8>>> {
        archive(&[
            (
                "_sde.jsonl",
                format!(r#"{{"_key": "sde", "buildNumber": {build}}}"#),
            ),
            ("categories.jsonl", one_line(CATEGORY)),
            ("groups.jsonl", one_line(GROUP)),
            ("types.jsonl", types.to_string()),
            ("typeDogma.jsonl", String::new()),
            ("dogmaAttributes.jsonl", String::new()),
            ("dogmaEffects.jsonl", String::new()),
            ("typeMaterials.jsonl", String::new()),
            ("mapRegions.jsonl", String::new()),
            ("mapConstellations.jsonl", String::new()),
            ("mapSolarSystems.jsonl", String::new()),
            ("npcStations.jsonl", String::new()),
            ("mapPlanets.jsonl", String::new()),
            ("mapMoons.jsonl", String::new()),
            ("npcCorporations.jsonl", String::new()),
            ("stationOperations.jsonl", String::new()),
            ("races.jsonl", String::new()),
            ("bloodlines.jsonl", String::new()),
            ("schools.jsonl", String::new()),
        ])
    }

    /// The samples above are split up to fit the page.
    fn one_line(text: &str) -> String {
        text.replace('\n', " ")
    }

    #[test]
    fn each_field_goes_where_it_should() {
        let data = read_archive(&mut sde(BUILD, &one_line(TYPE))).unwrap();

        let category = Category {
            id: 1,
            name: "Boat".to_string(),
            published: true,
        };

        let group = Group {
            id: 10,
            category_id: 1,
            name: "Rowing Boat".to_string(),
            published: false,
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
            portion_size: 5,
            base_price: 250.0,
            market_group_id: Some(7),
        };

        assert_eq!(data.build, BUILD);
        assert_eq!(data.categories, HashMap::from([(1, category)]));
        assert_eq!(data.groups, HashMap::from([(10, group)]));
        assert_eq!(data.types, HashMap::from([(100, item)]));
    }

    #[test]
    fn numbers_left_out_get_the_usual_ones() {
        let line = r#"{"_key": 5, "groupID": 10, "name": {"en": "Oar"}, "portionSize": 1, "published": false}"#;
        let data = read_archive(&mut sde(BUILD, line)).unwrap();
        let item = &data.types[&5];

        assert_eq!(item.mass, 0.0);
        assert_eq!(item.volume, 0.0);
        assert_eq!(item.packaged_volume, 0.0);
        assert_eq!(item.capacity, 0.0);
        assert_eq!(item.radius, 1.0);
        assert_eq!(item.base_price, 0.0);
        assert_eq!(item.market_group_id, None);
    }

    #[test]
    fn the_zip_is_the_one_for_this_build() {
        assert!(ZIP_FILE.contains(&BUILD.to_string()));
        assert!(ADDRESS.ends_with(ZIP_FILE));
    }

    #[test]
    fn another_build_is_refused() {
        let error = read_archive(&mut sde(BUILD + 1, "")).unwrap_err();

        assert!(error.contains(&BUILD.to_string()), "{error}");
        assert!(error.contains(&(BUILD + 1).to_string()), "{error}");
    }

    #[test]
    fn a_bad_line_is_found_by_its_number() {
        let types = format!("{}\n{{\"_key\": 101}}\n", one_line(TYPE));
        let error = read_archive(&mut sde(BUILD, &types)).unwrap_err();

        assert!(error.contains("types.jsonl, line 2"), "{error}");
    }

    #[test]
    fn a_zip_of_something_else_is_an_error() {
        let mut other = archive(&[("holiday.txt", "photos".to_string())]);
        let error = read_archive(&mut other).unwrap_err();

        assert!(error.contains("_sde.jsonl"), "{error}");
    }
}
