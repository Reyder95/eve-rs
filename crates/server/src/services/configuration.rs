//! The `config` service: lists of game data the client keeps for the whole session.

use wire::PyValue;

use crate::characters::{saved, ships};
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::character_details::{owner_columns, owner_row};
use crate::services::corporation_details::station_systems;
use crate::services::inventory::naming::location_values;
use crate::services::values::{set, text};

/// The ID of the whole map, which all the regions are in.
const NEW_EDEN: i64 = 9;

pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetMultiOwnersEx" => owners(call, server),
        "GetMultiLocationsEx" => locations(call, server),
        // Planets the client won't offer for planetary production. None until static data
        "GetBlackListedPlanets" => Answer::Result(set(vec![])),
        "GetOldStationData" => Answer::Result(PyValue::PyList(vec![])),
        "GetStationSolarSystemsByOwner" => station_systems(call, server),
        // Prices by item type. The client shows no estimate for a type that isn't here, and
        // there are none until static data brings each type's base price
        "GetAverageMarketPrices" => Answer::Result(PyValue::PyDict(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Names for a list of IDs: the columns, then a row for each. Only characters are known so far,
/// so other IDs are left out.
fn owners(call: &Call, server: &Server) -> Answer {
    let ids = match first_list(&call.args) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();
    let mut rows = Vec::new();

    for id in ids {
        let id = match id {
            PyValue::PyInteger(id) => *id,
            _ => continue,
        };

        match saved::find(&database, id) {
            Ok(Some(character)) => rows.push(owner_row(&character)),
            Ok(None) => println!("The client asked for the name of {id}, which is unknown"),
            Err(error) => println!("Couldn't load character {id}: {error}"),
        }
    }

    // The client can't read an answer without rows
    if rows.is_empty() {
        return Answer::Unhandled;
    }

    Answer::Result(PyValue::PyTuple(vec![
        owner_columns(),
        PyValue::PyTuple(rows),
    ]))
}

/// Names for a list of places, laid out like the owners. A ship is a place, since things can be
/// in it. The client has the names of stations and solar systems itself.
fn locations(call: &Call, server: &Server) -> Answer {
    let ids = match first_list(&call.args) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();
    let mut rows = Vec::new();

    for id in ids {
        let id = match id {
            PyValue::PyInteger(id) => *id,
            _ => continue,
        };

        // The map browser shows all of New Eden first
        if id == NEW_EDEN {
            rows.push(PyValue::PyTuple(location_values(id, "New Eden")));
            continue;
        }

        match ships::find_name(&database, &server.game_data, id) {
            Ok(Some(name)) => rows.push(PyValue::PyTuple(location_values(id, &name))),
            Ok(None) => println!("The client asked for the name of place {id}, which is unknown"),
            Err(error) => println!("Couldn't load the name of ship {id}: {error}"),
        }
    }

    if rows.is_empty() {
        return Answer::Unhandled;
    }

    let columns = PyValue::PyTuple(vec![
        text("locationID"),
        text("locationName"),
        text("solarSystemID"),
        text("x"),
        text("y"),
        text("z"),
        text("locationNameID"),
    ]);

    Answer::Result(PyValue::PyTuple(vec![columns, PyValue::PyTuple(rows)]))
}

fn first_list(args: &PyValue) -> Option<&[PyValue]> {
    let args = match args {
        PyValue::PyTuple(args) => args,
        _ => return None,
    };

    match args.first() {
        Some(PyValue::PyList(items)) => Some(items),
        Some(PyValue::PyTuple(items)) => Some(items),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, call_to, create_character, server};

    fn config_call(method: &str) -> Answer {
        super::call(&call_to("config", method), &server())
    }

    fn owners_of(server: &Server, ids: Vec<i64>) -> Answer {
        let mut list = Vec::new();

        for id in ids {
            list.push(PyValue::PyInteger(id));
        }

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(list)]),
            ..call_to("config", "GetMultiOwnersEx")
        };

        super::call(&call, server)
    }

    #[test]
    fn characters_have_names() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        // Shaped like the recording's #46
        let expected = "((b\"ownerID\", b\"ownerName\", b\"typeID\", b\"gender\", \
            b\"ownerNameID\"), ((90000001, b\"Bob\", 1386, 0, None), \
            (90000002, b\"Ann\", 1386, 0, None)))";

        match owners_of(&server, vec![bob, 5, ann]) {
            Answer::Result(answer) => assert_eq!(answer.to_string(), expected),
            other => panic!("expected the names, got {other:?}"),
        }
    }

    #[test]
    fn only_unknown_ids_are_unhandled() {
        assert_eq!(owners_of(&server(), vec![5]), Answer::Unhandled);
        assert_eq!(config_call("GetMultiOwnersEx"), Answer::Unhandled);
    }

    #[test]
    fn the_whole_map_has_a_name() {
        let ids = PyValue::PyList(vec![PyValue::PyInteger(NEW_EDEN)]);

        let call = Call {
            args: PyValue::PyTuple(vec![ids]),
            ..call_to("config", "GetMultiLocationsEx")
        };

        match super::call(&call, &server()) {
            Answer::Result(answer) => assert!(answer.to_string().contains("(9, \"New Eden\"")),
            other => panic!("expected the name, got {other:?}"),
        }
    }

    #[test]
    fn ships_have_names() {
        let server = server();
        create_character(&server.lock_database(), ACCOUNT_ID, "Bob");

        let ids = vec![
            PyValue::PyInteger(1_000_000_000_001),
            PyValue::PyInteger(1_000_000_000_002),
        ];

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(ids)]),
            ..call_to("config", "GetMultiLocationsEx")
        };

        let expected = "((b\"locationID\", b\"locationName\", b\"solarSystemID\", b\"x\", \
            b\"y\", b\"z\", b\"locationNameID\"), \
            ((1000000000001, \"Bob's Dinghy\", None, 0.0, 0.0, 0.0, None),))";

        match super::call(&call, &server) {
            Answer::Result(answer) => assert_eq!(answer.to_string(), expected),
            other => panic!("expected the names, got {other:?}"),
        }
    }

    #[test]
    fn no_planets_are_blacklisted() {
        assert_eq!(
            config_call("GetBlackListedPlanets"),
            Answer::Result(set(vec![]))
        );
    }

    #[test]
    fn there_is_no_old_station_data() {
        let expected = Answer::Result(PyValue::PyList(vec![]));

        assert_eq!(config_call("GetOldStationData"), expected);
    }

    #[test]
    fn there_are_no_market_prices() {
        let expected = Answer::Result(PyValue::PyDict(vec![]));

        assert_eq!(config_call("GetAverageMarketPrices"), expected);
    }
}
