//! Changes to a client's session: what the client knows about who the player is and where.
//!
//! The client doesn't decide any of this itself. It gets a list of what changed, each with the
//! old and the new value, and loads whatever goes with it. Being given a station is what makes
//! it load the hangar.

use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::handshake::{NODE_ID, Session, machonet_address};
use crate::services::character_details::{find_location, integer_or_none};
use crate::services::values::text;

const SESSION_CHANGE: i64 = 16;

/// Which of the corporation's wallets the player uses. 1000 is the main one.
const MAIN_WALLET: i64 = 1000;

/// The change for a character that enters the game, in the recording's order.
pub fn enter_game(session: &Session, character: &Character, game_data: &StaticData) -> PyValue {
    let location = find_location(character.station_id, game_data);

    let (faction_id, headquarters_id) = match game_data.corporations.get(&character.corporation_id)
    {
        Some(corporation) => (corporation.faction_id, corporation.headquarters_id),
        None => (None, None),
    };

    let values = [
        ("charid", Some(character.id)),
        ("corpid", Some(character.corporation_id)),
        ("genderID", Some(character.gender)),
        ("bloodlineID", Some(character.bloodline_id)),
        ("raceID", Some(character.race_id)),
        ("schoolID", Some(character.school_id)),
        ("factionid", faction_id),
        ("stationid", Some(character.station_id)),
        // These two stay the same in space, where the ones without a 2 change
        ("stationid2", Some(character.station_id)),
        ("solarsystemid2", location.solar_system_id),
        ("constellationid", location.constellation_id),
        ("regionid", location.region_id),
        ("shipid", character.ship_id),
        ("locationid", Some(character.station_id)),
        ("corpAccountKey", Some(MAIN_WALLET)),
        ("hqID", headquarters_id),
        // What the player may do in their corporation: nothing, in one that isn't run by players
        ("corprole", Some(0)),
        ("rolesAtAll", Some(0)),
        ("rolesAtBase", Some(0)),
        ("rolesAtHQ", Some(0)),
        ("rolesAtOther", Some(0)),
    ];

    let mut changes = Vec::new();

    for (name, value) in values {
        // Nothing is set before a character is picked, so every old value is None
        let change = PyValue::PyTuple(vec![PyValue::PyNone, integer_or_none(value)]);
        changes.push((text(name), change));
    }

    notification(session, changes)
}

/// The change for a character that boards another ship.
pub fn change_ship(session: &Session, old: Option<i64>, new: Option<i64>) -> PyValue {
    let change = PyValue::PyTuple(vec![integer_or_none(old), integer_or_none(new)]);

    notification(session, vec![(text("shipid"), change)])
}

/// The packet has the same fields as the others, but its payload isn't wrapped in a substream.
fn notification(session: &Session, changes: Vec<(PyValue, PyValue)>) -> PyValue {
    // The 0 was the same in every recording
    let changes = PyValue::PyTuple(vec![PyValue::PyInteger(0), PyValue::PyDict(changes)]);
    let nodes = PyValue::PyList(vec![PyValue::PyInteger(NODE_ID)]);

    let session_id = PyValue::PyInteger(session.session_id);
    let payload = PyValue::PyTuple(vec![session_id, changes, nodes]);

    let mut fields = vec![
        PyValue::PyInteger(SESSION_CHANGE),
        machonet_address(1, NODE_ID),
        machonet_address(2, session.client_id),
        PyValue::PyInteger(session.user_id),
        payload,
        PyValue::PyDict(vec![]),
    ];

    for _ in 0..8 {
        fields.push(PyValue::PyNone);
    }

    PyValue::PyObject {
        name: "carbon.common.script.net.machoNetPacket.SessionChangeNotification".to_string(),
        args: Box::new(PyValue::PyTuple(fields)),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    pub fn session() -> Session {
        Session {
            user_id: 505,
            client_id: 20000065450,
            session_id: 26971395421240,
            address: "127.0.0.1".to_string(),
            gm: false,
        }
    }

    #[test]
    fn entering_the_game_is_shaped_like_the_recording() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let bob = saved::find(&database, id).unwrap().unwrap();

        let expected = "carbon.common.script.net.machoNetPacket.SessionChangeNotification((16, \
            carbon.common.script.net.machoNetPacket.MachoAddress((1, 65450, None, None)), \
            carbon.common.script.net.machoNetPacket.MachoAddress((2, 20000065450, None, None)), \
            505, (26971395421240, (0, {b\"charid\": (None, 90000001), b\"corpid\": (None, 5), \
            b\"genderID\": (None, 0), b\"bloodlineID\": (None, 14), b\"raceID\": (None, 2), \
            b\"schoolID\": (None, 30), b\"factionid\": (None, 50), b\"stationid\": (None, 2000), \
            b\"stationid2\": (None, 2000), b\"solarsystemid2\": (None, 200), \
            b\"constellationid\": (None, 20), b\"regionid\": (None, 1), \
            b\"shipid\": (None, 1000000000001), b\"locationid\": (None, 2000), b\"corpAccountKey\": (None, 1000), \
            b\"hqID\": (None, 2001), b\"corprole\": (None, 0), b\"rolesAtAll\": (None, 0), \
            b\"rolesAtBase\": (None, 0), b\"rolesAtHQ\": (None, 0), \
            b\"rolesAtOther\": (None, 0)}), [65450]), {}, \
            None, None, None, None, None, None, None, None))";

        let change = enter_game(&session(), &bob, &game_data());

        assert_eq!(change.to_string(), expected);
        assert_eq!(wire::decode(&wire::encode(&change)).unwrap(), change);
    }
}
