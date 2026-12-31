//! Putting stacks of the same item together, and splitting them.

use std::collections::HashMap;

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Change, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::places::{
    Problem, changed, check_room, find_item, find_place, refused, type_of, unit_volume,
};
use crate::services::values::{argument, integer_at, integer_named};

/// How many items go from one stack to another.
struct Merge {
    from: i64,
    to: i64,
    /// None is all of them.
    quantity: Option<i64>,
}

/// Puts stacks on top of others: (list of (from, to, quantity), where they are).
pub fn multi_merge(call: &Call, character: &Character, server: &Server) -> Answer {
    let merges = match read_merges(&call.args) {
        Some(merges) => merges,
        None => return Answer::Unhandled,
    };

    let result = merge(
        &mut server.lock_database(),
        &server.game_data,
        character,
        &merges,
    );

    changed(result)
}

/// Puts every stack in the bound inventory with the others of its type. The flag is the first
/// argument or by name.
pub fn stack_all(call: &Call, character: &Character, server: &Server) -> Answer {
    let place_id = match call.inventory {
        Some(place_id) => place_id,
        None => return Answer::Unhandled,
    };

    let flag = match integer_at(&call.args, 0) {
        Some(flag) => Some(flag),
        None => integer_named(&call.kwargs, "flag"),
    };

    let result = merge_all(
        &mut server.lock_database(),
        &server.game_data,
        character,
        place_id,
        flag,
    );

    changed(result)
}

/// Takes part of a stack into a new one beside it: (station, item, quantity, owner).
pub fn split_stack(call: &Call, character: &Character, server: &Server) -> Answer {
    let item_id = integer_at(&call.args, 1);
    let quantity = integer_at(&call.args, 2);

    let (item_id, quantity) = match (item_id, quantity) {
        (Some(item_id), Some(quantity)) => (item_id, quantity),
        _ => return Answer::Unhandled,
    };

    let result = split(&mut server.lock_database(), character, item_id, quantity);

    changed(result)
}

fn read_merges(args: &PyValue) -> Option<Vec<Merge>> {
    let values = match argument(args, 0) {
        Some(PyValue::PyList(values)) => values,
        _ => return None,
    };

    let mut merges = Vec::new();

    for value in values {
        merges.push(Merge {
            from: integer_at(value, 0)?,
            to: integer_at(value, 1)?,
            quantity: integer_at(value, 2),
        });
    }

    Some(merges)
}

/// When one of them can't be done, none of them are.
fn merge(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    merges: &[Merge],
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let mut changes = Vec::new();

    for merge in merges {
        let from = find_item(&transaction, character, merge.from)?;
        let to = find_item(&transaction, character, merge.to)?;
        let quantity = merge.quantity.unwrap_or(from.quantity);

        if from.id == to.id || from.type_id != to.type_id || from.assembled || to.assembled {
            return Err(refused("These items can't be stacked."));
        }

        if quantity < 1 || quantity > from.quantity {
            return Err(refused("This stack doesn't have that many items."));
        }

        if to.quantity + quantity > items::LARGEST_STACK {
            return Err(refused("One stack can't hold that many items."));
        }

        let place = find_place(
            &transaction,
            game_data,
            character,
            to.location_id,
            Some(to.flag_id),
        )?;

        let added_volume = if place.holds(&from) {
            0.0
        } else {
            unit_volume(&from, type_of(&from, game_data)?) * quantity as f64
        };

        let source = if quantity == from.quantity {
            items::remove(&transaction, &from)?
        } else {
            items::change_quantity(&transaction, &from, from.quantity - quantity)?
        };

        let target = items::change_quantity(&transaction, &to, to.quantity + quantity)?;

        check_room(&transaction, game_data, character, &place, added_volume)?;

        items::record(&mut changes, source);
        items::record(&mut changes, target);
    }

    transaction.commit()?;
    Ok(changes)
}

fn merge_all(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    place_id: i64,
    flag: Option<i64>,
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let place = find_place(&transaction, game_data, character, place_id, flag)?;

    // The stack that each type is going on
    let mut targets: HashMap<i64, Item> = HashMap::new();
    let mut changes = Vec::new();

    for item in items::in_location(&transaction, place.id, character.id)? {
        if item.assembled || !place.holds(&item) {
            continue;
        }

        let target = match targets.get(&item.type_id) {
            Some(target) => target.clone(),
            None => {
                targets.insert(item.type_id, item);
                continue;
            }
        };

        let quantity = target.quantity + item.quantity;

        // The target is full, so the next ones go on this stack
        if quantity > items::LARGEST_STACK {
            targets.insert(item.type_id, item);
            continue;
        }

        let removed = items::remove(&transaction, &item)?;
        let larger = items::change_quantity(&transaction, &target, quantity)?;

        targets.insert(item.type_id, larger.after.clone());
        items::record(&mut changes, removed);
        items::record(&mut changes, larger);
    }

    transaction.commit()?;
    Ok(changes)
}

fn split(
    database: &mut Connection,
    character: &Character,
    item_id: i64,
    quantity: i64,
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let item = find_item(&transaction, character, item_id)?;

    if quantity < 1 || quantity >= item.quantity {
        return Err(refused("This stack can't be split like that."));
    }

    let smaller = items::change_quantity(&transaction, &item, item.quantity - quantity)?;

    let part = items::create_stack(
        &transaction,
        item.type_id,
        item.owner_id,
        item.location_id,
        item.flag_id,
        quantity,
    )?;

    transaction.commit()?;

    let part = Change {
        before: None,
        after: part,
    };

    Ok(vec![smaller, part])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG, LARGEST_STACK};
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, ask, bob, bob_with_rope, changes, give_rope, number, refused_with,
        saved,
    };
    use crate::services::tests::call_to;

    fn merge_call(merges: &[(i64, i64, i64)]) -> Call {
        let mut list = Vec::new();

        for (from, to, quantity) in merges {
            let merge = vec![number(*from), number(*to), number(*quantity)];
            list.push(PyValue::PyTuple(merge));
        }

        Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(list), number(STATION_ID)]),
            inventory: Some(STATION_ID),
            ..call_to("invbroker", "MultiMerge")
        }
    }

    fn split_call(item_id: i64, quantity: i64) -> Call {
        let args = vec![number(STATION_ID), number(item_id), number(quantity)];

        Call {
            args: PyValue::PyTuple(args),
            ..call_to("invbroker", "SplitStack")
        }
    }

    fn exists(server: &Server, id: i64) -> bool {
        items::find(&server.lock_database(), id).unwrap().is_some()
    }

    #[test]
    fn stacks_are_put_together() {
        let (server, caller, first) = bob_with_rope(10);
        let owner = bob(&caller).id;
        let second = give_rope(&server, owner, STATION_ID, HANGAR_FLAG, 5);
        let third = give_rope(&server, owner, STATION_ID, HANGAR_FLAG, 4);

        let call = merge_call(&[(second.id, first.id, 5), (third.id, first.id, 1)]);
        let changes = changes(ask(&call, &caller, &server));

        // The second stack is gone, and the first one is only in there once
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].after.location_id, 6);
        assert_eq!(changes[1].before, Some(first.clone()));
        assert_eq!(changes[1].after.quantity, 16);
        assert_eq!(changes[2].after.quantity, 3);

        assert!(!exists(&server, second.id));
        assert_eq!(saved(&server, first.id).quantity, 16);
        assert_eq!(saved(&server, third.id).quantity, 3);
    }

    #[test]
    fn a_stack_in_the_cargo_hold_only_grows_while_there_is_room() {
        let (server, caller, rope) = bob_with_rope(10);
        let in_cargo = give_rope(&server, bob(&caller).id, SHIP_ID, CARGO_FLAG, 1);

        let expected = Answer::NoSpace {
            available: 1.0,
            volume: 1.5,
        };

        let too_many = merge_call(&[(rope.id, in_cargo.id, 3)]);
        assert_eq!(ask(&too_many, &caller, &server), expected);
        assert_eq!(saved(&server, rope.id).quantity, 10);

        let enough = merge_call(&[(rope.id, in_cargo.id, 2)]);
        changes(ask(&enough, &caller, &server));
        assert_eq!(saved(&server, in_cargo.id).quantity, 3);
    }

    #[test]
    fn some_stacks_are_refused() {
        let (server, caller, rope) = bob_with_rope(10);
        let full = give_rope(
            &server,
            bob(&caller).id,
            STATION_ID,
            HANGAR_FLAG,
            LARGEST_STACK,
        );

        let cant_stack = "These items can't be stacked.";

        let cases = [
            ((rope.id, rope.id, 1), cant_stack),
            ((rope.id, SHIP_ID, 1), cant_stack),
            (
                (full.id, rope.id, 0),
                "This stack doesn't have that many items.",
            ),
            (
                (rope.id, full.id, 1),
                "One stack can't hold that many items.",
            ),
        ];

        for (merge, reason) in cases {
            let answer = ask(&merge_call(&[merge]), &caller, &server);
            assert_eq!(answer, refused_with(reason));
        }

        let too_many = "This stack can't be split like that.";

        for quantity in [-1, 0, 10, 11] {
            let answer = ask(&split_call(rope.id, quantity), &caller, &server);
            assert_eq!(answer, refused_with(too_many));
        }
    }

    #[test]
    fn stack_all_leaves_one_stack_of_each_type() {
        let (server, caller, first) = bob_with_rope(1);
        let owner = bob(&caller).id;
        let second = give_rope(&server, owner, STATION_ID, HANGAR_FLAG, 2);
        let third = give_rope(&server, owner, STATION_ID, HANGAR_FLAG, 3);
        let in_cargo = give_rope(&server, owner, SHIP_ID, CARGO_FLAG, 1);

        let call = Call {
            args: PyValue::PyTuple(vec![number(HANGAR_FLAG)]),
            inventory: Some(STATION_ID),
            ..call_to("invbroker", "StackAll")
        };

        assert_eq!(changes(ask(&call, &caller, &server)).len(), 3);
        assert_eq!(saved(&server, first.id).quantity, 6);
        assert!(!exists(&server, second.id));
        assert!(!exists(&server, third.id));

        // The ship and what's in it stay as they are
        assert!(exists(&server, SHIP_ID));
        assert_eq!(saved(&server, in_cargo.id), in_cargo);

        assert_eq!(changes(ask(&call, &caller, &server)), vec![]);
    }

    #[test]
    fn a_stack_is_split_where_it_is() {
        let (server, caller, rope) = bob_with_rope(10);
        let changes = changes(ask(&split_call(rope.id, 4), &caller, &server));

        assert_eq!(changes.len(), 2);
        assert_eq!(saved(&server, rope.id).quantity, 6);

        let part = saved(&server, changes[1].after.id);
        assert_eq!(part.quantity, 4);
        assert_eq!(part.location_id, STATION_ID);
        assert_eq!(part.flag_id, HANGAR_FLAG);
    }
}
