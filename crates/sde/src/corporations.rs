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
    #[serde(rename = "tickerName")]
    ticker: String,
    #[serde(rename = "factionID")]
    faction_id: Option<i64>,
    #[serde(rename = "stationID")]
    station_id: Option<i64>,
    #[serde(rename = "ceoID")]
    ceo_id: Option<i64>,
    shares: i64,
    #[serde(rename = "taxRate")]
    tax_rate: f64,
    deleted: bool,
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
            ticker: line.ticker,
            faction_id: line.faction_id,
            headquarters_id: line.station_id,
            ceo_id: line.ceo_id,
            shares: line.shares,
            tax_rate: line.tax_rate,
            closed: line.deleted,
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
    fn a_faction_headquarters_and_ceo_can_be_left_out() {
        let lines = r#"{"_key": 5, "name": {"en": "Boat Club"}, "tickerName": "BOAT", "factionID": 50, "stationID": 2000, "ceoID": 3000, "shares": 1000, "taxRate": 0.25, "deleted": false}
{"_key": 6, "name": {"en": "Raft Club"}, "tickerName": "RAFT", "shares": 0, "taxRate": 0.0, "deleted": true}"#;

        let mut sde = archive(&[("npcCorporations.jsonl", lines.to_string())]);

        let boat_club = Corporation {
            id: 5,
            name: "Boat Club".to_string(),
            ticker: "BOAT".to_string(),
            faction_id: Some(50),
            headquarters_id: Some(2000),
            ceo_id: Some(3000),
            shares: 1000,
            tax_rate: 0.25,
            closed: false,
        };

        let raft_club = Corporation {
            id: 6,
            name: "Raft Club".to_string(),
            ticker: "RAFT".to_string(),
            faction_id: None,
            headquarters_id: None,
            ceo_id: None,
            shares: 0,
            tax_rate: 0.0,
            closed: true,
        };

        let expected = HashMap::from([(5, boat_club), (6, raft_club)]);

        assert_eq!(read(&mut sde).unwrap(), expected);
    }
}
