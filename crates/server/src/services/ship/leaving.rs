//! Leaving a ship, which puts the character in a capsule.

use rusqlite::Connection;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::ships::{self, CAPSULE};
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::places::{Problem, find_item, refusal, refused};
use crate::services::values::integer_at;

/// Leaves the ship: (the ship). It stays in the hangar. The client gets the ID of the capsule.
pub fn leave_ship(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = match integer_at(&call.args, 0) {
        Some(ship_id) => ship_id,
        None => return Answer::Unhandled,
    };

    let capsule = match leave(&mut server.lock_database(), character, ship_id) {
        Ok(capsule) => capsule,
        Err(problem) => return refusal(problem),
    };

    let character = Character {
        ship_id: Some(capsule.id),
        ship_type_id: Some(capsule.type_id),
        ..character.clone()
    };

    let result = PyValue::PyInteger(capsule.id);

    let created = Change {
        before: None,
        after: capsule,
    };

    Answer::Boarded {
        character,
        created: vec![created],
        removed: Vec::new(),
        result,
    }
}

/// Makes a capsule in the hangar and puts the character in it.
fn leave(database: &mut Connection, character: &Character, ship_id: i64) -> Result<Item, Problem> {
    if character.ship_id != Some(ship_id) {
        return Err(refused("You aren't in this ship."));
    }

    let ship = find_item(database, character, ship_id)?;

    if ship.type_id == CAPSULE {
        return Err(refused("You can't leave your capsule."));
    }

    let transaction = database.transaction()?;

    let capsule_id = items::create_assembled(
        &transaction,
        CAPSULE,
        character.id,
        character.station_id,
        HANGAR_FLAG,
    )?;

    ships::board(&transaction, character.id, capsule_id)?;
    transaction.commit()?;

    Ok(Item {
        id: capsule_id,
        type_id: CAPSULE,
        owner_id: character.id,
        location_id: character.station_id,
        flag_id: HANGAR_FLAG,
        quantity: 1,
        assembled: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::services::Caller;
    use crate::services::tests::{bob_in_game, call_to};

    const SHIP_ID: i64 = 1_000_000_000_001;

    fn ship_call(method: &str, ship_id: i64) -> Call {
        Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(ship_id)]),
            ..call_to("ship", method)
        }
    }

    /// Leaves the ship. Returns the character afterwards, and their capsule.
    fn leave_first_ship(caller: &Caller, server: &Server) -> (Caller, Item) {
        let answer = crate::services::call(&ship_call("LeaveShip", SHIP_ID), caller, server);

        let (character, created) = match answer {
            Answer::Boarded {
                character, created, ..
            } => (character, created),
            other => panic!("expected a capsule, got {other:?}"),
        };

        assert_eq!(created.len(), 1);
        assert_eq!(created[0].before, None);

        let caller = Caller {
            character: Some(character),
            ..caller.clone()
        };

        (caller, created[0].after.clone())
    }

    #[test]
    fn leaving_puts_the_character_in_a_capsule() {
        let (server, caller) = bob_in_game();
        let (caller, capsule) = leave_first_ship(&caller, &server);

        let database = server.lock_database();
        let bob = caller.character.unwrap();

        assert_eq!(bob.ship_id, Some(capsule.id));
        assert_eq!(saved::find(&database, bob.id).unwrap(), Some(bob));
        assert_eq!(items::find(&database, capsule.id).unwrap(), Some(capsule));

        // The ship is still there
        assert!(items::find(&database, SHIP_ID).unwrap().is_some());
    }

    #[test]
    fn the_capsule_is_gone_after_boarding_a_ship() {
        let (server, caller) = bob_in_game();
        let (caller, capsule) = leave_first_ship(&caller, &server);

        let answer = crate::services::call(&ship_call("Board", SHIP_ID), &caller, &server);

        match answer {
            Answer::Boarded { removed, .. } => {
                assert_eq!(removed.len(), 1);
                assert_eq!(removed[0].before, Some(capsule.clone()));
            }
            other => panic!("expected a ship, got {other:?}"),
        }

        let database = server.lock_database();
        assert_eq!(items::find(&database, capsule.id).unwrap(), None);
    }

    #[test]
    fn boarding_the_capsule_again_keeps_it() {
        let (server, caller) = bob_in_game();
        let (caller, capsule) = leave_first_ship(&caller, &server);

        // A capsule's type isn't in the test's game data, so it's a ship type here
        let mut server = server;
        let dinghy = server.game_data.types[&100].clone();
        server.game_data.types.insert(CAPSULE, dinghy);

        let answer = crate::services::call(&ship_call("Board", capsule.id), &caller, &server);

        match answer {
            Answer::Boarded { removed, .. } => assert_eq!(removed, vec![]),
            other => panic!("expected the capsule, got {other:?}"),
        }
    }

    #[test]
    fn only_the_ship_the_character_is_in_can_be_left() {
        let (server, caller) = bob_in_game();
        let (caller, capsule) = leave_first_ship(&caller, &server);

        let cases = [
            (SHIP_ID, "You aren't in this ship."),
            (capsule.id, "You can't leave your capsule."),
        ];

        for (id, reason) in cases {
            let answer = crate::services::call(&ship_call("LeaveShip", id), &caller, &server);

            assert_eq!(answer, Answer::Refused(reason.to_string()));
        }
    }
}
