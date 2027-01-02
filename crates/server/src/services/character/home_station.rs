//! The station a character wakes up in after losing its capsule. It can't be changed yet, so it's
//! the station new characters start in.

use static_data::Station;
use wire::PyValue;

use crate::characters::creation::starting_station;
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

/// `None` if nobody is in the game, or the station isn't in the game data.
fn find_home<'a>(caller: &Caller, server: &'a Server) -> Option<&'a Station> {
    let character = caller.character.as_ref()?;

    // The station the character is in, if the school no longer has one
    let station_id = match server.game_data.schools.get(&character.school_id) {
        Some(school) => starting_station(&server.game_data, school).unwrap_or(character.station_id),
        None => character.station_id,
    };

    server.game_data.stations.get(&station_id)
}

/// The home station as `charMgr` gives it, which has other names for the same fields. The map
/// can't load without it.
pub fn home_station_row(caller: &Caller, server: &Server) -> Answer {
    let station = match find_home(caller, server) {
        Some(station) => station,
        None => return Answer::Unhandled,
    };

    Answer::Result(key_val(vec![
        ("stationID", PyValue::PyInteger(station.id)),
        ("solarSystemID", PyValue::PyInteger(station.solar_system_id)),
        ("stationTypeID", PyValue::PyInteger(station.type_id)),
    ]))
}

fn home_station(caller: &Caller, server: &Server) -> Answer {
    let station = match find_home(caller, server) {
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

    #[test]
    fn the_map_can_find_home() {
        assert_eq!(
            answer_in_game("charMgr", "GetHomeStationRow"),
            "util.KeyVal({b\"stationID\": 2000, b\"solarSystemID\": 200, b\"stationTypeID\": 100})"
        );
    }
}
