//! The Personal Assets window: what the character has in every station. What's inside their ships
//! isn't part of it.

use std::collections::{BTreeMap, HashSet};

use wire::{DbType, PyValue};

use crate::client::Server;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::inventory::containers::is_container;
use crate::services::inventory::rows::item_row;
use crate::services::values::{integer_at, table};
use crate::services::{Answer, Caller};

const STATION_COLUMNS: &[(&str, DbType)] = &[
    ("stationID", DbType::I8),
    ("solarSystemID", DbType::I8),
    ("typeID", DbType::I4),
    ("itemCount", DbType::I4),
];

/// The stations where the character has something, and how many items and stacks.
pub fn stations(caller: &Caller, server: &Server) -> Answer {
    let items = match in_stations(caller, server) {
        Ok(items) => items,
        Err(answer) => return *answer,
    };

    let mut counts = BTreeMap::new();

    for item in items {
        *counts.entry(item.location_id).or_insert(0) += 1;
    }

    let mut rows = Vec::new();

    for (station_id, count) in counts {
        if let Some(station) = server.game_data.stations.get(&station_id) {
            rows.push(vec![
                PyValue::PyInteger(station.id),
                PyValue::PyInteger(station.solar_system_id),
                PyValue::PyInteger(station.type_id),
                PyValue::PyInteger(count),
            ]);
        }
    }

    Answer::Result(table(STATION_COLUMNS, rows))
}

/// What the character has in one station: (station).
pub fn items_in_station(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(station_id) = integer_at(&call.args, 0) else {
        return Answer::Unhandled;
    };

    match in_stations(caller, server) {
        Ok(mut items) => {
            items.retain(|item| item.location_id == station_id);
            rows(&items, server)
        }
        Err(answer) => *answer,
    }
}

/// What the window's search looks through: what's in the stations, and in the containers there.
pub fn items_in_all_stations(caller: &Caller, server: &Server) -> Answer {
    let mut items = match owned(caller, server) {
        Ok(items) => items,
        Err(answer) => return *answer,
    };

    let stations = &server.game_data.stations;

    let containers: HashSet<i64> = items
        .iter()
        .filter(|item| stations.contains_key(&item.location_id))
        .filter(|item| {
            let item_type = server.game_data.types.get(&item.type_id);
            item_type.is_some_and(is_container)
        })
        .map(|item| item.id)
        .collect();

    items.retain(|item| {
        stations.contains_key(&item.location_id) || containers.contains(&item.location_id)
    });

    rows(&items, server)
}

/// Answers for `structureAssetSafety`, the window's Asset Safety tab: what was saved from destroyed
/// structures. Structures don't exist yet, so it's always empty.
pub fn safety(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetItemsInSafetyForCharacter" => Answer::Result(PyValue::PyList(vec![])),
        "GetItemsInSafetyForCorp" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The character's items that are directly in a station. The error is what to answer without them.
fn in_stations(caller: &Caller, server: &Server) -> Result<Vec<Item>, Box<Answer>> {
    let mut items = owned(caller, server)?;

    items.retain(|item| server.game_data.stations.contains_key(&item.location_id));
    Ok(items)
}

/// Everything the character has. The error is what to answer without it.
fn owned(caller: &Caller, server: &Server) -> Result<Vec<Item>, Box<Answer>> {
    let Some(character) = &caller.character else {
        return Err(Box::new(Answer::Unhandled));
    };

    match items::owned_by(&server.lock_database(), character.id) {
        Ok(items) => Ok(items),
        Err(error) => {
            println!("Couldn't load the items of {}: {error}", character.name);

            let reason = "The server couldn't load your assets.";
            Err(Box::new(Answer::Refused(reason.to_string())))
        }
    }
}

fn rows(items: &[Item], server: &Server) -> Answer {
    let rows = items.iter().map(|item| item_row(item, &server.game_data));
    Answer::Result(PyValue::PyList(rows.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, CONTAINER_FLAG, HANGAR_FLAG};
    use crate::services::inventory::containers::tests::bob_with_crate;
    use crate::services::tests::{
        ACCOUNT_ID, answer_in_game, bob_in_game, call_to, create_character,
    };

    const ROPE: i64 = 101;
    const SHIP_ID: i64 = 1_000_000_000_001;
    const STATION_ID: i64 = 2000;
    const OTHER_STATION_ID: i64 = 2001;

    /// Bob, with a ship and rope in one station, rope in another, and more in his ship. Ann has
    /// some there too.
    fn bob_with_assets() -> (Server, Caller) {
        let (mut server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;

        let mut other = server.game_data.stations[&STATION_ID].clone();
        other.id = OTHER_STATION_ID;
        server.game_data.stations.insert(other.id, other);

        {
            let database = server.lock_database();
            let ann = create_character(&database, ACCOUNT_ID, "Ann");

            for (owner, place, flag) in [
                (bob, STATION_ID, HANGAR_FLAG),
                (bob, OTHER_STATION_ID, HANGAR_FLAG),
                (bob, SHIP_ID, CARGO_FLAG),
                (ann, OTHER_STATION_ID, HANGAR_FLAG),
            ] {
                items::create_stack(&database, ROPE, owner, place, flag, 5).unwrap();
            }
        }

        (server, caller)
    }

    fn ask(method: &str, args: Vec<PyValue>) -> PyValue {
        let (server, caller) = bob_with_assets();

        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("charMgr", method)
        };

        match crate::services::call(&call, &caller, &server) {
            Answer::Result(answer) => answer,
            other => panic!("expected a result, got {other:?}"),
        }
    }

    fn count(answer: &PyValue) -> usize {
        match answer {
            PyValue::PyList(rows) => rows.len(),
            other => panic!("expected a list, got {other}"),
        }
    }

    #[test]
    fn stations_are_listed_with_their_items() {
        let answer = ask("ListStations", vec![]);
        let listed = answer.to_string();

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
        assert!(listed.contains("stationID=2000, solarSystemID=200, typeID=100, itemCount=2"));
        assert!(listed.contains("stationID=2001, solarSystemID=200, typeID=100, itemCount=1"));
    }

    #[test]
    fn items_are_listed_by_station() {
        let here = ask("ListStationItems", vec![PyValue::PyInteger(STATION_ID)]);
        let there = ask(
            "ListStationItems",
            vec![PyValue::PyInteger(OTHER_STATION_ID)],
        );

        assert_eq!(count(&here), 2);
        assert_eq!(count(&there), 1);
    }

    #[test]
    fn the_search_covers_every_station_but_not_ships() {
        assert_eq!(count(&ask("ListIncludingContainers", vec![])), 3);
    }

    #[test]
    fn the_search_covers_containers() {
        let (server, caller, _, crate_id) = bob_with_crate(1);
        let bob = caller.character.as_ref().unwrap().id;

        items::create_stack(
            &server.lock_database(),
            ROPE,
            bob,
            crate_id,
            CONTAINER_FLAG,
            5,
        )
        .unwrap();

        let Answer::Result(found) = items_in_all_stations(&caller, &server) else {
            panic!("expected a result");
        };

        // The ship, the rope, the crate, and the rope in the crate
        assert_eq!(count(&found), 4);
    }

    #[test]
    fn nothing_is_in_asset_safety() {
        for method in ["GetItemsInSafetyForCharacter", "GetItemsInSafetyForCorp"] {
            assert_eq!(answer_in_game("structureAssetSafety", method), "[]");
        }
    }
}
