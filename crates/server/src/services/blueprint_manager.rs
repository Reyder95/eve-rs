//! The `blueprintManager` service, for the blueprints a player has.

use static_data::StaticData;
use wire::PyValue;

use crate::client::Server;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::character_details::integer_or_none;
use crate::services::inventory::rows::ASSEMBLED;
use crate::services::values::{integer_at, key_val, text};
use crate::services::{Answer, Caller};

/// The most blueprints the industry window lists.
const MOST_BLUEPRINTS: i64 = 500;

/// The runs an original has left.
const UNLIMITED_RUNS: i64 = -1;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        // The client asks the first time it shows a blueprint. Without an answer, it can't show any
        // items from then on
        "GetLimits" => {
            let most = PyValue::PyInteger(MOST_BLUEPRINTS);
            let limits = vec![(text("maxBlueprintResults"), most)];

            Answer::Result(PyValue::PyDict(limits))
        }
        "GetBlueprintData" => blueprint(call, caller, server),
        _ => Answer::Unhandled,
    }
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
    let station_id = container.map_or(item.location_id, |container| container.location_id);
    let station = game_data.stations.get(&station_id);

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
        // The place the item it's in has itself, such as the hangar
        (
            "locationFlagID",
            integer_or_none(container.map(|container| container.flag_id)),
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

    #[test]
    fn there_is_a_limit() {
        let expected = "{b\"maxBlueprintResults\": 500}";

        assert_eq!(answer_in_game("blueprintManager", "GetLimits"), expected);
    }
}
