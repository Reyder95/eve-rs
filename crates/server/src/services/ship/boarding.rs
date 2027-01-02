//! Moving the character to another ship.

use rusqlite::Connection;
use static_data::StaticData;

use crate::characters::saved::Character;
use crate::characters::{ships, skills};
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG, Item};
use crate::packet::Call;
use crate::services::inventory::places::{Problem, find_item, is_ship, refusal, refused, type_of};
use crate::services::values::integer_at;
use crate::services::{Answer, dogma, fitting};

/// Boards a ship: (the ship, the one the character is in now). The client gets the state of the
/// new ship back.
pub fn board_ship(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = match integer_at(&call.args, 0) {
        Some(ship_id) => ship_id,
        None => return Answer::Unhandled,
    };

    let mut database = server.lock_database();

    let levels = match skills::levels(&database, character.id) {
        Ok(levels) => levels,
        Err(error) => return refusal(Problem::Database(error)),
    };

    let (ship, removed) = match board(&mut database, &server.game_data, character, ship_id) {
        Ok(boarded) => boarded,
        Err(problem) => return refusal(problem),
    };

    let character = Character {
        ship_id: Some(ship.id),
        ship_type_id: Some(ship.type_id),
        ..character.clone()
    };

    let modules = match fitting::modules(&database, &ship) {
        Ok(modules) => modules,
        Err(error) => return refusal(Problem::Database(error)),
    };

    let stats = dogma::undamaged(&ship, &modules, &levels, &server.game_data);
    let result = dogma::state(&character, Some((&ship, &stats)), &modules);

    Answer::Boarded {
        character,
        created: Vec::new(),
        removed,
        result,
    }
}

/// Returns the ship, and what was removed: a capsule only exists while the character is in it.
fn board(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ship_id: i64,
) -> Result<(Item, Vec<Change>), Problem> {
    let ship = find_item(database, character, ship_id)?;
    let ship_type = type_of(&ship, game_data)?;

    if !is_ship(ship_type, game_data) {
        return Err(refused("Only ships can be boarded."));
    }

    if !ship.assembled {
        return Err(refused("This ship has to be assembled first."));
    }

    if ship.location_id != character.station_id || ship.flag_id != HANGAR_FLAG {
        return Err(refused("Only ships in the hangar can be boarded."));
    }

    if !skills::can_use(database, character.id, ship.type_id, game_data)? {
        return Err(refused("You don't have the skills to fly this ship."));
    }

    let transaction = database.transaction()?;
    let mut removed = Vec::new();

    ships::board(&transaction, character.id, ship.id)?;

    if let Some(capsule) = capsule_left(&transaction, character, ship.id)? {
        removed.push(items::remove(&transaction, &capsule)?);
    }

    transaction.commit()?;
    Ok((ship, removed))
}

/// The capsule the character was in before. None if it was a ship, or if it's the one they
/// boarded.
fn capsule_left(
    database: &Connection,
    character: &Character,
    new_ship_id: i64,
) -> rusqlite::Result<Option<Item>> {
    let old_ship_id = match character.ship_id {
        Some(old_ship_id) => old_ship_id,
        None => return Ok(None),
    };

    if old_ship_id == new_ship_id {
        return Ok(None);
    }

    let old_ship = match items::find(database, old_ship_id)? {
        Some(old_ship) => old_ship,
        None => return Ok(None),
    };

    if old_ship.type_id == ships::CAPSULE {
        Ok(Some(old_ship))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::services::tests::{bob_in_game, call_to};
    use wire::PyValue;

    const DINGHY: i64 = 100;
    const STATION_ID: i64 = 2000;
    const FIRST_SHIP: i64 = 1_000_000_000_001;

    fn board_call(ship_id: i64) -> Call {
        let args = vec![PyValue::PyInteger(ship_id), PyValue::PyInteger(FIRST_SHIP)];

        Call {
            args: PyValue::PyTuple(args),
            ..call_to("ship", "Board")
        }
    }

    fn give_ship(server: &Server, owner_id: i64) -> i64 {
        let database = server.lock_database();
        items::create_assembled(&database, DINGHY, owner_id, STATION_ID, HANGAR_FLAG).unwrap()
    }

    #[test]
    fn the_character_is_in_the_new_ship() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();
        let ship_id = give_ship(&server, bob.id);

        let answer = crate::services::call(&board_call(ship_id), &caller, &server);

        let (character, removed, result) = match answer {
            Answer::Boarded {
                character,
                removed,
                result,
                ..
            } => (character, removed, result),
            other => panic!("expected a new ship, got {other:?}"),
        };

        // The old ship stays in the hangar
        assert_eq!(removed, vec![]);

        let saved = saved::find(&server.lock_database(), bob.id).unwrap();

        assert_eq!(character.ship_id, Some(ship_id));
        assert_eq!(saved, Some(character));

        // The character and the new ship
        let result = result.to_string();
        let ship = format!("{ship_id}: Row(instanceID={ship_id}, ");

        assert!(result.starts_with("({90000001: Row("), "{result}");
        assert!(result.contains(&ship), "{result}");
    }

    #[test]
    fn some_ships_cannot_be_boarded() {
        let (mut server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();
        let ship_id = give_ship(&server, bob.id);
        let someone_elses = give_ship(&server, bob.id + 1);

        let packaged = items::create_stack(
            &server.lock_database(),
            DINGHY,
            bob.id,
            STATION_ID,
            HANGAR_FLAG,
            1,
        )
        .unwrap();

        // Bob has Rowing at level 3
        let dinghy = server.game_data.attributes.get_mut(&DINGHY).unwrap();
        dinghy.extend([(182, 102.0), (277, 4.0)]);

        let cases = [
            (someone_elses, "This item belongs to someone else."),
            (packaged.id, "This ship has to be assembled first."),
            (ship_id, "You don't have the skills to fly this ship."),
        ];

        for (id, reason) in cases {
            let answer = crate::services::call(&board_call(id), &caller, &server);

            assert_eq!(answer, Answer::Refused(reason.to_string()));
        }

        let saved = saved::find(&server.lock_database(), bob.id).unwrap();
        assert_eq!(saved.unwrap().ship_id, Some(FIRST_SHIP));
    }
}
