//! The `config` service: lists of game data the client keeps for the whole session.

use wire::PyValue;

use crate::characters::saved;
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::character_details::{owner_columns, owner_row};
use crate::services::values::set;

pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetMultiOwnersEx" => owners(call, server),
        // Planets the client won't offer for planetary production. None until static data
        "GetBlackListedPlanets" => Answer::Result(set(vec![])),
        "GetOldStationData" => Answer::Result(PyValue::PyList(vec![])),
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
