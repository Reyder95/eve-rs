//! Moving items between the station's hangar and the cargo holds and bays of the ships in it.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Change, Item};
use crate::packet::Call;
use crate::services::fitting::ammo;
use crate::services::fitting::slots::Slot;
use crate::services::inventory::places::{
    Place, Problem, changed, check_room, find_item, find_place, is_ship, item_ids, refusal,
    refused, type_of, unit_volume,
};
use crate::services::values::{integer_at, integer_named};
use crate::services::{Answer, fitting};

/// Moves one item, or part of a stack: (item, where it is), with `qty` and `flag` by name. The
/// answer is the ID of what was moved.
pub fn add(call: &Call, character: &Character, server: &Server) -> Answer {
    let (place_id, item_id) = match (call.inventory, integer_at(&call.args, 0)) {
        (Some(place_id), Some(item_id)) => (place_id, item_id),
        _ => return Answer::Unhandled,
    };

    let quantity = integer_named(&call.kwargs, "qty");
    let flag = integer_named(&call.kwargs, "flag");
    let moves = [(item_id, quantity)];

    let result = move_items(
        &mut server.lock_database(),
        &server.game_data,
        character,
        &moves,
        place_id,
        flag,
    );

    match result {
        Ok(changes) => {
            // The last change is the item in its new place
            let moved = match changes.last() {
                Some(change) => PyValue::PyInteger(change.after.id),
                None => PyValue::PyNone,
            };

            Answer::Changed {
                result: moved,
                changes,
            }
        }
        Err(problem) => refusal(problem),
    }
}

/// Moves whole items: (list of items, where they are), with `flag` by name.
pub fn multi_add(call: &Call, character: &Character, server: &Server) -> Answer {
    let place_id = match call.inventory {
        Some(place_id) => place_id,
        None => return Answer::Unhandled,
    };

    let ids = match item_ids(&call.args, 0) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    let mut moves = Vec::new();

    for id in ids {
        moves.push((id, None));
    }

    let flag = integer_named(&call.kwargs, "flag");

    let result = move_items(
        &mut server.lock_database(),
        &server.game_data,
        character,
        &moves,
        place_id,
        flag,
    );

    changed(result)
}

/// Moves each item, by its ID and how many of it. None is the whole stack. When one can't be
/// moved, none of them are.
fn move_items(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    moves: &[(i64, Option<i64>)],
    place_id: i64,
    flag: Option<i64>,
) -> Result<Vec<Change>, Problem> {
    // Nothing is saved until the commit
    let transaction = database.transaction()?;

    let mut ids = Vec::new();

    for (item_id, _) in moves {
        ids.push(*item_id);
    }

    if fitting::is_fitting(&transaction, game_data, character, &ids, place_id, flag)? {
        let flag = flag.unwrap_or_default();
        let changes = fitting::fit(&transaction, game_data, character, &ids, place_id, flag)?;

        transaction.commit()?;
        return Ok(changes);
    }

    let place = find_place(&transaction, game_data, character, place_id, flag)?;
    let mut added_volume = 0.0;
    let mut changes = Vec::new();

    for (item_id, quantity) in moves {
        let item = find_item(&transaction, character, *item_id)?;
        let item_type = type_of(&item, game_data)?;
        let quantity = quantity.unwrap_or(item.quantity);

        if quantity < 1 || quantity > item.quantity {
            return Err(refused("This stack doesn't have that many items."));
        }

        if Slot::of_flag(item.flag_id) == Some(Slot::Rig) {
            return Err(refused(
                "Rigs can't be removed. They can only be destroyed.",
            ));
        }

        let already_there = place.holds(&item);

        if place.capacity.is_some() && !already_there {
            if item.assembled && is_ship(item_type, game_data) {
                return Err(refused("An assembled ship can't be put there."));
            }

            place.check_takes(item_type, game_data)?;
            added_volume += unit_volume(&item, item_type) * quantity as f64;
        }

        if quantity < item.quantity || !already_there {
            ammo::take_out(&transaction, character, &item, &mut changes)?;
            move_quantity(&transaction, &item, quantity, &place, &mut changes)?;
        }
    }

    check_room(&transaction, game_data, character, &place, added_volume)?;

    transaction.commit()?;
    Ok(changes)
}

/// Moves a whole item, or part of a stack as a new one. The moved item's change is the last one.
pub fn move_quantity(
    database: &Connection,
    item: &Item,
    quantity: i64,
    place: &Place,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<()> {
    if quantity >= item.quantity {
        let moved = items::change_location(database, item, place.id, place.flag_id)?;
        items::record(changes, moved);

        return Ok(());
    }

    let smaller = items::change_quantity(database, item, item.quantity - quantity)?;

    let part = items::create_stack(
        database,
        item.type_id,
        item.owner_id,
        place.id,
        place.flag_id,
        quantity,
    )?;

    items::record(changes, smaller);

    changes.push(Change {
        before: None,
        after: part,
    });

    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::Caller;
    use crate::services::tests::{ACCOUNT_ID, bob_in_game, call_to, create_character};
    use crate::services::values::text;

    pub const STATION_ID: i64 = 2000;

    /// It has room for 1.5 m³, and a rope takes up 0.5.
    pub const SHIP_ID: i64 = 1_000_000_000_001;
    const ROPE: i64 = 101;

    const FLEET_HANGAR: i64 = 155;
    const FUEL_BAY: i64 = 133;

    /// Bob with some rope in the hangar.
    pub fn bob_with_rope(quantity: i64) -> (Server, Caller, Item) {
        let (server, caller) = bob_in_game();
        let rope = give_rope(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, quantity);

        (server, caller, rope)
    }

    pub fn bob(caller: &Caller) -> &Character {
        caller.character.as_ref().unwrap()
    }

    pub fn give_rope(server: &Server, owner: i64, place: i64, flag: i64, quantity: i64) -> Item {
        items::create_stack(&server.lock_database(), ROPE, owner, place, flag, quantity).unwrap()
    }

    pub fn number(number: i64) -> PyValue {
        PyValue::PyInteger(number)
    }

    fn add_call(place_id: i64, item_id: i64, quantity: i64, flag: PyValue) -> Call {
        Call {
            args: PyValue::PyTuple(vec![number(item_id), number(STATION_ID)]),
            kwargs: PyValue::PyDict(vec![(text("qty"), number(quantity)), (text("flag"), flag)]),
            inventory: Some(place_id),
            ..call_to("invbroker", "Add")
        }
    }

    fn multi_add_call(place_id: i64, item_ids: &[i64], flag: i64) -> Call {
        let mut ids = Vec::new();

        for id in item_ids {
            ids.push(number(*id));
        }

        Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(ids), number(STATION_ID)]),
            kwargs: PyValue::PyDict(vec![(text("flag"), number(flag))]),
            inventory: Some(place_id),
            ..call_to("invbroker", "MultiAdd")
        }
    }

    pub fn ask(call: &Call, caller: &Caller, server: &Server) -> Answer {
        crate::services::call(call, caller, server)
    }

    pub fn changes(answer: Answer) -> Vec<Change> {
        match answer {
            Answer::Changed { changes, .. } => changes,
            other => panic!("expected changes, got {other:?}"),
        }
    }

    pub fn saved(server: &Server, id: i64) -> Item {
        items::find(&server.lock_database(), id).unwrap().unwrap()
    }

    pub fn refused_with(reason: &str) -> Answer {
        Answer::Refused(reason.to_string())
    }

    #[test]
    fn a_stack_moves_to_the_cargo_hold_and_back() {
        let (server, caller, rope) = bob_with_rope(3);

        let there = add_call(SHIP_ID, rope.id, 3, number(CARGO_FLAG));

        let in_cargo = Item {
            location_id: SHIP_ID,
            flag_id: CARGO_FLAG,
            ..rope.clone()
        };

        let expected = Answer::Changed {
            result: number(rope.id),
            changes: vec![Change {
                before: Some(rope.clone()),
                after: in_cargo.clone(),
            }],
        };

        assert_eq!(ask(&there, &caller, &server), expected);
        assert_eq!(saved(&server, rope.id), in_cargo);

        let back = add_call(STATION_ID, rope.id, 3, number(HANGAR_FLAG));

        assert_eq!(changes(ask(&back, &caller, &server)).len(), 1);
        assert_eq!(saved(&server, rope.id), rope);
    }

    #[test]
    fn part_of_a_stack_becomes_a_new_stack() {
        let (server, caller, rope) = bob_with_rope(10);

        let call = add_call(SHIP_ID, rope.id, 2, number(CARGO_FLAG));
        let changes = changes(ask(&call, &caller, &server));

        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].before, Some(rope.clone()));
        assert_eq!(changes[0].after.quantity, 8);
        assert_eq!(changes[1].before, None);
        assert_eq!(changes[1].after.quantity, 2);
        assert_eq!(changes[1].after.location_id, SHIP_ID);

        assert_eq!(saved(&server, rope.id), changes[0].after);
        assert_eq!(saved(&server, changes[1].after.id), changes[1].after);
    }

    #[test]
    fn a_full_cargo_hold_refuses_more() {
        let (server, caller, rope) = bob_with_rope(10);
        give_rope(&server, bob(&caller).id, SHIP_ID, CARGO_FLAG, 2);

        let call = add_call(SHIP_ID, rope.id, 2, number(CARGO_FLAG));

        let expected = Answer::NoSpace {
            available: 0.5,
            volume: 1.0,
        };

        assert_eq!(ask(&call, &caller, &server), expected);
        assert_eq!(saved(&server, rope.id), rope);

        // One more fits exactly
        let call = add_call(SHIP_ID, rope.id, 1, number(CARGO_FLAG));
        assert_eq!(changes(ask(&call, &caller, &server)).len(), 2);
    }

    #[test]
    fn a_bay_has_its_own_room_and_rules() {
        let (mut server, caller, rope) = bob_with_rope(10);
        let ship = server.game_data.attributes.get_mut(&100).unwrap();

        // Room for two ropes in the fleet hangar, and a fuel bay, which doesn't take rope
        ship.insert(912, 1.0);
        ship.insert(1549, 10.0);

        // What's in the cargo hold doesn't take up room in the bay
        give_rope(&server, bob(&caller).id, SHIP_ID, CARGO_FLAG, 3);

        let too_many = add_call(SHIP_ID, rope.id, 3, number(FLEET_HANGAR));
        let no_space = Answer::NoSpace {
            available: 1.0,
            volume: 1.5,
        };

        let fuel = add_call(SHIP_ID, rope.id, 1, number(FUEL_BAY));
        let wrong_kind = refused_with("Rope can't be put in this bay.");

        assert_eq!(ask(&too_many, &caller, &server), no_space);
        assert_eq!(ask(&fuel, &caller, &server), wrong_kind);
        assert_eq!(saved(&server, rope.id), rope);

        let call = add_call(SHIP_ID, rope.id, 2, number(FLEET_HANGAR));
        let changes = changes(ask(&call, &caller, &server));

        assert_eq!(changes[1].after.location_id, SHIP_ID);
        assert_eq!(changes[1].after.flag_id, FLEET_HANGAR);
    }

    #[test]
    fn many_items_move_together_or_not_at_all() {
        let (server, caller, rope) = bob_with_rope(1);
        let second = give_rope(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, 2);
        let third = give_rope(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, 1);

        let all = multi_add_call(SHIP_ID, &[rope.id, second.id, third.id], CARGO_FLAG);

        let expected = Answer::NoSpace {
            available: 1.5,
            volume: 2.0,
        };

        assert_eq!(ask(&all, &caller, &server), expected);
        assert_eq!(saved(&server, rope.id), rope);

        let two = multi_add_call(SHIP_ID, &[rope.id, second.id], CARGO_FLAG);

        assert_eq!(changes(ask(&two, &caller, &server)).len(), 2);
        assert_eq!(saved(&server, second.id).location_id, SHIP_ID);
    }

    #[test]
    fn moving_an_item_to_where_it_is_changes_nothing() {
        let (server, caller, rope) = bob_with_rope(3);
        let call = add_call(STATION_ID, rope.id, 3, PyValue::PyNone);

        let expected = Answer::Changed {
            result: PyValue::PyNone,
            changes: vec![],
        };

        assert_eq!(ask(&call, &caller, &server), expected);
    }

    #[test]
    fn some_items_and_places_are_refused() {
        let (server, caller, rope) = bob_with_rope(3);
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");
        let anns_rope = give_rope(&server, ann, STATION_ID, HANGAR_FLAG, 1);
        let far_rope = give_rope(&server, bob(&caller).id, 2001, HANGAR_FLAG, 1);

        let cargo = number(CARGO_FLAG);
        let someone_else = "This item belongs to someone else.";
        let not_yet = "Items can't be put there yet.";
        let too_many = "This stack doesn't have that many items.";

        let cases = [
            (SHIP_ID, anns_rope.id, 1, cargo.clone(), someone_else),
            (
                SHIP_ID,
                far_rope.id,
                1,
                cargo.clone(),
                "This item is somewhere else.",
            ),
            (SHIP_ID, rope.id, 4, cargo.clone(), too_many),
            (SHIP_ID, rope.id, 0, cargo.clone(), too_many),
            (SHIP_ID, rope.id, -1, cargo.clone(), too_many),
            (SHIP_ID, 5, 1, cargo.clone(), "This item doesn't exist."),
            (SHIP_ID, rope.id, 1, number(87), not_yet),
            (rope.id, rope.id, 1, number(0), not_yet),
            (
                SHIP_ID,
                SHIP_ID,
                1,
                cargo,
                "An assembled ship can't be put there.",
            ),
            (
                SHIP_ID,
                rope.id,
                1,
                number(FLEET_HANGAR),
                "This ship doesn't have that bay.",
            ),
        ];

        for (place_id, item_id, quantity, flag, reason) in cases {
            let call = add_call(place_id, item_id, quantity, flag);
            assert_eq!(ask(&call, &caller, &server), refused_with(reason));
        }

        assert_eq!(saved(&server, rope.id), rope);
    }
}
