//! Unpacking ships, so they can be flown.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::ships;
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::naming::clean_name;
use crate::services::inventory::places::{
    Problem, find_item, is_ship, item_ids, refusal, refused, type_of,
};
use crate::services::values::{argument, text_named};

/// The group of the ships that are put together from subsystems.
const STRATEGIC_CRUISER: i64 = 963;

/// Assembles one ship from each stack in the list. The client gets the IDs of the ships back,
/// which aren't always the ones it sent: a ship that comes off a stack is a new item. For a single
/// ship, it also sends the name the player typed.
pub fn assemble_ships(call: &Call, character: &Character, server: &Server) -> Answer {
    // A ship with subsystems comes by itself, not in a list
    if let Some(PyValue::PyInteger(_)) = argument(&call.args, 0) {
        return refusal(needs_subsystems());
    }

    let ids = match item_ids(&call.args, 0) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    let name = text_named(&call.kwargs, "name").unwrap_or_default();

    let name = match clean_name(&name) {
        Ok(name) => name,
        Err(problem) => return refusal(problem),
    };

    let mut database = server.lock_database();
    let game_data = &server.game_data;

    let (ships, changes) = match assemble(&mut database, game_data, character, &ids, &name) {
        Ok(assembled) => assembled,
        Err(problem) => return refusal(problem),
    };

    // The client may still know the ship by the name it had before it was packaged
    let names = match names_of(&database, game_data, &ships) {
        Ok(names) => names,
        Err(error) => {
            println!("Couldn't load the names of the assembled ships: {error}");
            Vec::new()
        }
    };

    let mut ship_ids = Vec::new();

    for id in ships {
        ship_ids.push(PyValue::PyInteger(id));
    }

    Answer::Renamed {
        result: PyValue::PyList(ship_ids),
        names,
        changes,
    }
}

fn names_of(
    database: &Connection,
    game_data: &StaticData,
    ship_ids: &[i64],
) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut names = Vec::new();

    for id in ship_ids {
        if let Some(name) = ships::find_name(database, game_data, *id)? {
            names.push((*id, name));
        }
    }

    Ok(names)
}

/// The IDs of the assembled ships, and what changed. When one of them can't be assembled, none of
/// them are. The name is for a single ship, and an empty one leaves the ship without a name.
fn assemble(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ids: &[i64],
    name: &str,
) -> Result<(Vec<i64>, Vec<Change>), Problem> {
    let transaction = database.transaction()?;
    let mut ships = Vec::new();
    let mut changes = Vec::new();

    for id in ids {
        let item = find_item(&transaction, character, *id)?;
        check_can_assemble(&item, character, game_data)?;

        if item.quantity == 1 {
            let change = items::assemble(&transaction, &item)?;

            ships.push(item.id);
            items::record(&mut changes, change);
            continue;
        }

        let stack = items::change_quantity(&transaction, &item, item.quantity - 1)?;
        let ship = items::create_stack(
            &transaction,
            item.type_id,
            item.owner_id,
            item.location_id,
            item.flag_id,
            1,
        )?;

        let assembled = items::assemble(&transaction, &ship)?;

        ships.push(ship.id);
        items::record(&mut changes, stack);

        changes.push(Change {
            before: None,
            after: assembled.after,
        });
    }

    if ships.len() == 1 && !name.is_empty() {
        items::rename(&transaction, ships[0], name)?;
    }

    transaction.commit()?;
    Ok((ships, changes))
}

fn check_can_assemble(
    item: &Item,
    character: &Character,
    game_data: &StaticData,
) -> Result<(), Problem> {
    let item_type = type_of(item, game_data)?;

    if !is_ship(item_type, game_data) {
        return Err(refused("Only ships can be assembled."));
    }

    if item_type.group_id == STRATEGIC_CRUISER {
        return Err(needs_subsystems());
    }

    if item.assembled {
        return Err(refused("This ship is already assembled."));
    }

    if item.location_id != character.station_id || item.flag_id != HANGAR_FLAG {
        return Err(refused("Ships can only be assembled in the hangar."));
    }

    Ok(())
}

fn needs_subsystems() -> Problem {
    refused("Strategic Cruisers can't be assembled yet.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::CARGO_FLAG;
    use crate::services::tests::{bob_in_game, call_to};
    use crate::services::values::text;

    const DINGHY: i64 = 100;
    const ROPE: i64 = 101;
    const STATION_ID: i64 = 2000;
    const SHIP_ID: i64 = 1_000_000_000_001;

    fn assemble_call(ids: &[i64]) -> Call {
        let mut list = Vec::new();

        for id in ids {
            list.push(PyValue::PyInteger(*id));
        }

        Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(list)]),
            ..call_to("ship", "AssembleShip")
        }
    }

    #[test]
    fn a_packaged_ship_keeps_its_id() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();

        let packaged = items::create_stack(
            &server.lock_database(),
            DINGHY,
            bob.id,
            STATION_ID,
            HANGAR_FLAG,
            1,
        )
        .unwrap();

        let answer = crate::services::call(&assemble_call(&[packaged.id]), &caller, &server);
        let ship = items::find(&server.lock_database(), packaged.id).unwrap();

        let expected = Item {
            assembled: true,
            ..packaged.clone()
        };

        assert_eq!(ship, Some(expected.clone()));

        assert_eq!(
            answer,
            Answer::Renamed {
                result: PyValue::PyList(vec![PyValue::PyInteger(packaged.id)]),
                names: vec![(packaged.id, "Bob's Dinghy".to_string())],
                changes: vec![Change {
                    before: Some(packaged),
                    after: expected,
                }],
            }
        );
    }

    #[test]
    fn one_ship_comes_off_a_stack() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();
        let mut database = server.lock_database();

        let stack =
            items::create_stack(&database, DINGHY, bob.id, STATION_ID, HANGAR_FLAG, 3).unwrap();

        let (ships, changes) =
            assemble(&mut database, &server.game_data, bob, &[stack.id], "").unwrap();

        let ship = items::find(&database, ships[0]).unwrap().unwrap();
        let left = items::find(&database, stack.id).unwrap().unwrap();

        assert_eq!(ships.len(), 1);
        assert_ne!(ship.id, stack.id);
        assert!(ship.assembled);
        assert_eq!(ship.quantity, 1);
        assert_eq!(left.quantity, 2);
        assert!(!left.assembled);

        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].after, left);
        assert_eq!(changes[1].before, None);
        assert_eq!(changes[1].after, ship);
    }

    #[test]
    fn a_ship_gets_the_name_the_player_typed() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();

        let stack = items::create_stack(
            &server.lock_database(),
            DINGHY,
            bob.id,
            STATION_ID,
            HANGAR_FLAG,
            2,
        )
        .unwrap();

        let name = PyValue::PyUnicodeString("Boaty".to_string());

        let call = Call {
            kwargs: PyValue::PyDict(vec![(text("name"), name)]),
            ..assemble_call(&[stack.id])
        };

        let names = match crate::services::call(&call, &caller, &server) {
            Answer::Renamed { names, .. } => names,
            other => panic!("expected a named ship, got {other:?}"),
        };

        // The name is on the ship that came off the stack
        assert_eq!(names, vec![(stack.id + 1, "Boaty".to_string())]);

        let database = server.lock_database();
        assert_eq!(items::find_name(&database, stack.id).unwrap(), None);
    }

    #[test]
    fn some_items_cannot_be_assembled() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap();
        let mut database = server.lock_database();

        let good =
            items::create_stack(&database, DINGHY, bob.id, STATION_ID, HANGAR_FLAG, 1).unwrap();

        let rope =
            items::create_stack(&database, ROPE, bob.id, STATION_ID, HANGAR_FLAG, 1).unwrap();

        let in_cargo =
            items::create_stack(&database, DINGHY, bob.id, SHIP_ID, CARGO_FLAG, 1).unwrap();

        let cases = [
            (rope.id, "Only ships can be assembled."),
            (SHIP_ID, "This ship is already assembled."),
            (in_cargo.id, "Ships can only be assembled in the hangar."),
        ];

        for (id, reason) in cases {
            let result = assemble(&mut database, &server.game_data, bob, &[good.id, id], "");

            match result {
                Err(Problem::Refused(text)) => assert_eq!(text, reason),
                other => panic!("expected a refusal, got {other:?}"),
            }
        }

        // The good one in the same list stays packaged
        assert_eq!(items::find(&database, good.id).unwrap(), Some(good));
    }

    #[test]
    fn a_ship_with_subsystems_is_refused() {
        let (server, caller) = bob_in_game();

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(5)]),
            ..call_to("ship", "AssembleShip")
        };

        let refused = Answer::Refused("Strategic Cruisers can't be assembled yet.".to_string());

        assert_eq!(crate::services::call(&call, &caller, &server), refused);
    }
}
