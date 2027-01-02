//! The SDE's races, bloodlines and schools.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::{Bloodline, Race, School};
use zip::ZipArchive;

use crate::{Name, read_lines};

#[derive(Deserialize)]
struct RaceLine {
    #[serde(rename = "_key")]
    id: i64,
    name: Name,
    #[serde(rename = "shipTypeID")]
    ship_type_id: Option<i64>,
    #[serde(default)]
    skills: Vec<SkillLine>,
}

#[derive(Deserialize)]
struct SkillLine {
    #[serde(rename = "_key")]
    type_id: i64,
    #[serde(rename = "_value")]
    level: i64,
}

#[derive(Deserialize)]
struct BloodlineLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "raceID")]
    race_id: i64,
    name: Name,
}

#[derive(Deserialize)]
struct SchoolLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "raceID")]
    race_id: i64,
    #[serde(rename = "corporationID")]
    corporation_id: i64,
    #[serde(rename = "startingStations", default)]
    stations: Vec<i64>,
    name: Name,
}

pub fn read_races<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Race>, String> {
    let lines: Vec<RaceLine> = read_lines(archive, "races.jsonl")?;
    let mut races = HashMap::new();

    for line in lines {
        let mut skills = BTreeMap::new();

        for skill in line.skills {
            skills.insert(skill.type_id, skill.level);
        }

        let race = Race {
            id: line.id,
            name: line.name.en,
            ship_type_id: line.ship_type_id,
            skills,
        };

        races.insert(race.id, race);
    }

    Ok(races)
}

pub fn read_bloodlines<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Bloodline>, String> {
    let lines: Vec<BloodlineLine> = read_lines(archive, "bloodlines.jsonl")?;
    let mut bloodlines = HashMap::new();

    for line in lines {
        let bloodline = Bloodline {
            id: line.id,
            race_id: line.race_id,
            name: line.name.en,
        };

        bloodlines.insert(bloodline.id, bloodline);
    }

    Ok(bloodlines)
}

pub fn read_schools<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, School>, String> {
    let lines: Vec<SchoolLine> = read_lines(archive, "schools.jsonl")?;
    let mut schools = HashMap::new();

    for line in lines {
        let school = School {
            id: line.id,
            race_id: line.race_id,
            corporation_id: line.corporation_id,
            // The first is always in high security space. Some of the others are in Pochven now
            station_id: line.stations.first().copied(),
            name: line.name.en,
        };

        schools.insert(school.id, school);
    }

    Ok(schools)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    #[test]
    fn each_field_goes_where_it_should() {
        let race = r#"{"_key": 2, "name": {"en": "Lakelander"}, "shipTypeID": 100, "iconID": 4, "skills": [{"_key": 102, "_value": 3}, {"_key": 103, "_value": 0}]}"#;
        let bloodline = r#"{"_key": 14, "raceID": 2, "name": {"en": "Rower"}, "corporationID": 9}"#;
        let school = r#"{"_key": 30, "raceID": 2, "corporationID": 5, "name": {"en": "Boat School"}, "startingStations": [2000, 2001]}"#;

        let mut sde = archive(&[
            ("races.jsonl", race.to_string()),
            ("bloodlines.jsonl", bloodline.to_string()),
            ("schools.jsonl", school.to_string()),
        ]);

        let race = Race {
            id: 2,
            name: "Lakelander".to_string(),
            ship_type_id: Some(100),
            skills: BTreeMap::from([(102, 3), (103, 0)]),
        };

        let bloodline = Bloodline {
            id: 14,
            race_id: 2,
            name: "Rower".to_string(),
        };

        let school = School {
            id: 30,
            race_id: 2,
            corporation_id: 5,
            station_id: Some(2000),
            name: "Boat School".to_string(),
        };

        assert_eq!(read_races(&mut sde).unwrap(), HashMap::from([(2, race)]));

        assert_eq!(
            read_bloodlines(&mut sde).unwrap(),
            HashMap::from([(14, bloodline)])
        );

        assert_eq!(
            read_schools(&mut sde).unwrap(),
            HashMap::from([(30, school)])
        );
    }

    #[test]
    fn ones_that_cannot_be_played_have_no_ship_or_station() {
        let race = r#"{"_key": 32, "name": {"en": "Pirate"}}"#;
        let school =
            r#"{"_key": 23, "raceID": 32, "corporationID": 5, "name": {"en": "Pirate School"}}"#;

        let mut sde = archive(&[
            ("races.jsonl", race.to_string()),
            ("schools.jsonl", school.to_string()),
        ]);

        assert_eq!(read_races(&mut sde).unwrap()[&32].ship_type_id, None);
        assert_eq!(read_schools(&mut sde).unwrap()[&23].station_id, None);
    }
}
