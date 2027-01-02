//! The map's part of the SDE: regions, constellations, solar systems and stations.
//!
//! The SDE has no names for stations, so they're put together here the way the client does it:
//! where the station is, whose it is, and what it's for. For example, "Little Bay II - Moon 3 -
//! Boat Club Factory".

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::{Constellation, Position, Region, SolarSystem, Station};
use zip::ZipArchive;

use crate::{Name, read_lines};

#[derive(Deserialize)]
struct RegionLine {
    #[serde(rename = "_key")]
    id: i64,
    name: Name,
}

#[derive(Deserialize)]
struct ConstellationLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "regionID")]
    region_id: i64,
    name: Name,
}

#[derive(Deserialize)]
struct SolarSystemLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "constellationID")]
    constellation_id: i64,
    name: Name,
    #[serde(rename = "securityStatus")]
    security: f64,
}

#[derive(Deserialize)]
struct StationLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "solarSystemID")]
    solar_system_id: i64,
    #[serde(rename = "typeID")]
    type_id: i64,
    #[serde(rename = "ownerID")]
    owner_id: i64,
    #[serde(rename = "operationID")]
    operation_id: i64,
    /// The planet or moon it's at, or in one case the star.
    #[serde(rename = "orbitID")]
    orbit_id: i64,
    #[serde(rename = "useOperationName")]
    use_operation_name: bool,
    position: PositionLine,
}

#[derive(Deserialize)]
struct PositionLine {
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Deserialize)]
struct PlanetLine {
    #[serde(rename = "_key")]
    id: i64,
    /// Which planet it is, counting out from the star.
    #[serde(rename = "celestialIndex")]
    number: i64,
    /// Only a few have one, such as "New Caldari Prime".
    #[serde(rename = "uniqueName")]
    unique_name: Option<Name>,
}

#[derive(Deserialize)]
struct MoonLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "orbitID")]
    planet_id: i64,
    #[serde(rename = "orbitIndex")]
    number: i64,
    /// The planet's name is already in it.
    #[serde(rename = "uniqueName")]
    unique_name: Option<Name>,
}

#[derive(Deserialize)]
struct CorporationLine {
    #[serde(rename = "_key")]
    id: i64,
    name: Name,
}

#[derive(Deserialize)]
struct OperationLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "operationName")]
    name: Name,
}

/// What station names are made from. Each map goes by ID.
struct NameParts {
    planets: HashMap<i64, PlanetLine>,
    moons: HashMap<i64, MoonLine>,
    corporations: HashMap<i64, String>,
    operations: HashMap<i64, String>,
}

pub fn read_regions<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Region>, String> {
    let lines: Vec<RegionLine> = read_lines(archive, "mapRegions.jsonl")?;
    let mut regions = HashMap::new();

    for line in lines {
        let region = Region {
            id: line.id,
            name: line.name.en,
        };

        regions.insert(region.id, region);
    }

    Ok(regions)
}

pub fn read_constellations<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Constellation>, String> {
    let lines: Vec<ConstellationLine> = read_lines(archive, "mapConstellations.jsonl")?;
    let mut constellations = HashMap::new();

    for line in lines {
        let constellation = Constellation {
            id: line.id,
            region_id: line.region_id,
            name: line.name.en,
        };

        constellations.insert(constellation.id, constellation);
    }

    Ok(constellations)
}

pub fn read_solar_systems<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, SolarSystem>, String> {
    let lines: Vec<SolarSystemLine> = read_lines(archive, "mapSolarSystems.jsonl")?;
    let mut systems = HashMap::new();

    for line in lines {
        let system = SolarSystem {
            id: line.id,
            constellation_id: line.constellation_id,
            name: line.name.en,
            security: line.security,
        };

        systems.insert(system.id, system);
    }

    Ok(systems)
}

/// `systems` are the ones the stations are in, for their names.
pub fn read_stations<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    systems: &HashMap<i64, SolarSystem>,
) -> Result<HashMap<i64, Station>, String> {
    let lines: Vec<StationLine> = read_lines(archive, "npcStations.jsonl")?;
    let parts = read_name_parts(archive)?;
    let mut stations = HashMap::new();

    for line in lines {
        let name = station_name(&line, systems, &parts)?;

        let position = Position {
            x: line.position.x,
            y: line.position.y,
            z: line.position.z,
        };

        let station = Station {
            id: line.id,
            solar_system_id: line.solar_system_id,
            type_id: line.type_id,
            owner_id: line.owner_id,
            operation_id: line.operation_id,
            name,
            position,
        };

        stations.insert(station.id, station);
    }

    Ok(stations)
}

fn read_name_parts<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<NameParts, String> {
    let planet_lines: Vec<PlanetLine> = read_lines(archive, "mapPlanets.jsonl")?;
    let moon_lines: Vec<MoonLine> = read_lines(archive, "mapMoons.jsonl")?;
    let corporation_lines: Vec<CorporationLine> = read_lines(archive, "npcCorporations.jsonl")?;
    let operation_lines: Vec<OperationLine> = read_lines(archive, "stationOperations.jsonl")?;

    let mut planets = HashMap::new();
    let mut moons = HashMap::new();
    let mut corporations = HashMap::new();
    let mut operations = HashMap::new();

    for line in planet_lines {
        planets.insert(line.id, line);
    }

    for line in moon_lines {
        moons.insert(line.id, line);
    }

    for line in corporation_lines {
        corporations.insert(line.id, line.name.en);
    }

    for line in operation_lines {
        operations.insert(line.id, line.name.en);
    }

    Ok(NameParts {
        planets,
        moons,
        corporations,
        operations,
    })
}

fn station_name(
    station: &StationLine,
    systems: &HashMap<i64, SolarSystem>,
    parts: &NameParts,
) -> Result<String, String> {
    let id = station.id;

    let system = match systems.get(&station.solar_system_id) {
        Some(system) => &system.name,
        None => return Err(format!("station {id} has a system that doesn't exist")),
    };

    let owner = match parts.corporations.get(&station.owner_id) {
        Some(owner) => owner,
        None => return Err(format!("station {id} has an owner that doesn't exist")),
    };

    let place = place_name(station.orbit_id, system, parts)?;

    if !station.use_operation_name {
        return Ok(format!("{place} - {owner}"));
    }

    match parts.operations.get(&station.operation_id) {
        Some(operation) => Ok(format!("{place} - {owner} {operation}")),
        None => Err(format!("station {id} has an operation that doesn't exist")),
    }
}

/// The name of the planet or moon with this ID. Anything else is the star, which goes by the
/// solar system's name.
fn place_name(orbit_id: i64, system: &str, parts: &NameParts) -> Result<String, String> {
    if let Some(planet) = parts.planets.get(&orbit_id) {
        return Ok(planet_name(planet, system));
    }

    let moon = match parts.moons.get(&orbit_id) {
        Some(moon) => moon,
        None => return Ok(system.to_string()),
    };

    if let Some(name) = &moon.unique_name {
        return Ok(name.en.clone());
    }

    match parts.planets.get(&moon.planet_id) {
        Some(planet) => {
            let planet = planet_name(planet, system);
            Ok(format!("{planet} - Moon {}", moon.number))
        }
        None => Err(format!(
            "moon {} is at a planet that doesn't exist",
            moon.id
        )),
    }
}

fn planet_name(planet: &PlanetLine, system: &str) -> String {
    match &planet.unique_name {
        Some(name) => name.en.clone(),
        None => format!("{system} {}", roman(planet.number)),
    }
}

/// Planets are numbered in Roman numerals. None goes past 18, so this stops at 39.
fn roman(number: i64) -> String {
    let steps = [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut left = number;
    let mut out = String::new();

    for (value, letters) in steps {
        while left >= value {
            out.push_str(letters);
            left -= value;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;
    use std::io::Cursor;

    const REGION: &str = r#"{"_key": 2, "name": {"en": "The Lakes"}, "nebulaID": 1}"#;
    const CONSTELLATION: &str = r#"{"_key": 20, "regionID": 2, "name": {"en": "North Shore"}}"#;

    const SYSTEM: &str = r#"{"_key": 200, "constellationID": 20, "regionID": 2,
        "name": {"en": "Little Bay"}, "securityStatus": -0.25}"#;

    const PLANETS: &str = r#"{"_key": 300, "celestialIndex": 4}
{"_key": 301, "celestialIndex": 5, "uniqueName": {"en": "The Island"}}"#;

    const MOONS: &str = r#"{"_key": 400, "orbitID": 300, "orbitIndex": 3}
{"_key": 401, "orbitID": 301, "orbitIndex": 1}
{"_key": 402, "orbitID": 301, "orbitIndex": 2, "uniqueName": {"en": "The Island - Rock"}}"#;

    /// A map with one station, which is at `orbit_id`.
    fn map(orbit_id: i64, use_operation_name: bool) -> ZipArchive<Cursor<Vec<u8>>> {
        let station = format!(
            r#"{{"_key": 2000, "solarSystemID": 200, "typeID": 100, "ownerID": 5,
            "operationID": 6, "orbitID": {orbit_id}, "useOperationName": {use_operation_name},
            "position": {{"x": 1.5, "y": -2.5, "z": 3.5}}}}"#
        );

        archive(&[
            ("mapRegions.jsonl", REGION.to_string()),
            ("mapConstellations.jsonl", CONSTELLATION.to_string()),
            ("mapSolarSystems.jsonl", SYSTEM.replace('\n', " ")),
            ("npcStations.jsonl", station.replace('\n', " ")),
            ("mapPlanets.jsonl", PLANETS.to_string()),
            ("mapMoons.jsonl", MOONS.to_string()),
            (
                "npcCorporations.jsonl",
                r#"{"_key": 5, "name": {"en": "Boat Club"}}"#.to_string(),
            ),
            (
                "stationOperations.jsonl",
                r#"{"_key": 6, "operationName": {"en": "Factory"}}"#.to_string(),
            ),
        ])
    }

    fn name_at(orbit_id: i64) -> String {
        let mut archive = map(orbit_id, true);
        let systems = read_solar_systems(&mut archive).unwrap();
        let stations = read_stations(&mut archive, &systems).unwrap();

        stations[&2000].name.clone()
    }

    #[test]
    fn each_field_goes_where_it_should() {
        let mut archive = map(300, false);

        let regions = read_regions(&mut archive).unwrap();
        let constellations = read_constellations(&mut archive).unwrap();
        let systems = read_solar_systems(&mut archive).unwrap();
        let stations = read_stations(&mut archive, &systems).unwrap();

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
            name: "Little Bay IV - Boat Club".to_string(),
            position: Position {
                x: 1.5,
                y: -2.5,
                z: 3.5,
            },
        };

        assert_eq!(regions, HashMap::from([(2, region)]));
        assert_eq!(constellations, HashMap::from([(20, constellation)]));
        assert_eq!(systems, HashMap::from([(200, system)]));
        assert_eq!(stations, HashMap::from([(2000, station)]));
    }

    #[test]
    fn stations_are_named_after_where_they_are() {
        assert_eq!(name_at(300), "Little Bay IV - Boat Club Factory");
        assert_eq!(name_at(400), "Little Bay IV - Moon 3 - Boat Club Factory");
    }

    #[test]
    fn planets_and_moons_can_have_names_of_their_own() {
        assert_eq!(name_at(301), "The Island - Boat Club Factory");
        assert_eq!(name_at(401), "The Island - Moon 1 - Boat Club Factory");
        assert_eq!(name_at(402), "The Island - Rock - Boat Club Factory");
    }

    #[test]
    fn a_station_at_the_star_goes_by_the_system() {
        assert_eq!(name_at(999), "Little Bay - Boat Club Factory");
    }

    #[test]
    fn a_station_in_a_missing_system_is_an_error() {
        let error = read_stations(&mut map(300, true), &HashMap::new()).unwrap_err();

        assert!(error.contains("station 2000"), "{error}");
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(roman(1), "I");
        assert_eq!(roman(4), "IV");
        assert_eq!(roman(9), "IX");
        assert_eq!(roman(14), "XIV");
        assert_eq!(roman(18), "XVIII");
    }
}
