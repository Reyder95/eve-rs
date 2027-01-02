use super::*;
use static_data::{Attributes, Group};

use crate::items::CARGO_FLAG;
use crate::services::Caller;
use crate::services::fitting::ammo_info;
use crate::services::fitting::tests::{
    CANNON, FIRST_HIGH, ROPE, SECOND_HIGH, SHIP_ID, STATION_ID, ask, bob_at_the_shipyard, give,
    move_to, saved,
};
use crate::services::tests::call_to;
use crate::services::values::set;

const STONE: i64 = 112;
const IRON: i64 = 113;
const BOULDER: i64 = 114;

/// Bob has a cannon in the first high slot. It holds four stones or iron balls. Boulders are too
/// large for it.
fn bob_with_a_cannon() -> (Server, Caller, Item) {
    let (mut server, caller) = bob_at_the_shipyard();
    let data = &mut server.game_data;

    let group = Group {
        id: 21,
        category_id: 8,
        name: "Cannonballs".to_string(),
        published: true,
    };

    data.groups.insert(21, group);

    for (id, size) in [(STONE, 1.0), (IRON, 1.0), (BOULDER, 2.0)] {
        let item_type = ItemType {
            id,
            group_id: 21,
            ..data.types[&ROPE].clone()
        };

        data.types.insert(id, item_type);
        data.attributes.insert(id, Attributes::from([(128, size)]));
    }

    data.types.get_mut(&CANNON).unwrap().capacity = 2.0;

    let cannon = Attributes::from([(128, 1.0), (604, 21.0)]);
    data.attributes.insert(CANNON, cannon);

    let cannon = fit_cannon(&server, &caller, FIRST_HIGH);
    (server, caller, cannon)
}

fn fit_cannon(server: &Server, caller: &Caller, flag: i64) -> Item {
    let cannon = give(server, caller, CANNON, 1);

    move_to(server, caller, cannon.id, SHIP_ID, flag);
    saved(server, cannon.id)
}

fn ids(ids: &[i64]) -> PyValue {
    let mut values = Vec::new();

    for id in ids {
        values.push(PyValue::PyInteger(*id));
    }

    PyValue::PyList(values)
}

fn call_ammo(server: &Server, caller: &Caller, method: &str, args: Vec<PyValue>) -> Answer {
    let mut all = vec![PyValue::PyInteger(SHIP_ID)];
    all.extend(args);

    let call = Call {
        args: PyValue::PyTuple(all),
        ..call_to("dogmaIM", method)
    };

    crate::services::call(&call, caller, server)
}

fn load(server: &Server, caller: &Caller, modules: &[i64], stacks: &[i64]) -> Answer {
    let place = PyValue::PyInteger(STATION_ID);
    call_ammo(
        server,
        caller,
        "LoadAmmo",
        vec![ids(modules), ids(stacks), place],
    )
}

/// What's in the slot: (type, quantity).
fn loaded(server: &Server, owner_id: i64, flag: i64) -> Option<(i64, i64)> {
    let database = server.lock_database();
    let ammo = find_loaded(&database, SHIP_ID, owner_id, flag).unwrap()?;

    Some((ammo.type_id, ammo.quantity))
}

fn changes(answer: Answer) -> Vec<Change> {
    match answer {
        Answer::Changed { changes, .. } => changes,
        other => panic!("expected changes, got {other:?}"),
    }
}

/// How much Bob has of a type, everywhere.
fn total(server: &Server, owner_id: i64, type_id: i64) -> i64 {
    let totals = items::totals(&server.lock_database(), owner_id).unwrap();

    for (id, quantity) in totals {
        if id == type_id {
            return quantity;
        }
    }

    0
}

#[test]
fn a_module_is_filled_and_topped_up() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let bob = cannon.owner_id;
    let few = give(&server, &caller, STONE, 3);
    let many = give(&server, &caller, STONE, 9);

    load(&server, &caller, &[cannon.id], &[few.id]);
    assert_eq!(loaded(&server, bob, FIRST_HIGH), Some((STONE, 3)));

    load(&server, &caller, &[cannon.id], &[many.id]);
    assert_eq!(loaded(&server, bob, FIRST_HIGH), Some((STONE, 4)));
    assert_eq!(saved(&server, many.id).quantity, 8);

    // It's full now
    let answer = load(&server, &caller, &[cannon.id], &[many.id]);
    assert!(changes(answer).is_empty());
}

#[test]
fn several_modules_share_the_stacks() {
    let (server, caller, first) = bob_with_a_cannon();
    let second = fit_cannon(&server, &caller, SECOND_HIGH);
    let bob = first.owner_id;
    let stones = give(&server, &caller, STONE, 6);

    // The client sends a set of modules here. A stack that's listed twice isn't used twice
    let modules = set(vec![
        PyValue::PyInteger(first.id),
        PyValue::PyInteger(second.id),
    ]);

    let stacks = ids(&[stones.id, stones.id]);
    let place = PyValue::PyInteger(STATION_ID);

    call_ammo(&server, &caller, "LoadAmmo", vec![modules, stacks, place]);

    assert_eq!(loaded(&server, bob, FIRST_HIGH), Some((STONE, 4)));
    assert_eq!(loaded(&server, bob, SECOND_HIGH), Some((STONE, 2)));
    assert_eq!(total(&server, bob, STONE), 6);
}

#[test]
fn other_ammo_goes_back_to_where_the_new_ammo_was() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let stones = give(&server, &caller, STONE, 9);
    let iron = give(&server, &caller, IRON, 2);

    load(&server, &caller, &[cannon.id], &[stones.id]);
    load(&server, &caller, &[cannon.id], &[iron.id]);

    let ammo = loaded(&server, cannon.owner_id, FIRST_HIGH);

    assert_eq!(ammo, Some((IRON, 2)));
    assert_eq!(saved(&server, stones.id).quantity, 9);
}

#[test]
fn some_ammo_can_not_be_loaded() {
    let (mut server, caller, cannon) = bob_with_a_cannon();
    let boulders = give(&server, &caller, BOULDER, 1);
    let rope = give(&server, &caller, ROPE, 1);
    let stones = give(&server, &caller, STONE, 1);
    let spare = give(&server, &caller, CANNON, 1);

    let cases = [
        (cannon.id, boulders.id, "This module can't use this ammo."),
        (cannon.id, rope.id, "This module can't use this ammo."),
        (spare.id, stones.id, "This module isn't fitted."),
    ];

    for (module, stack, reason) in cases {
        let answer = load(&server, &caller, &[module], &[stack]);
        assert_eq!(answer, Answer::Refused(reason.to_string()));
    }

    // Stones now need Sailing, which Bob has at level 0
    let stone = server.game_data.attributes.get_mut(&STONE).unwrap();
    stone.extend([(182, 103.0), (277, 1.0)]);

    let answer = load(&server, &caller, &[cannon.id], &[stones.id]);
    let reason = "You don't have the skills to use this ammo.".to_string();

    assert_eq!(answer, Answer::Refused(reason));
    assert_eq!(loaded(&server, cannon.owner_id, FIRST_HIGH), None);
}

#[test]
fn ammo_is_unloaded_to_where_the_client_says() {
    let number = PyValue::PyInteger;

    let hangar = PyValue::PyTuple(vec![number(STATION_ID), number(1), number(HANGAR_FLAG)]);

    let dragged = PyValue::PyTuple(vec![number(HANGAR), number(1), number(HANGAR_FLAG)]);

    let cargo = PyValue::PyTuple(vec![number(SHIP_ID), number(1), number(CARGO_FLAG)]);

    let targets = [
        (number(STATION_ID), STATION_ID),
        (number(HANGAR), STATION_ID),
        (dragged, STATION_ID),
        (PyValue::PyNone, STATION_ID),
        (hangar, STATION_ID),
        (number(SHIP_ID), SHIP_ID),
        (cargo, SHIP_ID),
    ];

    for (target, place_id) in targets {
        let (server, caller, cannon) = bob_with_a_cannon();
        let stones = give(&server, &caller, STONE, 4);
        load(&server, &caller, &[cannon.id], &[stones.id]);

        let args = vec![number(cannon.id), target.clone(), number(1)];
        let made = changes(call_ammo(&server, &caller, "UnloadAmmo", args));
        let stack = &made.last().unwrap().after;

        assert_eq!(saved(&server, stack.id), *stack);
        assert_eq!((stack.location_id, stack.quantity), (place_id, 1));

        let ammo = loaded(&server, cannon.owner_id, FIRST_HIGH);
        assert_eq!(ammo, Some((STONE, 3)), "{target}");
    }
}

#[test]
fn ammo_is_unloaded_onto_a_stack() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let stones = give(&server, &caller, STONE, 4);
    let first = give(&server, &caller, STONE, 5);
    let second = give(&server, &caller, STONE, 5);

    load(&server, &caller, &[cannon.id], &[stones.id]);

    let args = vec![
        PyValue::PyInteger(cannon.id),
        PyValue::PyInteger(second.id),
        PyValue::PyNone,
    ];

    let result = match call_ammo(&server, &caller, "UnloadAmmo", args) {
        Answer::Changed { result, .. } => result,
        other => panic!("expected changes, got {other:?}"),
    };

    // The client loads another module from this stack when ammo is dragged between slots
    assert_eq!(result, ids(&[second.id]));
    assert_eq!(saved(&server, first.id).quantity, 5);
    assert_eq!(saved(&server, second.id).quantity, 9);
}

#[test]
fn unloading_an_empty_module_does_nothing() {
    let (server, caller, cannon) = bob_with_a_cannon();

    let args = vec![
        PyValue::PyInteger(cannon.id),
        PyValue::PyInteger(STATION_ID),
    ];

    let answer = call_ammo(&server, &caller, "UnloadAmmo", args);

    let nothing = Answer::Changed {
        result: PyValue::PyNone,
        changes: Vec::new(),
    };

    assert_eq!(answer, nothing);
}

#[test]
fn a_full_hold_has_no_room_for_unloaded_ammo() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let stones = give(&server, &caller, STONE, 4);

    // The hold has room for three
    load(&server, &caller, &[cannon.id], &[stones.id]);

    let args = vec![PyValue::PyInteger(cannon.id), PyValue::PyInteger(SHIP_ID)];
    let answer = call_ammo(&server, &caller, "UnloadAmmo", args);

    assert!(matches!(answer, Answer::NoSpace { .. }), "{answer:?}");

    let ammo = loaded(&server, cannon.owner_id, FIRST_HIGH);
    assert_eq!(ammo, Some((STONE, 4)));
}

#[test]
fn ammo_comes_out_with_its_module() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let bob = cannon.owner_id;
    let stones = give(&server, &caller, STONE, 4);

    load(&server, &caller, &[cannon.id], &[stones.id]);

    // It stays in a module that goes to another slot
    move_to(&server, &caller, cannon.id, SHIP_ID, SECOND_HIGH);
    assert_eq!(loaded(&server, bob, FIRST_HIGH), None);
    assert_eq!(loaded(&server, bob, SECOND_HIGH), Some((STONE, 4)));

    move_to(&server, &caller, cannon.id, STATION_ID, HANGAR_FLAG);
    assert_eq!(saved(&server, stones.id).location_id, STATION_ID);

    move_to(&server, &caller, cannon.id, SHIP_ID, FIRST_HIGH);
    load(&server, &caller, &[cannon.id], &[stones.id]);
    ask(&server, &caller, "invbroker", "StripFitting", &[]);

    assert_eq!(saved(&server, cannon.id).location_id, STATION_ID);
    assert_eq!(saved(&server, stones.id).location_id, STATION_ID);
}

#[test]
fn the_client_sees_ammo_as_part_of_the_ship() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let stones = give(&server, &caller, STONE, 9);
    let answer = load(&server, &caller, &[cannon.id], &[stones.id]);
    let made = changes(answer);
    let ship = Some(SHIP_ID);

    // Only the stack in the hangar is an item
    let seen = ammo_info::item_changes(&made);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].after.quantity, 5);

    let notices = ammo_info::loaded_notices(&made, ship, &server.game_data);
    assert_eq!(notices.len(), 2);

    let (name, stats) = &notices[0];
    let stats = stats.to_string();
    assert_eq!(*name, "OnGodmaPrimeItem");
    assert!(
        stats.starts_with("(1000000000001, util.KeyVal({b\"itemID\": (1000000000001, 27, 112)"),
        "{stats}"
    );
    assert!(
        stats.contains("b\"attributes\": {128: 1.0, 805: 4}"),
        "{stats}"
    );

    let (name, quantity) = &notices[1];
    let quantity = quantity.to_string();
    assert_eq!(*name, "OnModuleAttributeChanges");
    assert!(
        quantity.contains("(1000000000001, 27, 112), 805, "),
        "{quantity}"
    );
    assert!(quantity.ends_with(", 4, 0, None)],)"), "{quantity}");

    // Another ship's ammo isn't shown
    let other = ammo_info::loaded_notices(&made, Some(1), &server.game_data);
    assert!(other.is_empty());

    // The module is still the only item in the slot
    let list = ask(&server, &caller, "invbroker", "List", &[]);
    let list = format!("{list:?}");
    assert_eq!(list.matches("PyPackedRow").count(), 1, "{list}");

    // Entering the game
    let info = match ask(&server, &caller, "dogmaIM", "GetAllInfo", &[]) {
        Answer::Result(info) => info.to_string(),
        other => panic!("expected a result, got {other:?}"),
    };

    let state = "{1000000000001: {27: Row(instanceID=1000000000001, flagID=27, typeID=112, \
        quantity=4)}}";

    assert!(info.contains(state), "{info}");
    assert!(
        info.contains("(1000000000001, 27, 112): util.KeyVal("),
        "{info}"
    );

    // Unloading it
    let args = vec![
        PyValue::PyInteger(cannon.id),
        PyValue::PyInteger(STATION_ID),
    ];
    let made = changes(call_ammo(&server, &caller, "UnloadAmmo", args));
    let notices = ammo_info::unloaded_notices(&made, ship);
    let quantity = notices[0].1.to_string();

    assert_eq!(notices.len(), 1);
    assert!(quantity.ends_with(", 0, 4, None)],)"), "{quantity}");
    assert_eq!(ammo_info::item_changes(&made).len(), 1);
}

#[test]
fn a_whole_stack_disappears_and_comes_back() {
    let (server, caller, cannon) = bob_with_a_cannon();
    let stones = give(&server, &caller, STONE, 4);
    let answer = load(&server, &caller, &[cannon.id], &[stones.id]);
    let seen = ammo_info::item_changes(&changes(answer));

    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].before, Some(stones.clone()));
    assert_eq!(seen[0].after.location_id, items::TRASH_LOCATION);

    let args = vec![
        PyValue::PyInteger(cannon.id),
        PyValue::PyInteger(STATION_ID),
    ];
    let answer = call_ammo(&server, &caller, "UnloadAmmo", args);
    let seen = ammo_info::item_changes(&changes(answer));

    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].before, None);
    assert_eq!(seen[0].after, stones);
}
