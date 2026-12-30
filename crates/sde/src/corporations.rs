//! The SDE's corporations, which are the ones that aren't run by players.

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::Corporation;
use zip::ZipArchive;

use crate::{Name, read_lines};

#[derive(Deserialize)]
struct CorporationLine {
    #[serde(rename = "_key")]
    id: i64,
    name: Name,
    #[serde(rename = "factionID")]
    faction_id: Option<i64>,
    #[serde(rename = "stationID")]
    station_id: Option<i64>,
}

pub fn read<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Corporation>, String> {
    let lines: Vec<CorporationLine> = read_lines(archive, "npcCorporations.jsonl")?;
    let mut corporations = HashMap::new();

    for line in lines {
        let corporation = Corporation {
            id: line.id,
            name: line.name.en,
            faction_id: line.faction_id,
            headquarters_id: line.station_id,
        };

        corporations.insert(corporation.id, corporation);
    }

    Ok(corporations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    #[test]
    fn a_faction_and_headquarters_can_be_left_out() {
        let lines = r#"{"_key": 5, "name": {"en": "Boat Club"}, "factionID": 50, "stationID": 2000}
{"_key": 6, "name": {"en": "Raft Club"}}"#;

        let mut sde = archive(&[("npcCorporations.jsonl", lines.to_string())]);

        let boat_club = Corporation {
            id: 5,
            name: "Boat Club".to_string(),
            faction_id: Some(50),
            headquarters_id: Some(2000),
        };

        let raft_club = Corporation {
            id: 6,
            name: "Raft Club".to_string(),
            faction_id: None,
            headquarters_id: None,
        };

        let expected = HashMap::from([(5, boat_club), (6, raft_club)]);

        assert_eq!(read(&mut sde).unwrap(), expected);
    }
}
