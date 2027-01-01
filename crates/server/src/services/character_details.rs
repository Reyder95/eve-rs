//! A character the way the client reads it.

use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::training::Entry;
use crate::characters::wallet::to_isk;
use crate::clock;
use crate::services::values::{key_val, text};

/// Where a character is, from the station up.
pub struct Location {
    pub solar_system_id: Option<i64>,
    pub constellation_id: Option<i64>,
    pub region_id: Option<i64>,
}

/// What the character selection screen shows about one character. The fields and their order are
/// the recording's. The balance is in cents, and the finished skills are those since the character
/// was last played.
pub fn selection_details(
    character: &Character,
    ship_name: &str,
    balance: i64,
    queue: &[Entry],
    finished_skills: usize,
    game_data: &StaticData,
) -> PyValue {
    let location = find_location(character.station_id, game_data);
    let type_id = character_type(character.bloodline_id);
    let left = clock::from_unix_seconds(character.left_at);

    let mut fields = vec![
        ("characterID", PyValue::PyInteger(character.id)),
        ("characterName", text(&character.name)),
        // Set while a character is waiting to be deleted
        ("deletePrepareDateTime", PyValue::PyNone),
        ("gender", PyValue::PyInteger(character.gender)),
        ("typeID", PyValue::PyInteger(type_id)),
        ("raceID", PyValue::PyInteger(character.race_id)),
        ("bloodlineID", PyValue::PyInteger(character.bloodline_id)),
        ("ancestryID", PyValue::PyInteger(character.ancestry_id)),
        ("schoolID", PyValue::PyInteger(character.school_id)),
        (
            "corporationID",
            PyValue::PyInteger(character.corporation_id),
        ),
        ("allianceID", PyValue::PyNone),
        ("factionID", PyValue::PyNone),
        ("stationID", PyValue::PyInteger(character.station_id)),
        ("solarSystemID", integer_or_none(location.solar_system_id)),
        (
            "constellationID",
            integer_or_none(location.constellation_id),
        ),
        ("regionID", integer_or_none(location.region_id)),
        ("balance", PyValue::PyFloat(to_isk(balance))),
        // Characters don't have PLEX, mail or standings yet
        ("plexBalance", PyValue::PyInteger(0)),
        ("balanceChange", PyValue::PyFloat(0.0)),
        ("skillPoints", PyValue::PyInteger(character.skill_points)),
        ("shipTypeID", integer_or_none(character.ship_type_id)),
        ("shipName", PyValue::PyUnicodeString(ship_name.to_string())),
        ("securityRating", PyValue::PyFloat(0.0)),
        ("securityStatus", PyValue::PyFloat(0.0)),
        ("title", text("")),
        ("unreadMailCount", PyValue::PyInteger(0)),
        // 0 is a finished appearance. Other values send the player to change it
        ("paperdollState", PyValue::PyInteger(0)),
        ("lockTypeID", PyValue::PyNone),
        ("logoffDate", PyValue::PyInteger(left)),
    ];

    let finished = PyValue::PyInteger(finished_skills as i64);

    fields.extend(training_details(queue));
    fields.push(("finishedSkills", finished));

    key_val(fields)
}

/// The skill that's training and when the whole queue is done. All of them are None while nothing
/// is training, which includes a paused queue.
fn training_details(queue: &[Entry]) -> Vec<(&'static str, PyValue)> {
    let mut skill = None;
    let mut start = None;
    let mut end = None;
    let mut queue_end = None;

    let times = match queue.first() {
        Some(first) => first.times,
        None => None,
    };

    if let Some(times) = times {
        skill = queue.first();
        start = Some(clock::from_unix_seconds(times.start));
        end = Some(clock::from_unix_seconds(times.end));
    }

    if let Some(last) = queue.last() {
        queue_end = last.times.map(|times| clock::from_unix_seconds(times.end));
    }

    vec![
        ("skillTypeID", integer_or_none(skill.map(|it| it.type_id))),
        ("toLevel", integer_or_none(skill.map(|it| it.level))),
        ("trainingStartTime", integer_or_none(start)),
        ("trainingEndTime", integer_or_none(end)),
        ("queueEndTime", integer_or_none(queue_end)),
        ("finishSP", integer_or_none(skill.map(|it| it.end_points))),
        (
            "trainedSP",
            integer_or_none(skill.map(|it| it.start_points)),
        ),
    ]
}

/// The names of the values in an owner row.
pub fn owner_columns() -> PyValue {
    PyValue::PyTuple(vec![
        text("ownerID"),
        text("ownerName"),
        text("typeID"),
        text("gender"),
        text("ownerNameID"),
    ])
}

/// The name and kind of a character. Corporations have rows like this too, which is why the
/// client says "owner".
pub fn owner_row(character: &Character) -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyInteger(character.id),
        text(&character.name),
        PyValue::PyInteger(character_type(character.bloodline_id)),
        PyValue::PyInteger(character.gender),
        // For names that are translated, which a player's isn't
        PyValue::PyNone,
    ])
}

/// Every character is an item too, and its type goes by its bloodline. The game data doesn't
/// say which is which.
pub fn character_type(bloodline_id: i64) -> i64 {
    match bloodline_id {
        1 => 1373,
        2 => 1374,
        3 => 1375,
        4 => 1376,
        5 => 1377,
        6 => 1378,
        7 => 1379,
        8 => 1380,
        11 => 1383,
        12 => 1384,
        13 => 1385,
        14 => 1386,
        // The type that's just called "CharacterType"
        _ => 1373,
    }
}

pub fn find_location(station_id: i64, game_data: &StaticData) -> Location {
    let mut location = Location {
        solar_system_id: None,
        constellation_id: None,
        region_id: None,
    };

    if let Some(station) = game_data.stations.get(&station_id) {
        location.solar_system_id = Some(station.solar_system_id);

        if let Some(system) = game_data.solar_systems.get(&station.solar_system_id) {
            location.constellation_id = Some(system.constellation_id);

            if let Some(constellation) = game_data.constellations.get(&system.constellation_id) {
                location.region_id = Some(constellation.region_id);
            }
        }
    }

    location
}

pub fn integer_or_none(number: Option<i64>) -> PyValue {
    match number {
        Some(number) => PyValue::PyInteger(number),
        None => PyValue::PyNone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::training::Times;
    use crate::services::tests::game_data;

    fn bob() -> Character {
        Character {
            id: 90_000_001,
            name: "Bob".to_string(),
            race_id: 2,
            bloodline_id: 14,
            gender: 0,
            ancestry_id: 64,
            school_id: 30,
            corporation_id: 5,
            station_id: 2000,
            ship_id: Some(1_000_000_000_001),
            ship_type_id: Some(100),
            created_at: 0,
            skill_points: 16_000,
            left_at: 10,
        }
    }

    #[test]
    fn the_details_are_in_the_recordings_order() {
        let expected = "util.KeyVal({b\"characterID\": 90000001, b\"characterName\": b\"Bob\", \
            b\"deletePrepareDateTime\": None, b\"gender\": 0, b\"typeID\": 1386, b\"raceID\": 2, \
            b\"bloodlineID\": 14, b\"ancestryID\": 64, b\"schoolID\": 30, b\"corporationID\": 5, \
            b\"allianceID\": None, b\"factionID\": None, b\"stationID\": 2000, \
            b\"solarSystemID\": 200, b\"constellationID\": 20, b\"regionID\": 1, \
            b\"balance\": 1234.5, b\"plexBalance\": 0, b\"balanceChange\": 0.0, \
            b\"skillPoints\": 16000, b\"shipTypeID\": 100, b\"shipName\": \"Bob's Dinghy\", \
            b\"securityRating\": 0.0, b\"securityStatus\": 0.0, b\"title\": b\"\", \
            b\"unreadMailCount\": 0, b\"paperdollState\": 0, b\"lockTypeID\": None, \
            b\"logoffDate\": 116444736100000000, b\"skillTypeID\": None, b\"toLevel\": None, \
            b\"trainingStartTime\": None, b\"trainingEndTime\": None, b\"queueEndTime\": None, \
            b\"finishSP\": None, b\"trainedSP\": None, b\"finishedSkills\": 2})";

        let details = selection_details(&bob(), "Bob's Dinghy", 123_450, &[], 2, &game_data());

        assert_eq!(details.to_string(), expected);
    }

    #[test]
    fn the_details_have_the_skill_that_is_training() {
        let entry = |level, start_points, end_points, start, end| Entry {
            type_id: 103,
            level,
            start_points,
            end_points,
            times: Some(Times { start, end }),
        };

        let mut queue = vec![entry(1, 0, 250, 0, 500), entry(2, 250, 1415, 500, 2830)];

        let training = "b\"skillTypeID\": 103, b\"toLevel\": 1, \
            b\"trainingStartTime\": 116444736000000000, b\"trainingEndTime\": 116444741000000000, \
            b\"queueEndTime\": 116444764300000000, b\"finishSP\": 250, b\"trainedSP\": 0, ";

        let details = selection_details(&bob(), "Boaty", 0, &queue, 0, &game_data());
        assert!(details.to_string().contains(training), "{details}");

        for entry in &mut queue {
            entry.times = None;
        }

        // Paused is the same as an empty queue
        assert_eq!(training_details(&queue), training_details(&[]));
    }

    #[test]
    fn a_station_that_no_longer_exists_has_no_location() {
        let location = find_location(99, &game_data());

        assert_eq!(location.solar_system_id, None);
        assert_eq!(location.constellation_id, None);
        assert_eq!(location.region_id, None);
    }

    #[test]
    fn an_owner_row_matches_its_columns() {
        assert_eq!(
            owner_columns().to_string(),
            "(b\"ownerID\", b\"ownerName\", b\"typeID\", b\"gender\", b\"ownerNameID\")"
        );

        assert_eq!(
            owner_row(&bob()).to_string(),
            "(90000001, b\"Bob\", 1386, 0, None)"
        );
    }
}
