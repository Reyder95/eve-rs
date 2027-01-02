//! The `blueprintManager` service, for the blueprints a player has.

use std::collections::{BTreeMap, HashMap};

use static_data::{StaticData, Station};
use wire::PyValue;

use crate::characters::wallet::BLUEPRINT_CATEGORY;
use crate::client::Server;
use crate::items::{self, Change, Item};
use crate::packet::Call;
use crate::services::character_details::integer_or_none;
use crate::services::inventory::rows::ASSEMBLED;
use crate::services::values::{integer_at, key_val, text};
use crate::services::{Answer, Caller};

/// The most blueprints the industry window lists.
const MOST_BLUEPRINTS: usize = 500;

/// The runs an original has left.
const UNLIMITED_RUNS: i64 = -1;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        // The client asks the first time it shows a blueprint. Without an answer, it can't show any
        // items from then on
        "GetLimits" => {
            let most = PyValue::PyInteger(MOST_BLUEPRINTS as i64);
            let limits = vec![(text("maxBlueprintResults"), most)];

            Answer::Result(PyValue::PyDict(limits))
        }
        "GetBlueprintData" => blueprint(call, caller, server),
        "GetBlueprintDataByOwner" => blueprints(call, caller, server),
        _ => Answer::Unhandled,
    }
}

/// The arguments of the `OnBlueprintsUpdated` that makes the client ask for its blueprints again. It
/// keeps them for 15 minutes otherwise. None if no blueprint changed.
pub fn update_notice(changes: &[Change], game_data: &StaticData) -> Option<PyValue> {
    let blueprint = changes
        .iter()
        .map(|change| &change.after)
        .find(|item| is_blueprint(item.type_id, game_data))?;

    let owner = PyValue::PyInteger(blueprint.owner_id);
    Some(PyValue::PyTuple(vec![owner]))
}

fn is_blueprint(type_id: i64, game_data: &StaticData) -> bool {
    let group = game_data
        .types
        .get(&type_id)
        .and_then(|item_type| game_data.groups.get(&item_type.group_id));

    group.is_some_and(|group| group.category_id == BLUEPRINT_CATEGORY)
}

/// The blueprints of an owner, in one facility or in all of them: (owner, facility or None). The
/// answer also has how many there are in each facility, whichever one was asked for.
fn blueprints(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(owner_id)) = (&caller.character, integer_at(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    // Corporations can't have any yet, and nobody can see another player's
    let owned = if owner_id == character.id {
        items::owned_by(&server.lock_database(), owner_id)
    } else {
        Ok(Vec::new())
    };

    match owned {
        Ok(items) => {
            let facility_id = integer_at(&call.args, 1);
            Answer::Result(list(&items, facility_id, &server.game_data))
        }
        Err(error) => {
            println!(
                "Couldn't load the blueprints of {}: {error}",
                character.name
            );
            Answer::Refused("The server couldn't load your blueprints.".to_string())
        }
    }
}

/// The blueprints among everything an owner has.
fn list(items: &[Item], facility_id: Option<i64>, game_data: &StaticData) -> PyValue {
    let by_id: HashMap<i64, &Item> = items.iter().map(|item| (item.id, item)).collect();

    let mut listed = Vec::new();
    let mut counts = BTreeMap::new();

    for item in items {
        if !is_blueprint(item.type_id, game_data) {
            continue;
        }

        let container = by_id.get(&item.location_id).copied();
        let station_id = find_station(item, container, game_data).map(|station| station.id);

        *counts.entry(station_id).or_insert(0) += 1;

        if facility_id.is_none() || facility_id == station_id {
            listed.push(details(item, container, game_data));
        }
    }

    // With counts but no blueprints, the client asks the player to pick a facility
    if facility_id.is_none() && listed.len() > MOST_BLUEPRINTS {
        listed.clear();
    }

    listed.truncate(MOST_BLUEPRINTS);

    let counts = counts
        .into_iter()
        .map(|(station_id, count)| (integer_or_none(station_id), PyValue::PyInteger(count)))
        .collect();

    PyValue::PyTuple(vec![PyValue::PyList(listed), PyValue::PyDict(counts)])
}

/// The station a blueprint is in, directly or inside something like a ship. None if that's inside
/// something too.
fn find_station<'a>(
    item: &Item,
    container: Option<&Item>,
    game_data: &'a StaticData,
) -> Option<&'a Station> {
    let station_id = container.map_or(item.location_id, |container| container.location_id);
    game_data.stations.get(&station_id)
}

/// One of the character's blueprints: (item).
fn blueprint(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(id)) = (&caller.character, integer_at(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    match find(id, character.id, server) {
        Ok(Some(details)) => Answer::Result(details),
        Ok(None) => Answer::Refused("You don't have this blueprint.".to_string()),
        Err(error) => {
            println!("Couldn't load blueprint {id}: {error}");
            Answer::Refused("The server couldn't load this blueprint.".to_string())
        }
    }
}

/// None if the character doesn't have it.
fn find(id: i64, character_id: i64, server: &Server) -> rusqlite::Result<Option<PyValue>> {
    let database = server.lock_database();

    let Some(item) = items::find(&database, id)?.filter(|item| item.owner_id == character_id)
    else {
        return Ok(None);
    };

    // None when it's directly in a station
    let container = items::find(&database, item.location_id)?;
    Ok(Some(details(&item, container.as_ref(), &server.game_data)))
}

/// Every blueprint is an original without research. Copies and research come with industry jobs.
fn details(item: &Item, container: Option<&Item>, game_data: &StaticData) -> PyValue {
    let station = find_station(item, container, game_data);

    let location_type_id = match container {
        Some(container) => Some(container.type_id),
        None => station.map(|station| station.type_id),
    };

    let quantity = if item.assembled {
        ASSEMBLED
    } else {
        item.quantity
    };

    key_val(vec![
        ("itemID", PyValue::PyInteger(item.id)),
        ("typeID", PyValue::PyInteger(item.type_id)),
        ("ownerID", PyValue::PyInteger(item.owner_id)),
        ("quantity", PyValue::PyInteger(quantity)),
        ("timeEfficiency", PyValue::PyInteger(0)),
        ("materialEfficiency", PyValue::PyInteger(0)),
        ("runs", PyValue::PyInteger(UNLIMITED_RUNS)),
        ("locationID", PyValue::PyInteger(item.location_id)),
        ("locationTypeID", integer_or_none(location_type_id)),
        // Which place in the station, such as the hangar, also when it's inside something there
        (
            "locationFlagID",
            PyValue::PyInteger(container.unwrap_or(item).flag_id),
        ),
        ("flagID", PyValue::PyInteger(item.flag_id)),
        // Where it could be used
        (
            "facilityID",
            integer_or_none(station.map(|station| station.id)),
        ),
        (
            "solarSystemID",
            integer_or_none(station.map(|station| station.solar_system_id)),
        ),
        // The job that's using it
        ("jobID", PyValue::PyNone),
        ("isImpounded", PyValue::PyBool(false)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};
    use crate::services::values::{argument, elements};

    fn ask_about(id: i64, caller: &Caller, server: &Server) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(id)]),
            ..call_to("blueprintManager", "GetBlueprintData")
        };

        super::call(&call, caller, server)
    }

    #[test]
    fn a_blueprint_says_where_it_is() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;

        let (ship, in_hangar, in_ship) = {
            let database = server.lock_database();
            let ship = items::create_assembled(&database, 100, bob, 2000, HANGAR_FLAG).unwrap();
            let hangar = items::create_stack(&database, 101, bob, 2000, HANGAR_FLAG, 3).unwrap();
            let cargo = items::create_assembled(&database, 101, bob, ship, CARGO_FLAG).unwrap();

            (ship, hangar.id, cargo)
        };

        let Answer::Result(in_hangar) = ask_about(in_hangar, &caller, &server) else {
            panic!("expected a result");
        };

        let Answer::Result(in_ship) = ask_about(in_ship, &caller, &server) else {
            panic!("expected a result");
        };

        assert_eq!(wire::decode(&wire::encode(&in_ship)).unwrap(), in_ship);

        let in_hangar = in_hangar.to_string();
        assert!(in_hangar.contains("b\"locationFlagID\": 4"));
        assert!(in_hangar.contains("b\"quantity\": 3"));
        assert!(in_hangar.contains("b\"locationID\": 2000, b\"locationTypeID\": 100"));
        assert!(in_hangar.contains("b\"facilityID\": 2000, b\"solarSystemID\": 200"));

        let in_ship = in_ship.to_string();
        assert!(in_ship.contains("b\"quantity\": -1"));
        assert!(in_ship.contains(&format!("b\"locationID\": {ship}")));
        assert!(in_ship.contains("b\"facilityID\": 2000"));
    }

    #[test]
    fn other_players_blueprints_are_refused() {
        let (server, caller) = bob_in_game();

        let id = {
            let database = server.lock_database();
            items::create_assembled(&database, 101, 999, 2000, HANGAR_FLAG).unwrap()
        };

        let theirs = ask_about(id, &caller, &server);
        let missing = ask_about(id + 1, &caller, &server);

        assert!(matches!(theirs, Answer::Refused(_)));
        assert_eq!(theirs, missing);
    }

    /// Bob, in a game where rope is a blueprint.
    fn bob_with_blueprints() -> (Server, Caller) {
        let (mut server, caller) = bob_in_game();
        let group = server.game_data.groups.get_mut(&11).unwrap();
        group.category_id = BLUEPRINT_CATEGORY;

        (server, caller)
    }

    /// How many blueprints are listed, and how many there are in each facility.
    fn listed(owner: i64, facility: PyValue, caller: &Caller, server: &Server) -> (usize, String) {
        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(owner), facility]),
            ..call_to("blueprintManager", "GetBlueprintDataByOwner")
        };

        let Answer::Result(answer) = super::call(&call, caller, server) else {
            panic!("expected a result");
        };

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);

        let blueprints = elements(argument(&answer, 0).unwrap());
        (blueprints.len(), argument(&answer, 1).unwrap().to_string())
    }

    #[test]
    fn blueprints_are_listed_by_facility() {
        let (server, caller) = bob_with_blueprints();
        let bob = caller.character.as_ref().unwrap().id;

        {
            let database = server.lock_database();
            let ship = items::create_assembled(&database, 100, bob, 2000, HANGAR_FLAG).unwrap();

            for (owner, location, flag) in [
                (bob, 2000, HANGAR_FLAG),
                (bob, ship, CARGO_FLAG),
                (bob, 777, HANGAR_FLAG),
                (999, 2000, HANGAR_FLAG),
            ] {
                items::create_assembled(&database, 101, owner, location, flag).unwrap();
            }
        }

        let counts = "{None: 1, 2000: 2}".to_string();
        let station = PyValue::PyInteger(2000);

        let all = listed(bob, PyValue::PyNone, &caller, &server);
        let in_station = listed(bob, station, &caller, &server);
        let theirs = listed(999, PyValue::PyNone, &caller, &server);

        assert_eq!(all, (3, counts.clone()));
        assert_eq!(in_station, (2, counts));
        assert_eq!(theirs, (0, "{}".to_string()));
    }

    #[test]
    fn too_many_blueprints_are_only_listed_by_facility() {
        let (server, caller) = bob_with_blueprints();
        let bob = caller.character.as_ref().unwrap().id;

        {
            let database = server.lock_database();

            for _ in 0..=MOST_BLUEPRINTS {
                items::create_assembled(&database, 101, bob, 2000, HANGAR_FLAG).unwrap();
            }
        }

        let all = listed(bob, PyValue::PyNone, &caller, &server);
        let in_station = listed(bob, PyValue::PyInteger(2000), &caller, &server);

        assert_eq!(all, (0, "{2000: 501}".to_string()));
        assert_eq!(in_station.0, MOST_BLUEPRINTS);
    }

    #[test]
    fn only_changed_blueprints_are_announced() {
        let (server, caller) = bob_with_blueprints();
        let bob = caller.character.as_ref().unwrap().id;

        let change = |type_id| Change {
            before: None,
            after: Item {
                id: 1,
                type_id,
                owner_id: bob,
                location_id: 2000,
                flag_id: HANGAR_FLAG,
                quantity: 1,
                assembled: false,
            },
        };

        let owner = PyValue::PyTuple(vec![PyValue::PyInteger(bob)]);
        let notice = update_notice(&[change(100), change(101)], &server.game_data);

        assert_eq!(notice, Some(owner));
        assert_eq!(update_notice(&[change(100)], &server.game_data), None);
    }

    #[test]
    fn there_is_a_limit() {
        let expected = "{b\"maxBlueprintResults\": 500}";

        assert_eq!(answer_in_game("blueprintManager", "GetLimits"), expected);
    }
}
