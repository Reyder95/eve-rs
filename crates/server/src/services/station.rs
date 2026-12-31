//! The station the character is docked in.

use wire::PyValue;

use crate::client::Server;
use crate::packet::Call;
use crate::services::{Answer, Caller};

/// Answers for `station` and `stationSvc`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetGuests" => guests(caller),
        "GetStationItemBits" => station_details(caller, server),
        // The solar systems held by alliances, for the map
        "GetAllianceSystems" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Who's docked here, each as (character, corporation, alliance, warring faction). Only the
/// player's own character is listed for now.
fn guests(caller: &Caller) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let guest = PyValue::PyList(vec![
        PyValue::PyInteger(character.id),
        PyValue::PyInteger(character.corporation_id),
        PyValue::PyNone,
        PyValue::PyNone,
    ]);

    Answer::Result(PyValue::PyList(vec![guest]))
}

/// The station's owner, ID, operation and type.
fn station_details(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let station = match server.game_data.stations.get(&character.station_id) {
        Some(station) => station,
        None => {
            println!(
                "Character {} is in station {}, which isn't in the game data",
                character.id, character.station_id
            );

            return Answer::Refused("This character's station doesn't exist.".to_string());
        }
    };

    Answer::Result(PyValue::PyTuple(vec![
        PyValue::PyInteger(station.owner_id),
        PyValue::PyInteger(station.id),
        PyValue::PyInteger(station.operation_id),
        PyValue::PyInteger(station.type_id),
    ]))
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn the_character_is_a_guest_of_their_station() {
        assert_eq!(
            answer_in_game("station", "GetGuests"),
            "[[90000001, 5, None, None]]"
        );

        assert_eq!(
            answer_in_game("stationSvc", "GetStationItemBits"),
            "(5, 2000, 6, 100)"
        );
    }
}
