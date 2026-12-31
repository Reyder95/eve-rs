//! Moving items between the station's hangar and the cargo holds of the ships in it.

use rusqlite::Connection;
use static_data::{ItemType, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Change, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{argument, integer_at, integer_named};

const SHIP_CATEGORY: i64 = 6;

/// The client sends this instead of a flag for "anywhere in there".
const NO_FLAG: i64 = 0;

/// How far over its capacity a hold can be, since adding up volumes isn't exact.
const VOLUME_ROUNDING: f64 = 0.000001;

/// Why items can't be moved.
#[derive(Debug)]
enum Problem {
    Refused(String),
    /// The room that's left, and how much the items take up. Both in cubic metres.
    NoSpace {
        available: f64,
        volume: f64,
    },
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Problem {
    fn from(error: rusqlite::Error) -> Self {
        Problem::Database(error)
    }
}

/// Where items are moved to.
struct Place {
    id: i64,
    flag_id: i64,
    /// In cubic metres. None for a hangar, which has no limit.
    capacity: Option<f64>,
}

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

    let ids = match argument(&call.args, 0) {
        Some(PyValue::PyList(ids)) => ids,
        _ => return Answer::Unhandled,
    };

    let mut moves = Vec::new();

    for id in ids {
        match id {
            PyValue::PyInteger(id) => moves.push((*id, None)),
            _ => return Answer::Unhandled,
        }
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

    match result {
        Ok(changes) => Answer::Changed {
            result: PyValue::PyNone,
            changes,
        },
        Err(problem) => refusal(problem),
    }
}

fn refusal(problem: Problem) -> Answer {
    match problem {
        Problem::Refused(reason) => Answer::Refused(reason),
        Problem::NoSpace { available, volume } => Answer::NoSpace { available, volume },
        Problem::Database(error) => {
            println!("Couldn't move items: {error}");
            Answer::Refused("The server couldn't move these items.".to_string())
        }
    }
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

        let already_there = item.location_id == place.id && item.flag_id == place.flag_id;

        if place.capacity.is_some() && !already_there {
            if item.assembled && is_ship(item_type, game_data) {
                return Err(refused("An assembled ship can't be put in a cargo hold."));
            }

            added_volume += unit_volume(&item, item_type) * quantity as f64;
        }

        if quantity < item.quantity {
            let rest = item.quantity - quantity;
            let smaller = items::change_quantity(&transaction, &item, rest)?;

            let part = items::create_stack(
                &transaction,
                item.type_id,
                item.owner_id,
                place.id,
                place.flag_id,
                quantity,
            )?;

            changes.push(smaller);

            changes.push(Change {
                before: None,
                after: part,
            });
        } else if !already_there {
            let moved = items::change_location(&transaction, &item, place.id, place.flag_id)?;
            changes.push(moved);
        }
    }

    if let Some(capacity) = place.capacity {
        // What's just been moved in is counted too
        let used = used_volume(&transaction, game_data, character, &place)?;

        if added_volume > 0.0 && used > capacity + VOLUME_ROUNDING {
            return Err(Problem::NoSpace {
                available: capacity - (used - added_volume),
                volume: added_volume,
            });
        }
    }

    transaction.commit()?;
    Ok(changes)
}

fn find_place(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place_id: i64,
    flag: Option<i64>,
) -> Result<Place, Problem> {
    let flag = flag.unwrap_or(NO_FLAG);

    if place_id == character.station_id {
        return match flag {
            NO_FLAG | items::HANGAR_FLAG => Ok(Place {
                id: place_id,
                flag_id: items::HANGAR_FLAG,
                capacity: None,
            }),
            _ => Err(refused("Items can't be put there yet.")),
        };
    }

    let ship = find_item(database, character, place_id)?;
    let ship_type = type_of(&ship, game_data)?;

    if !ship.assembled || !is_ship(ship_type, game_data) {
        return Err(refused("Items can't be put there yet."));
    }

    match flag {
        NO_FLAG | items::CARGO_FLAG => Ok(Place {
            id: place_id,
            flag_id: items::CARGO_FLAG,
            capacity: Some(ship_type.capacity),
        }),
        _ => Err(refused("Items can't be put there yet.")),
    }
}

/// An item of the character's that they can reach: in their station, or in a ship there.
fn find_item(database: &Connection, character: &Character, id: i64) -> Result<Item, Problem> {
    let item = match items::find(database, id)? {
        Some(item) => item,
        None => return Err(refused("This item doesn't exist.")),
    };

    if item.owner_id != character.id {
        return Err(refused("This item belongs to someone else."));
    }

    if item.location_id == character.station_id {
        return Ok(item);
    }

    let in_station = match items::find(database, item.location_id)? {
        Some(holder) => holder.location_id == character.station_id,
        None => false,
    };

    if in_station {
        Ok(item)
    } else {
        Err(refused("This item is somewhere else."))
    }
}

fn used_volume(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
) -> Result<f64, Problem> {
    let mut used = 0.0;

    for item in items::in_location(database, place.id, character.id)? {
        if item.flag_id == place.flag_id {
            let item_type = type_of(&item, game_data)?;
            used += unit_volume(&item, item_type) * item.quantity as f64;
        }
    }

    Ok(used)
}

fn unit_volume(item: &Item, item_type: &ItemType) -> f64 {
    if item.assembled {
        item_type.volume
    } else {
        item_type.packaged_volume
    }
}

fn type_of<'a>(item: &Item, game_data: &'a StaticData) -> Result<&'a ItemType, Problem> {
    match game_data.types.get(&item.type_id) {
        Some(item_type) => Ok(item_type),
        None => Err(refused("This item's type doesn't exist.")),
    }
}

fn is_ship(item_type: &ItemType, game_data: &StaticData) -> bool {
    match game_data.groups.get(&item_type.group_id) {
        Some(group) => group.category_id == SHIP_CATEGORY,
        None => false,
    }
}

fn refused(reason: &str) -> Problem {
    Problem::Refused(reason.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::Caller;
    use crate::services::tests::{ACCOUNT_ID, bob_in_game, call_to, create_character};
    use crate::services::values::text;

    const STATION_ID: i64 = 2000;

    /// It has room for 1.5 m³, and a rope takes up 0.5.
    const SHIP_ID: i64 = 1_000_000_000_001;
    const ROPE: i64 = 101;

    /// Bob with some rope in the hangar.
    fn bob_with_rope(quantity: i64) -> (Server, Caller, Item) {
        let (server, caller) = bob_in_game();
        let rope = give_rope(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, quantity);

        (server, caller, rope)
    }

    fn bob(caller: &Caller) -> &Character {
        caller.character.as_ref().unwrap()
    }

    fn give_rope(server: &Server, owner: i64, place: i64, flag: i64, quantity: i64) -> Item {
        items::create_stack(&server.lock_database(), ROPE, owner, place, flag, quantity).unwrap()
    }

    fn number(number: i64) -> PyValue {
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

    fn ask(call: &Call, caller: &Caller, server: &Server) -> Answer {
        crate::services::call(call, caller, server)
    }

    fn changes(answer: Answer) -> Vec<Change> {
        match answer {
            Answer::Changed { changes, .. } => changes,
            other => panic!("expected changes, got {other:?}"),
        }
    }

    fn saved(server: &Server, id: i64) -> Item {
        items::find(&server.lock_database(), id).unwrap().unwrap()
    }

    fn refused_with(reason: &str) -> Answer {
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
                "An assembled ship can't be put in a cargo hold.",
            ),
        ];

        for (place_id, item_id, quantity, flag, reason) in cases {
            let call = add_call(place_id, item_id, quantity, flag);
            assert_eq!(ask(&call, &caller, &server), refused_with(reason));
        }

        assert_eq!(saved(&server, rope.id), rope);
    }
}
