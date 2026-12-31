use super::*;
use static_data::{Attributes, Effect, Group, Modifier, Owner, Target};
use wire::PyValue;

use crate::items::CARGO_FLAG;
use crate::services::Caller;
use crate::services::dogma::ship_and_levels;
use crate::services::inventory::places::find_place;
use crate::services::tests::{answer_in_game, bob_in_game, call_to};
use crate::services::values::text;

pub const STATION_ID: i64 = 2000;
pub const SHIP_ID: i64 = 1_000_000_000_001;

const DINGHY: i64 = 100;
pub const ROPE: i64 = 101;
pub const CANNON: i64 = 110;
pub const SAIL: i64 = 111;

pub const FIRST_HIGH: i64 = 27;
pub const SECOND_HIGH: i64 = 28;
pub const FIRST_RIG: i64 = 92;

/// Bob's Dinghy has two high slots, two turret hardpoints and a rig slot. A cannon is a turret,
/// and a sail is a rig.
pub fn bob_at_the_shipyard() -> (Server, Caller) {
    let (mut server, caller) = bob_in_game();
    let data = &mut server.game_data;

    let group = Group {
        id: 20,
        category_id: MODULE_CATEGORY,
        name: "Boat Parts".to_string(),
        published: true,
    };

    data.groups.insert(20, group);

    for (id, name) in [(CANNON, "Cannon"), (SAIL, "Sail")] {
        let item_type = ItemType {
            id,
            group_id: 20,
            name: name.to_string(),
            ..data.types[&ROPE].clone()
        };

        data.types.insert(id, item_type);
    }

    data.type_effects.insert(CANNON, vec![12, 16, 42]);
    data.type_effects.insert(SAIL, vec![2663]);

    let sail = Attributes::from([(1153, 60.0), (1547, 1.0)]);
    data.attributes.insert(SAIL, sail);

    let dinghy = data.attributes.get_mut(&DINGHY).unwrap();
    dinghy.extend([(14, 2.0), (1137, 2.0), (1132, 100.0), (1547, 1.0)]);

    (server, caller)
}

pub fn give(server: &Server, caller: &Caller, type_id: i64, quantity: i64) -> Item {
    let owner_id = caller.character.as_ref().unwrap().id;
    let database = server.lock_database();

    items::create_stack(
        &database,
        type_id,
        owner_id,
        STATION_ID,
        HANGAR_FLAG,
        quantity,
    )
    .unwrap()
}

pub fn saved(server: &Server, id: i64) -> Item {
    items::find(&server.lock_database(), id).unwrap().unwrap()
}

pub fn move_to(server: &Server, caller: &Caller, item_id: i64, place_id: i64, flag: i64) -> Answer {
    let args = vec![PyValue::PyInteger(item_id), PyValue::PyInteger(STATION_ID)];
    let quantity = (text("qty"), PyValue::PyInteger(1));

    let call = Call {
        args: PyValue::PyTuple(args),
        kwargs: PyValue::PyDict(vec![quantity, (text("flag"), PyValue::PyInteger(flag))]),
        inventory: Some(place_id),
        ..call_to("invbroker", "Add")
    };

    crate::services::call(&call, caller, server)
}

pub fn ask(server: &Server, caller: &Caller, service: &str, method: &str, args: &[i64]) -> Answer {
    let mut values = Vec::new();

    for arg in args {
        values.push(PyValue::PyInteger(*arg));
    }

    let call = Call {
        args: PyValue::PyTuple(values),
        inventory: Some(SHIP_ID),
        ..call_to(service, method)
    };

    crate::services::call(&call, caller, server)
}

fn refused_with(reason: &str) -> Answer {
    Answer::Refused(reason.to_string())
}

#[test]
fn a_module_goes_in_its_slot_and_back() {
    let (server, caller) = bob_at_the_shipyard();
    let cannon = give(&server, &caller, CANNON, 1);

    move_to(&server, &caller, cannon.id, SHIP_ID, SECOND_HIGH);

    let fitted = Item {
        location_id: SHIP_ID,
        flag_id: SECOND_HIGH,
        assembled: true,
        ..cannon.clone()
    };

    assert_eq!(saved(&server, cannon.id), fitted);

    move_to(&server, &caller, cannon.id, STATION_ID, HANGAR_FLAG);

    let back = Item {
        assembled: true,
        ..cannon.clone()
    };

    assert_eq!(saved(&server, cannon.id), back);
}

#[test]
fn one_module_is_taken_from_a_stack() {
    let (server, caller) = bob_at_the_shipyard();
    let cannons = give(&server, &caller, CANNON, 5);

    let (result, changes) = match move_to(&server, &caller, cannons.id, SHIP_ID, ANY_SLOT) {
        Answer::Changed { result, changes } => (result, changes),
        other => panic!("expected changes, got {other:?}"),
    };

    let fitted = &changes.last().unwrap().after;

    assert_eq!(saved(&server, cannons.id).quantity, 4);
    assert_eq!(result, PyValue::PyInteger(fitted.id));
    assert_eq!(fitted.flag_id, FIRST_HIGH);
    assert!(fitted.assembled);
    assert_eq!(saved(&server, fitted.id), *fitted);

    // The second one goes in the next slot, and there's no third
    move_to(&server, &caller, cannons.id, SHIP_ID, ANY_SLOT);

    assert_eq!(
        move_to(&server, &caller, cannons.id, SHIP_ID, ANY_SLOT),
        refused_with("This ship has no free slots for this module.")
    );

    assert_eq!(saved(&server, cannons.id).quantity, 3);
}

#[test]
fn some_modules_do_not_fit() {
    let (mut server, caller) = bob_at_the_shipyard();
    let cannons = give(&server, &caller, CANNON, 5);
    let rope = give(&server, &caller, ROPE, 1);

    move_to(&server, &caller, cannons.id, SHIP_ID, FIRST_HIGH);

    let cases = [
        (cannons.id, FIRST_HIGH, "This slot already has a module."),
        (cannons.id, 19, "This module doesn't go in this slot."),
        (cannons.id, 29, "This module doesn't go in this slot."),
        (rope.id, SECOND_HIGH, "This item can't be fitted yet."),
    ];

    for (id, flag, reason) in cases {
        let answer = move_to(&server, &caller, id, SHIP_ID, flag);
        assert_eq!(answer, refused_with(reason));
    }

    // One turret hardpoint, only for another ship, one at a time, and a skill Bob doesn't have
    let rules = [
        (DINGHY, 102, 1.0, "This ship has no free turret hardpoints."),
        (
            CANNON,
            1302,
            999.0,
            "This module can't be fitted to this ship.",
        ),
        (
            CANNON,
            1544,
            1.0,
            "This ship can't have more modules of this kind.",
        ),
        (
            CANNON,
            182,
            103.0,
            "You don't have the skills to use this module.",
        ),
    ];

    for (type_id, attribute, value, reason) in rules {
        let before = server.game_data.attributes.clone();
        let attributes = server.game_data.attributes.entry(type_id).or_default();
        attributes.insert(attribute, value);

        let answer = move_to(&server, &caller, cannons.id, SHIP_ID, SECOND_HIGH);
        assert_eq!(answer, refused_with(reason));

        server.game_data.attributes = before;
    }

    assert_eq!(saved(&server, cannons.id).quantity, 4);
}

#[test]
fn rigs_need_calibration_and_can_only_be_destroyed() {
    let (server, caller) = bob_at_the_shipyard();
    let sail = give(&server, &caller, SAIL, 1);
    let second = give(&server, &caller, SAIL, 1);

    move_to(&server, &caller, sail.id, SHIP_ID, FIRST_RIG);

    assert_eq!(
        move_to(&server, &caller, second.id, SHIP_ID, ANY_SLOT),
        refused_with("This ship doesn't have enough calibration left.")
    );

    assert_eq!(
        move_to(&server, &caller, sail.id, STATION_ID, HANGAR_FLAG),
        refused_with("Rigs can't be removed. They can only be destroyed.")
    );

    let destroyed = ask(&server, &caller, "invbroker", "DestroyFitting", &[sail.id]);

    assert!(matches!(destroyed, Answer::Changed { .. }));
    assert_eq!(items::find(&server.lock_database(), sail.id).unwrap(), None);

    // The other one isn't fitted
    assert_eq!(
        ask(
            &server,
            &caller,
            "invbroker",
            "DestroyFitting",
            &[second.id]
        ),
        refused_with("Only fitted rigs can be destroyed this way.")
    );
}

#[test]
fn stripping_leaves_the_rigs_and_the_cargo() {
    let (server, caller) = bob_at_the_shipyard();
    let cannon = give(&server, &caller, CANNON, 1);
    let sail = give(&server, &caller, SAIL, 1);
    let rope = give(&server, &caller, ROPE, 1);

    move_to(&server, &caller, cannon.id, SHIP_ID, ANY_SLOT);
    move_to(&server, &caller, sail.id, SHIP_ID, ANY_SLOT);
    move_to(&server, &caller, rope.id, SHIP_ID, CARGO_FLAG);

    ask(&server, &caller, "invbroker", "StripFitting", &[]);

    assert_eq!(saved(&server, cannon.id).location_id, STATION_ID);
    assert_eq!(saved(&server, sail.id).location_id, SHIP_ID);
    assert_eq!(saved(&server, rope.id).location_id, SHIP_ID);
}

#[test]
fn a_module_stays_online_until_it_leaves_the_ship() {
    let (server, caller) = bob_at_the_shipyard();
    let cannon = give(&server, &caller, CANNON, 1);
    let none: Vec<i64> = Vec::new();
    let online = || items::online_in(&server.lock_database(), SHIP_ID).unwrap();

    assert_eq!(
        ask(
            &server,
            &caller,
            "dogmaIM",
            "SetModuleOnline",
            &[SHIP_ID, cannon.id]
        ),
        refused_with("This module isn't fitted.")
    );

    move_to(&server, &caller, cannon.id, SHIP_ID, FIRST_HIGH);
    assert_eq!(online(), none);

    ask(
        &server,
        &caller,
        "dogmaIM",
        "SetModuleOnline",
        &[SHIP_ID, cannon.id],
    );
    move_to(&server, &caller, cannon.id, SHIP_ID, SECOND_HIGH);
    assert_eq!(online(), vec![cannon.id]);

    ask(
        &server,
        &caller,
        "dogmaIM",
        "TakeModuleOffline",
        &[SHIP_ID, cannon.id],
    );
    assert_eq!(online(), none);

    ask(
        &server,
        &caller,
        "dogmaIM",
        "SetModuleOnline",
        &[SHIP_ID, cannon.id],
    );
    move_to(&server, &caller, cannon.id, SHIP_ID, CARGO_FLAG);
    assert_eq!(online(), none);
}

#[test]
fn the_client_is_told_about_fitted_modules() {
    let (server, caller) = bob_at_the_shipyard();
    let cannon = give(&server, &caller, CANNON, 1);
    let id = cannon.id;

    move_to(&server, &caller, id, SHIP_ID, FIRST_HIGH);
    ask(
        &server,
        &caller,
        "dogmaIM",
        "SetModuleOnline",
        &[SHIP_ID, id],
    );

    let all = match ask(&server, &caller, "dogmaIM", "GetAllInfo", &[]) {
        Answer::Result(all) => all.to_string(),
        other => panic!("expected a result, got {other:?}"),
    };

    let one = match ask(&server, &caller, "dogmaIM", "ItemGetInfo", &[id]) {
        Answer::Result(one) => one.to_string(),
        other => panic!("expected a result, got {other:?}"),
    };

    let info = format!("{id}: util.KeyVal({{b\"itemID\": {id}, ");
    let state = format!("{id}: Row(instanceID={id}, online=True, ");
    let effect = format!("b\"activeEffects\": {{16: [{id}, 90000001, {SHIP_ID}, None, None, ");

    assert!(all.contains(&info), "{all}");
    assert!(all.contains(&state), "{all}");
    assert!(one.contains(&effect), "{one}");
    assert!(one.contains("b\"attributes\": {2: 1.0}"), "{one}");

    // One of the ship's two turret hardpoints is left
    assert_eq!(
        ask(
            &server,
            &caller,
            "invbroker",
            "GetAvailableTurretSlots",
            &[]
        ),
        Answer::Result(PyValue::PyInteger(1))
    );
}

fn set_online(server: &Server, caller: &Caller, id: i64) -> Answer {
    ask(server, caller, "dogmaIM", "SetModuleOnline", &[SHIP_ID, id])
}

/// The ship has 50 CPU and 20 power.
fn with_cpu_and_power(server: &mut Server) {
    let data = &mut server.game_data;
    let dinghy = data.attributes.get_mut(&DINGHY).unwrap();

    dinghy.extend([(48, 50.0), (11, 20.0)]);
}

#[test]
fn online_modules_need_cpu_and_power() {
    let done = || Answer::StatsChanged(PyValue::PyNone);

    let no_cpu = "This ship doesn't have enough CPU. This module needs 30.00 tf, and 20.00 tf is \
        left.";

    let no_power = "This ship doesn't have enough power. This module needs 12.00 MW, and 8.00 MW \
        is left.";

    // The CPU and power each cannon needs, and the answer for the second one
    let cases = [
        (25.0, 10.0, done()),
        (30.0, 10.0, refused_with(no_cpu)),
        (25.0, 12.0, refused_with(no_power)),
    ];

    for (cpu, power, expected) in cases {
        let (mut server, caller) = bob_at_the_shipyard();
        with_cpu_and_power(&mut server);

        let cannon = Attributes::from([(50, cpu), (30, power)]);
        server.game_data.attributes.insert(CANNON, cannon);

        let first = give(&server, &caller, CANNON, 1);
        let second = give(&server, &caller, CANNON, 1);

        move_to(&server, &caller, first.id, SHIP_ID, FIRST_HIGH);
        move_to(&server, &caller, second.id, SHIP_ID, SECOND_HIGH);

        assert_eq!(set_online(&server, &caller, first.id), done());

        // Again, while it's already online
        assert_eq!(set_online(&server, &caller, first.id), done());
        assert_eq!(set_online(&server, &caller, second.id), expected);

        let online = items::online_in(&server.lock_database(), SHIP_ID).unwrap();
        assert_eq!(online.contains(&second.id), expected == done());
    }
}

#[test]
fn the_ship_has_what_its_modules_use() {
    let (mut server, caller) = bob_at_the_shipyard();
    with_cpu_and_power(&mut server);

    let cannon = Attributes::from([(50, 25.5), (30, 10.0)]);
    server.game_data.attributes.insert(CANNON, cannon);

    let used = || {
        let character = caller.character.as_ref().unwrap();
        let (ship, modules, levels) = ship_and_levels(character, &server).unwrap();
        let stats = stats::stats(&ship.unwrap(), &modules, &levels, &server.game_data);

        // CPU, power and calibration
        [49, 15, 1152].map(|id| stats.ship.get(&id).copied())
    };

    let cannon = give(&server, &caller, CANNON, 1);
    move_to(&server, &caller, cannon.id, SHIP_ID, FIRST_HIGH);
    assert_eq!(used(), [None, None, None]);

    set_online(&server, &caller, cannon.id);
    assert_eq!(used(), [Some(25.5), Some(10.0), None]);

    let sail = give(&server, &caller, SAIL, 1);
    move_to(&server, &caller, sail.id, SHIP_ID, FIRST_RIG);
    assert_eq!(used(), [Some(25.5), Some(10.0), Some(60.0)]);

    ask(
        &server,
        &caller,
        "dogmaIM",
        "TakeModuleOffline",
        &[SHIP_ID, cannon.id],
    );

    assert_eq!(used(), [None, None, Some(60.0)]);
}

/// Cannons add 25 shield and 1 m³ of cargo while they're online. Bob has one fitted, offline.
pub fn bob_with_a_strong_cannon() -> (Server, Caller, Item) {
    let (mut server, caller) = bob_at_the_shipyard();
    let data = &mut server.game_data;
    let mut modifiers = Vec::new();

    for (attribute_id, source_id) in [(263, 72), (38, 73)] {
        modifiers.push(Modifier {
            owner: Owner::Ship,
            target: Target::Itself,
            attribute_id,
            source_id,
            operation: 2,
        });
    }

    let effect = Effect {
        id: 500,
        category_id: 4,
        name: "strongerHull".to_string(),
        modifiers,
    };

    data.effects.insert(500, effect);
    data.type_effects.insert(CANNON, vec![12, 16, 42, 500]);

    let cannon = Attributes::from([(72, 25.0), (73, 1.0)]);
    data.attributes.insert(CANNON, cannon);

    let cannon = give(&server, &caller, CANNON, 1);
    move_to(&server, &caller, cannon.id, SHIP_ID, FIRST_HIGH);

    (server, caller, cannon)
}

#[test]
fn an_online_module_changes_the_ship() {
    let (server, caller, cannon) = bob_with_a_strong_cannon();

    let capacity = || {
        let database = server.lock_database();
        let character = caller.character.as_ref().unwrap();

        find_place(&database, &server.game_data, character, SHIP_ID, None)
            .unwrap()
            .capacity
    };

    assert_eq!(capacity(), Some(1.5));
    set_online(&server, &caller, cannon.id);
    assert_eq!(capacity(), Some(2.5));

    let all = match ask(&server, &caller, "dogmaIM", "GetAllInfo", &[]) {
        Answer::Result(all) => all.to_string(),
        other => panic!("expected a result, got {other:?}"),
    };

    // The shield is full, with what the module adds
    assert!(all.contains("263: 200.0, 264: 200.0"), "{all}");
    assert!(all.contains("shieldCharge=200.0"), "{all}");
}

#[test]
fn there_are_no_saved_fittings() {
    for (service, method) in [
        ("charFittingMgr", "GetFittings"),
        ("corpFittingMgr", "GetFittings"),
        ("corpFittingMgr", "GetCommunityFittings"),
    ] {
        assert_eq!(answer_in_game(service, method), "{}");
    }
}
