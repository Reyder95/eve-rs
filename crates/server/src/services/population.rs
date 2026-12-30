//! Whether a character's solar system has room for it.

use wire::PyValue;

use crate::characters::saved;
use crate::client::Server;
use crate::packet::Call;
use crate::services::character_details::find_location;
use crate::services::values::{integer_at, text};
use crate::services::{Answer, Caller};

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetCharacterLoadSlot" => load_slot(call, caller, server),
        _ => Answer::Unhandled,
    }
}

/// A place in the character's solar system. There's always room for now. When a system is full,
/// the client can offer others, which is why the answer goes by solar system.
fn load_slot(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let id = match integer_at(&call.args, 0) {
        Some(id) => id,
        None => return Answer::Unhandled,
    };

    let characters = match saved::for_account(&server.lock_database(), caller.account_id) {
        Ok(characters) => characters,
        Err(error) => {
            println!("Couldn't load character {id}: {error}");
            return Answer::Refused("The server couldn't load this character.".to_string());
        }
    };

    for character in characters {
        if character.id != id {
            continue;
        }

        let location = find_location(character.station_id, &server.game_data);

        let system_id = match location.solar_system_id {
            Some(system_id) => system_id,
            None => {
                println!(
                    "Character {id} is in station {}, which isn't in the game data",
                    character.station_id
                );

                return Answer::Refused("This character's station doesn't exist.".to_string());
            }
        };

        // The slot is a name for the place. The recording has a random one
        let slot = text(&format!("{id}-{system_id}"));
        let slots = PyValue::PyDict(vec![(PyValue::PyInteger(system_id), slot)]);

        return Answer::Result(slots);
    }

    Answer::Refused("This character doesn't exist.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;
    use crate::services::tests::{ACCOUNT_ID, call_to, caller, create_character, server};

    fn load_slot_for(server: &Server, id: i64) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(id)]),
            ..call_to("populationCap", "GetCharacterLoadSlot")
        };

        super::call(&call, &caller(), server)
    }

    #[test]
    fn the_slot_is_in_the_characters_solar_system() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");

        match load_slot_for(&server, id) {
            Answer::Result(slots) => {
                assert_eq!(slots.to_string(), "{200: b\"90000001-200\"}")
            }
            other => panic!("expected a slot, got {other:?}"),
        }
    }

    #[test]
    fn another_accounts_character_is_refused() {
        let server = server();
        let other = accounts::create(&server.lock_database(), "Crimson", b"hash", true).unwrap();
        let ann = create_character(&server.lock_database(), other.id, "Ann");

        assert_eq!(
            load_slot_for(&server, ann),
            Answer::Refused("This character doesn't exist.".to_string())
        );
    }
}
