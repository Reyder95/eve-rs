//! Loading ammo into modules and unloading it.
//!
//! Loaded ammo is an item with the flag of its module's slot.

use rusqlite::Connection;
use static_data::{ItemType, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG, Item, LARGEST_STACK};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::dogma::{type_attributes, value};
use crate::services::fitting::slots::Slot;
use crate::services::inventory::HANGAR;
use crate::services::inventory::moving::move_quantity;
use crate::services::inventory::places::{
    Place, Problem, changed, check_room, find_item, find_place, refusal, refused, type_of,
    unit_volume,
};
use crate::services::values::{argument, integer_at};

/// The attributes for the groups of ammo a module takes.
const AMMO_GROUPS: [i64; 5] = [604, 605, 606, 609, 610];

/// Small, medium, large or extra large. Both the module and its ammo have it.
const AMMO_SIZE: i64 = 128;

/// Module capacity divided by ammo volume isn't exact.
const ROUNDING: f64 = 0.0000001;

/// Modules are always assembled, and ammo never is.
pub fn is_loaded(item: &Item) -> bool {
    Slot::of_flag(item.flag_id).is_some() && !item.assembled
}

/// The ammo in the slot with this flag.
pub fn find_loaded(
    database: &Connection,
    ship_id: i64,
    owner_id: i64,
    flag: i64,
) -> rusqlite::Result<Option<Item>> {
    for item in items::in_location(database, ship_id, owner_id)? {
        if item.flag_id == flag && is_loaded(&item) {
            return Ok(Some(item));
        }
    }

    Ok(None)
}

/// Moves the ammo in a module to the hangar, for when the module leaves its slot.
pub fn take_out(
    database: &Connection,
    character: &Character,
    module: &Item,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<()> {
    if Slot::of_flag(module.flag_id).is_none() {
        return Ok(());
    }

    let loaded = find_loaded(
        database,
        module.location_id,
        module.owner_id,
        module.flag_id,
    )?;

    if let Some(ammo) = loaded {
        let hangar = Place {
            id: character.station_id,
            flag_id: HANGAR_FLAG,
            capacity: None,
        };

        put_with_others(database, &ammo, ammo.quantity, &hangar, changes)?;
    }

    Ok(())
}

/// Loads modules: (ship, one module or several, stacks of ammo, where the stacks are).
pub fn load_ammo(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = integer_at(&call.args, 0);
    let module_ids = ids_at(&call.args, 1);
    let stack_ids = ids_at(&call.args, 2);

    let (ship_id, module_ids, stack_ids) = match (ship_id, module_ids, stack_ids) {
        (Some(ship_id), Some(module_ids), Some(stack_ids)) => (ship_id, module_ids, stack_ids),
        _ => return Answer::Unhandled,
    };

    changed(load(
        &mut server.lock_database(),
        &server.game_data,
        character,
        ship_id,
        &module_ids,
        &stack_ids,
    ))
}

/// Fills each module until the stacks are used up. Ammo of another type goes to where the new ammo
/// comes from. When one module can't be loaded, none of them are.
fn load(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ship_id: i64,
    module_ids: &[i64],
    stack_ids: &[i64],
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;

    let first = match stack_ids.first() {
        Some(id) => find_item(&transaction, character, *id)?,
        None => return Err(refused("There is no ammo to load.")),
    };

    let ammo_type = type_of(&first, game_data)?;

    if !skills::can_use(&transaction, character.id, ammo_type.id, game_data)? {
        return Err(refused("You don't have the skills to use this ammo."));
    }

    let source = find_place(
        &transaction,
        game_data,
        character,
        first.location_id,
        Some(first.flag_id),
    )?;

    let mut stacks: Vec<Item> = Vec::new();

    for id in stack_ids {
        let stack = find_item(&transaction, character, *id)?;
        let is_ammo = stack.type_id == ammo_type.id && source.holds(&stack);

        // A stack that's listed twice only counts once
        if is_ammo && !stacks.contains(&stack) {
            stacks.push(stack);
        }
    }

    let mut unloaded_volume = 0.0;
    let mut changes = Vec::new();

    for id in module_ids {
        let module = find_item(&transaction, character, *id)?;

        if module.location_id != ship_id || Slot::of_flag(module.flag_id).is_none() {
            return Err(refused("This module isn't fitted."));
        }

        let module_type = type_of(&module, game_data)?;
        let most = most_loaded(module_type, ammo_type, game_data);

        if most < 1 {
            return Err(refused("This module can't use this ammo."));
        }

        if stacks.is_empty() {
            break;
        }

        let slot = Place {
            id: ship_id,
            flag_id: module.flag_id,
            capacity: None,
        };

        let mut needed = most;

        if let Some(old) = find_loaded(&transaction, ship_id, character.id, module.flag_id)? {
            if old.type_id == ammo_type.id {
                needed = most - old.quantity;
            } else {
                let old_type = type_of(&old, game_data)?;
                source.check_takes(old_type, game_data)?;
                unloaded_volume += unit_volume(&old, old_type) * old.quantity as f64;
                put_with_others(&transaction, &old, old.quantity, &source, &mut changes)?;
            }
        }

        while needed > 0 && !stacks.is_empty() {
            let mut stack = stacks.remove(0);
            let quantity = needed.min(stack.quantity);

            put_with_others(&transaction, &stack, quantity, &slot, &mut changes)?;

            needed -= quantity;
            stack.quantity -= quantity;

            if stack.quantity > 0 {
                stacks.insert(0, stack);
            }
        }
    }

    check_room(&transaction, game_data, character, &source, unloaded_volume)?;

    transaction.commit()?;
    Ok(changes)
}

/// How much of this ammo the module holds. 0 if it can't use it.
fn most_loaded(module: &ItemType, ammo: &ItemType, game_data: &StaticData) -> i64 {
    let module_attributes = type_attributes(module.id, game_data);
    let ammo_attributes = type_attributes(ammo.id, game_data);
    let mut takes_group = false;

    for attribute in AMMO_GROUPS {
        if value(&module_attributes, attribute) as i64 == ammo.group_id {
            takes_group = true;
        }
    }

    let size = value(&module_attributes, AMMO_SIZE);
    let right_size = size == 0.0 || size == value(&ammo_attributes, AMMO_SIZE);

    if !takes_group || !right_size || ammo.volume <= 0.0 {
        return 0;
    }

    (module.capacity / ammo.volume + ROUNDING) as i64
}

/// Unloads modules: (ship, one module or several, where to, how much of it). Where to is a place,
/// a stack, or (place, owner, flag). The client also sends this before it unfits a module, loaded
/// or not. The answer is the stacks the ammo is in now, or None if there wasn't any.
pub fn unload_ammo(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = integer_at(&call.args, 0);
    let module_ids = ids_at(&call.args, 1);

    let (ship_id, module_ids) = match (ship_id, module_ids) {
        (Some(ship_id), Some(module_ids)) => (ship_id, module_ids),
        _ => return Answer::Unhandled,
    };

    let (target_id, flag) = match argument(&call.args, 2) {
        Some(PyValue::PyInteger(id)) => (*id, None),
        Some(PyValue::PyNone) => (character.station_id, None),
        Some(target) => match integer_at(target, 0) {
            Some(id) => (id, integer_at(target, 2)),
            None => return Answer::Unhandled,
        },
        None => return Answer::Unhandled,
    };

    let target_id = if target_id == HANGAR {
        character.station_id
    } else {
        target_id
    };

    let target = Target {
        id: target_id,
        flag,
        quantity: integer_at(&call.args, 3),
    };

    let result = unload(
        &mut server.lock_database(),
        &server.game_data,
        character,
        ship_id,
        &module_ids,
        &target,
    );

    let (changes, stack_ids) = match result {
        Ok(unloaded) => unloaded,
        Err(problem) => return refusal(problem),
    };

    let mut ids = Vec::new();

    for id in stack_ids {
        ids.push(PyValue::PyInteger(id));
    }

    let result = if ids.is_empty() {
        PyValue::PyNone
    } else {
        PyValue::PyList(ids)
    };

    Answer::Changed { result, changes }
}

/// Where unloaded ammo goes.
struct Target {
    /// The station, a ship, or a stack of the same ammo.
    id: i64,
    flag: Option<i64>,
    /// How much from each module. None is all of it.
    quantity: Option<i64>,
}

/// Returns what changed, and the stacks the ammo is in now.
fn unload(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ship_id: i64,
    module_ids: &[i64],
    target: &Target,
) -> Result<(Vec<Change>, Vec<i64>), Problem> {
    let transaction = database.transaction()?;
    let mut changes = Vec::new();
    let mut stack_ids = Vec::new();

    for id in module_ids {
        let module = find_item(&transaction, character, *id)?;

        if module.location_id != ship_id || Slot::of_flag(module.flag_id).is_none() {
            continue;
        }

        let ammo = match find_loaded(&transaction, ship_id, character.id, module.flag_id)? {
            Some(ammo) => ammo,
            None => continue,
        };

        let quantity = target.quantity.unwrap_or(ammo.quantity).min(ammo.quantity);

        if quantity < 1 {
            return Err(refused("This stack doesn't have that many items."));
        }

        let ammo_type = type_of(&ammo, game_data)?;
        let (place, stack) = find_target(&transaction, game_data, character, target, &ammo)?;
        place.check_takes(ammo_type, game_data)?;

        let stack_id = match stack {
            Some(stack) => put_on_stack(&transaction, &ammo, quantity, &stack, &mut changes)?,
            None => put_with_others(&transaction, &ammo, quantity, &place, &mut changes)?,
        };

        let volume = unit_volume(&ammo, ammo_type) * quantity as f64;
        check_room(&transaction, game_data, character, &place, volume)?;

        stack_ids.push(stack_id);
    }

    transaction.commit()?;
    Ok((changes, stack_ids))
}

/// The place to unload to, and the stack in it if the player picked one.
fn find_target(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    target: &Target,
    ammo: &Item,
) -> Result<(Place, Option<Item>), Problem> {
    if target.id != character.station_id {
        let item = find_item(database, character, target.id)?;

        if item.type_id == ammo.type_id && !is_loaded(&item) {
            if item.quantity + ammo.quantity > LARGEST_STACK {
                return Err(refused("One stack can't hold that many items."));
            }

            let flag = Some(item.flag_id);
            let place = find_place(database, game_data, character, item.location_id, flag)?;

            return Ok((place, Some(item)));
        }
    }

    let place = find_place(database, game_data, character, target.id, target.flag)?;
    Ok((place, None))
}

/// Moves ammo onto a stack of the same type in the place, or as a new stack if there isn't one.
/// Returns the ID of the stack.
fn put_with_others(
    database: &Connection,
    ammo: &Item,
    quantity: i64,
    place: &Place,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<i64> {
    let others = items::of_type(
        database,
        ammo.type_id,
        ammo.owner_id,
        place.id,
        place.flag_id,
    )?;

    for other in others {
        if !other.assembled && other.quantity + quantity <= LARGEST_STACK {
            return put_on_stack(database, ammo, quantity, &other, changes);
        }
    }

    move_quantity(database, ammo, quantity, place, changes)?;

    if quantity >= ammo.quantity {
        return Ok(ammo.id);
    }

    // Part of a stack becomes a new one, and its change is the last
    match changes.last() {
        Some(change) => Ok(change.after.id),
        None => Ok(ammo.id),
    }
}

fn put_on_stack(
    database: &Connection,
    ammo: &Item,
    quantity: i64,
    stack: &Item,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<i64> {
    let source = if quantity >= ammo.quantity {
        items::remove(database, ammo)?
    } else {
        items::change_quantity(database, ammo, ammo.quantity - quantity)?
    };

    let target = items::change_quantity(database, stack, stack.quantity + quantity)?;

    items::record(changes, source);
    items::record(changes, target);

    Ok(stack.id)
}

/// Item IDs in a call's arguments: one, or a list, tuple or set of them. None if it's anything
/// else.
fn ids_at(args: &PyValue, index: usize) -> Option<Vec<i64>> {
    let mut value = argument(args, index)?;

    // A set is an object that's created from a list
    if let PyValue::PyObjectEx { header, .. } = value {
        let arguments = argument(header, 1)?;
        value = argument(arguments, 0)?;
    }

    let values = match value {
        PyValue::PyInteger(id) => return Some(vec![*id]),
        PyValue::PyList(values) => values,
        PyValue::PyTuple(values) => values,
        _ => return None,
    };

    let mut ids = Vec::new();

    for value in values {
        match value {
            PyValue::PyInteger(id) => ids.push(*id),
            _ => return None,
        }
    }

    Some(ids)
}

#[cfg(test)]
#[path = "ammo_tests.rs"]
mod tests;
