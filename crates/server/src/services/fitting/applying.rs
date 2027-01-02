//! Applying a fitting: giving a ship the modules and cargo in it, from the hangar.

use std::collections::BTreeMap;

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, CARGO_FLAG, Change, HANGAR_FLAG, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::fitting::slots::Slot;
use crate::services::fitting::{ammo, find_ship, fit, modules};
use crate::services::inventory::containers::is_container;
use crate::services::inventory::moving::move_quantity;
use crate::services::inventory::places::{
    Problem, find_place, how_many_fit, is_ship, refusal, type_of, unit_volume,
};
use crate::services::values::{argument, entries, integer_at, named};

/// The client sorts a fitting's items into dicts with these names. The first ones go in the cargo
/// hold.
const CARGO: [&str; 3] = ["chargesByType", "iceByType", "implantsByTypeID"];
const NOT_SUPPORTED: [&str; 2] = ["dronesByType", "fightersByTypeID"];

/// What the ship should have.
struct Wanted {
    /// The flag of the slot, then the type of the module. In the order of the flags.
    modules: BTreeMap<i64, i64>,
    fit_rigs: bool,
    /// How many of each type.
    cargo: BTreeMap<i64, i64>,
    not_supported: BTreeMap<i64, i64>,
}

/// Applies a fitting: (the ship, its type, stacks the client found in the hangar, the station, the
/// fitting, more items for the cargo hold, whether to fit the rigs). The server looks in the hangar
/// itself, since it also uses modules that come off the ship. The answer is what couldn't be
/// fitted: a list of (type, quantity).
pub fn fit_fitting(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = integer_at(&call.args, 0);
    let fitting = argument(&call.args, 4);

    let (ship_id, fitting) = match (ship_id, fitting) {
        (Some(ship_id), Some(fitting)) => (ship_id, fitting),
        _ => return Answer::Unhandled,
    };

    let mut wanted = Wanted {
        modules: BTreeMap::new(),
        fit_rigs: argument(&call.args, 6) == Some(&PyValue::PyBool(true)),
        cargo: BTreeMap::new(),
        not_supported: BTreeMap::new(),
    };

    add_numbers(named(fitting, "modulesByFlag"), &mut wanted.modules);
    add_numbers(argument(&call.args, 5), &mut wanted.cargo);

    for name in CARGO {
        add_numbers(named(fitting, name), &mut wanted.cargo);
    }

    for name in NOT_SUPPORTED {
        add_numbers(named(fitting, name), &mut wanted.not_supported);
    }

    let result = apply(
        &mut server.lock_database(),
        &server.game_data,
        character,
        ship_id,
        &wanted,
    );

    let (changes, missing) = match result {
        Ok(applied) => applied,
        Err(problem) => return refusal(problem),
    };

    let mut rows = Vec::new();

    for (type_id, quantity) in missing {
        let row = vec![PyValue::PyInteger(type_id), PyValue::PyInteger(quantity)];
        rows.push(PyValue::PyTuple(row));
    }

    Answer::Changed {
        result: PyValue::PyList(rows),
        changes,
    }
}

/// Adds the numbers in a dict to the ones with the same key.
fn add_numbers(dict: Option<&PyValue>, numbers: &mut BTreeMap<i64, i64>) {
    let dict = match dict {
        Some(dict) => dict,
        None => return,
    };

    for entry in entries(dict) {
        if let (PyValue::PyInteger(key), PyValue::PyInteger(number)) = entry {
            *numbers.entry(*key).or_default() += number;
        }
    }
}

/// Returns what changed, and how many of each type are missing.
fn apply(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ship_id: i64,
    wanted: &Wanted,
) -> Result<(Vec<Change>, BTreeMap<i64, i64>), Problem> {
    let transaction = database.transaction()?;
    let ship = find_ship(&transaction, game_data, character, ship_id)?;
    let fitted_before = modules(&transaction, &ship)?;

    let mut changes = Vec::new();
    let mut missing = wanted.not_supported.clone();

    // What isn't part of the fitting goes first, which frees slots and hardpoints. Rigs can't be
    // removed
    for module in &fitted_before {
        let item = &module.item;
        let is_rig = Slot::of_flag(item.flag_id) == Some(Slot::Rig);

        if is_rig || wanted.modules.get(&item.flag_id) == Some(&item.type_id) {
            continue;
        }

        ammo::take_out(&transaction, character, item, &mut changes)?;

        let station_id = character.station_id;
        let moved = items::change_location(&transaction, item, station_id, HANGAR_FLAG)?;
        items::record(&mut changes, moved);
    }

    for (flag, type_id) in &wanted.modules {
        if Slot::of_flag(*flag) == Some(Slot::Rig) && !wanted.fit_rigs {
            continue;
        }

        let fitted = fit_one(
            &transaction,
            game_data,
            character,
            &ship,
            *flag,
            *type_id,
            &mut changes,
        )?;

        if !fitted {
            *missing.entry(*type_id).or_default() += 1;
        }
    }

    // The client keeps a module online when it only goes to another slot of the same ship
    for module in modules(&transaction, &ship)? {
        for before in &fitted_before {
            if before.online && before.item.id == module.item.id {
                items::set_online(&transaction, module.item.id, true)?;
            }
        }
    }

    for (type_id, quantity) in &wanted.cargo {
        let left = load_cargo(
            &transaction,
            game_data,
            character,
            &ship,
            *type_id,
            *quantity,
            &mut changes,
        )?;

        if left > 0 {
            *missing.entry(*type_id).or_default() += left;
        }
    }

    transaction.commit()?;
    Ok((changes, missing))
}

/// Puts a module from the hangar in a slot. False if there isn't one, or the ship can't have it.
fn fit_one(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ship: &Item,
    flag: i64,
    type_id: i64,
    changes: &mut Vec<Change>,
) -> Result<bool, Problem> {
    // The slot has the right module already, or a rig that can't be removed
    for module in modules(database, ship)? {
        if module.item.flag_id == flag {
            return Ok(true);
        }
    }

    let station_id = character.station_id;
    let found = items::of_type(database, type_id, character.id, station_id, HANGAR_FLAG)?;

    let item = match found.first() {
        Some(item) => item,
        None => return Ok(false),
    };

    match fit(database, game_data, character, &[item.id], ship.id, flag) {
        Ok(more) => {
            for change in more {
                items::record(changes, change);
            }

            Ok(true)
        }
        Err(Problem::Refused(reason)) => {
            println!("Couldn't fit a module of type {type_id}: {reason}");
            Ok(false)
        }
        Err(problem) => Err(problem),
    }
}

/// Puts items from the hangar in the cargo hold until it has this many of the type, or it's full.
/// Returns how many it doesn't have.
fn load_cargo(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ship: &Item,
    type_id: i64,
    quantity: i64,
    changes: &mut Vec<Change>,
) -> Result<i64, Problem> {
    let station_id = character.station_id;
    let hold = find_place(database, game_data, character, ship.id, Some(CARGO_FLAG))?;
    let mut left = quantity;

    for item in items::of_type(database, type_id, character.id, ship.id, CARGO_FLAG)? {
        left -= item.quantity;
    }

    for item in items::of_type(database, type_id, character.id, station_id, HANGAR_FLAG)? {
        let item_type = type_of(&item, game_data)?;

        if item.assembled && (is_ship(item_type, game_data) || is_container(item_type)) {
            continue;
        }

        let volume = unit_volume(&item, item_type);
        let room = how_many_fit(database, game_data, character, &hold, volume)?;
        let moving = left.min(item.quantity).min(room);

        if moving < 1 {
            break;
        }

        move_quantity(database, &item, moving, &hold, changes)?;
        left -= moving;
    }

    Ok(left.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::Caller;
    use crate::services::fitting::tests::{
        CANNON, FIRST_HIGH, FIRST_RIG, ROPE, SAIL, SECOND_HIGH, SHIP_ID, STATION_ID, ask,
        bob_at_the_shipyard, give, move_to, saved,
    };
    use crate::services::tests::call_to;
    use crate::services::values::key_val;

    const FIRST_MEDIUM: i64 = 19;

    fn numbers(pairs: &[(i64, i64)]) -> PyValue {
        let mut dict = Vec::new();

        for (key, number) in pairs {
            dict.push((PyValue::PyInteger(*key), PyValue::PyInteger(*number)));
        }

        PyValue::PyDict(dict)
    }

    /// The missing items, and how many items changed.
    fn apply_fitting(
        server: &Server,
        caller: &Caller,
        modules: &[(i64, i64)],
        cargo: &[(i64, i64)],
        fit_rigs: bool,
    ) -> (String, usize) {
        let fitting = key_val(vec![
            ("chargesByType", numbers(cargo)),
            ("dronesByType", numbers(&[])),
            ("modulesByFlag", numbers(modules)),
        ]);

        let args = vec![
            PyValue::PyInteger(SHIP_ID),
            PyValue::PyInteger(100),
            numbers(&[]),
            PyValue::PyInteger(STATION_ID),
            fitting,
            numbers(&[]),
            PyValue::PyBool(fit_rigs),
        ];

        let call = Call {
            args: PyValue::PyTuple(args),
            inventory: Some(SHIP_ID),
            ..call_to("invbroker", "FitFitting")
        };

        match crate::services::call(&call, caller, server) {
            Answer::Changed { result, changes } => (result.to_string(), changes.len()),
            other => panic!("expected changes, got {other:?}"),
        }
    }

    #[test]
    fn the_ship_gets_what_is_in_the_fitting() {
        let (server, caller) = bob_at_the_shipyard();
        let cannons = give(&server, &caller, CANNON, 5);
        let sail = give(&server, &caller, SAIL, 1);
        let rope = give(&server, &caller, ROPE, 9);

        let modules = [
            (FIRST_HIGH, CANNON),
            (SECOND_HIGH, CANNON),
            (FIRST_RIG, SAIL),
        ];
        let cargo = [(ROPE, 2)];

        // The stack of cannons, two cannons, the sail, and both parts of the rope
        let applied = apply_fitting(&server, &caller, &modules, &cargo, true);
        assert_eq!(applied, ("[]".to_string(), 6));

        assert_eq!(saved(&server, cannons.id).quantity, 3);
        assert_eq!(saved(&server, sail.id).flag_id, FIRST_RIG);
        assert_eq!(saved(&server, rope.id).quantity, 7);

        // The ship has everything now
        let applied = apply_fitting(&server, &caller, &modules, &cargo, true);
        assert_eq!(applied, ("[]".to_string(), 0));
    }

    #[test]
    fn missing_items_are_listed() {
        let (server, caller) = bob_at_the_shipyard();
        give(&server, &caller, CANNON, 1);
        give(&server, &caller, ROPE, 9);

        // Bob has one cannon, and none of them go in a medium slot. The hold has room for three
        // ropes
        let modules = [
            (FIRST_MEDIUM, CANNON),
            (FIRST_HIGH, CANNON),
            (SECOND_HIGH, CANNON),
        ];

        let (missing, _) = apply_fitting(&server, &caller, &modules, &[(ROPE, 5)], true);

        assert_eq!(missing, "[(101, 2), (110, 2)]");
    }

    #[test]
    fn other_modules_come_off_but_rigs_stay() {
        let (server, caller) = bob_at_the_shipyard();
        let sail = give(&server, &caller, SAIL, 1);
        let first = give(&server, &caller, CANNON, 1);
        let second = give(&server, &caller, CANNON, 1);

        move_to(&server, &caller, sail.id, SHIP_ID, FIRST_RIG);
        move_to(&server, &caller, first.id, SHIP_ID, FIRST_HIGH);
        apply_fitting(&server, &caller, &[], &[], true);

        assert_eq!(saved(&server, sail.id).location_id, SHIP_ID);
        assert_eq!(saved(&server, first.id).location_id, STATION_ID);
        assert_eq!(saved(&server, second.id).location_id, STATION_ID);
    }

    #[test]
    fn a_module_that_changes_slots_stays_online() {
        let (server, caller) = bob_at_the_shipyard();
        let cannon = give(&server, &caller, CANNON, 1);

        move_to(&server, &caller, cannon.id, SHIP_ID, FIRST_HIGH);
        ask(
            &server,
            &caller,
            "dogmaIM",
            "SetModuleOnline",
            &[SHIP_ID, cannon.id],
        );

        // It went to the hangar in between, but the client only hears about the new slot
        let applied = apply_fitting(&server, &caller, &[(SECOND_HIGH, CANNON)], &[], true);
        assert_eq!(applied, ("[]".to_string(), 1));

        let online = items::online_in(&server.lock_database(), SHIP_ID).unwrap();

        assert_eq!(saved(&server, cannon.id).flag_id, SECOND_HIGH);
        assert_eq!(online, vec![cannon.id]);
    }

    #[test]
    fn rigs_are_only_fitted_when_the_player_agreed() {
        let (server, caller) = bob_at_the_shipyard();
        let sail = give(&server, &caller, SAIL, 1);

        let applied = apply_fitting(&server, &caller, &[(FIRST_RIG, SAIL)], &[], false);

        assert_eq!(applied, ("[]".to_string(), 0));
        assert_eq!(saved(&server, sail.id).location_id, STATION_ID);
    }
}
