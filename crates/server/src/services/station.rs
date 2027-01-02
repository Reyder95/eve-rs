//! The station the character is docked in.

use wire::PyValue;

use crate::client::Server;
use crate::guests::{Event, Guest};
use crate::packet::Call;
use crate::services::fitting::ammo_info::Notice;
use crate::services::{Answer, Caller, map};

/// Answers for `station`, `stationSvc` and `corpStationMgr`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        // Whether the station's owner likes the character enough to let them use a service. Only
        // an error stops them
        "DoStandingCheckForStationService" => Answer::Result(PyValue::PyNone),
        "GetGuests" => guests(caller, server),
        "GetStationItemBits" => station_details(caller, server),
        "GetStation" => map::station(call, &server.game_data),
        // The solar systems held by alliances, for the map
        "GetAllianceSystems" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Everyone docked here, the player's own character too.
fn guests(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let guests = server.guests.list(character.station_id);

    Answer::Result(PyValue::PyList(guests.iter().map(guest_values).collect()))
}

/// The character, corporation, alliance and warring faction. There are no alliances or factions to
/// join yet.
fn guest_values(guest: &Guest) -> PyValue {
    PyValue::PyList(vec![
        PyValue::PyInteger(guest.character_id),
        PyValue::PyInteger(guest.corporation_id),
        PyValue::PyNone,
        PyValue::PyNone,
    ])
}

pub fn guest_notice(event: &Event) -> Notice {
    let (name, guest) = match event {
        Event::Arrived(guest) => ("OnCharNowInStation", guest),
        Event::Left(guest) => ("OnCharNoLongerInStation", guest),
    };

    (name, PyValue::PyTuple(vec![guest_values(guest)]))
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
    fn the_station_has_an_owner_an_operation_and_a_type() {
        assert_eq!(
            answer_in_game("stationSvc", "GetStationItemBits"),
            "(5, 2000, 6, 100)"
        );
    }

    #[test]
    fn everyone_can_use_the_stations_services() {
        let check = answer_in_game("corpStationMgr", "DoStandingCheckForStationService");

        assert_eq!(check, "None");
    }
}
