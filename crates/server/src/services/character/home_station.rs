//! The station a character wakes up in after losing its capsule. It can't be changed yet, so it's
//! the station the character started in.

use wire::PyValue;

use crate::client::Server;
use crate::packet::Call;
use crate::services::values::key_val;
use crate::services::{Answer, Caller};

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "get_home_station" => home_station(caller, server),
        _ => Answer::Unhandled,
    }
}

fn home_station(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    // The station the character is in, if the school no longer has one
    let station_id = match server.game_data.schools.get(&character.school_id) {
        Some(school) => school.station_id.unwrap_or(character.station_id),
        None => character.station_id,
    };

    let station = match server.game_data.stations.get(&station_id) {
        Some(station) => station,
        None => return Answer::Unhandled,
    };

    Answer::Result(key_val(vec![
        ("id", PyValue::PyInteger(station.id)),
        ("type_id", PyValue::PyInteger(station.type_id)),
        (
            "solar_system_id",
            PyValue::PyInteger(station.solar_system_id),
        ),
        // True when the player's own choice can't be used anymore
        ("is_fallback", PyValue::PyBool(false)),
    ]))
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn home_is_where_the_character_started() {
        assert_eq!(
            answer_in_game("home_station", "get_home_station"),
            "util.KeyVal({b\"id\": 2000, b\"type_id\": 100, b\"solar_system_id\": 200, \
                b\"is_fallback\": False})"
        );
    }
}
