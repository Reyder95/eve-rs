//! Fitting modules to ships.

pub mod ammo;
pub mod ammo_info;
pub mod applying;
pub mod online;
mod rules;
pub mod saved;
pub mod slots;
pub mod stat_changes;
pub mod stats;

use rusqlite::Connection;
use static_data::{ItemType, StaticData};

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::dogma::{type_attributes, value};
use crate::services::fitting::slots::Slot;
use crate::services::inventory::places::{Problem, changed, find_item, is_ship, refused, type_of};
use crate::services::values::integer_at;

/// The client sends this instead of a slot's flag for "any free slot".
const ANY_SLOT: i64 = 0;

const MODULE_CATEGORY: i64 = 7;
const SUBSYSTEM_CATEGORY: i64 = 32;

/// A module fitted to a ship.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub item: Item,
    pub online: bool,
    pub ammo: Option<Item>,
}

/// The modules on a ship, whether each one is online, and the ammo in it.
pub fn modules(database: &Connection, ship: &Item) -> rusqlite::Result<Vec<Module>> {
    let online = items::online_in(database, ship.id)?;
    let mut modules = Vec::new();
    let mut loaded = Vec::new();

    for item in items::in_location(database, ship.id, ship.owner_id)? {
        if ammo::is_loaded(&item) {
            loaded.push(item);
        } else if Slot::of_flag(item.flag_id).is_some() {
            modules.push(Module {
                online: online.contains(&item.id),
                item,
                ammo: None,
            });
        }
    }

    for ammo in loaded {
        for module in &mut modules {
            if module.item.flag_id == ammo.flag_id {
                module.ammo = Some(ammo.clone());
            }
        }
    }

    Ok(modules)
}

/// Whether moving these items to this flag means fitting them. With no flag for a slot, it does
/// when they're all modules and they're going to a ship.
pub fn is_fitting(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    item_ids: &[i64],
    place_id: i64,
    flag: Option<i64>,
) -> Result<bool, Problem> {
    let flag = match flag {
        Some(flag) => flag,
        None => return Ok(false),
    };

    if Slot::of_flag(flag).is_some() {
        return Ok(true);
    }

    if flag != ANY_SLOT || place_id == character.station_id {
        return Ok(false);
    }

    for id in item_ids {
        let item = find_item(database, character, *id)?;
        let item_type = type_of(&item, game_data)?;

        let category_id = match game_data.groups.get(&item_type.group_id) {
            Some(group) => group.category_id,
            None => return Ok(false),
        };

        if category_id != MODULE_CATEGORY && category_id != SUBSYSTEM_CATEGORY {
            return Ok(false);
        }
    }

    Ok(true)
}

/// Fits one of each item to the ship, in the slot with this flag or any free one.
pub fn fit(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    item_ids: &[i64],
    ship_id: i64,
    flag: i64,
) -> Result<Vec<Change>, Problem> {
    let ship = find_ship(database, game_data, character, ship_id)?;
    let ship_type = type_of(&ship, game_data)?;
    let mut changes = Vec::new();

    for id in item_ids {
        let item = find_item(database, character, *id)?;

        if item.location_id == ship.id && item.flag_id == flag {
            continue;
        }

        let item_type = type_of(&item, game_data)?;
        let mut fitted = Vec::new();

        for module in modules(database, &ship)? {
            if module.item.id != item.id {
                fitted.push(module.item);
            }
        }

        let flag = find_slot(item_type, ship_type, &fitted, flag, game_data)?;

        if !skills::can_use(database, character.id, item.type_id, game_data)? {
            return Err(refused("You don't have the skills to use this module."));
        }

        rules::check(item_type, ship_type, &fitted, game_data)?;
        put_in_slot(database, &item, &ship, flag, &mut changes)?;
    }

    Ok(changes)
}

/// A ship of the character's that modules can be fitted to.
fn find_ship(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ship_id: i64,
) -> Result<Item, Problem> {
    let ship = find_item(database, character, ship_id)?;
    let ship_type = type_of(&ship, game_data)?;

    if !ship.assembled || !is_ship(ship_type, game_data) {
        return Err(refused("Modules can only be fitted to an assembled ship."));
    }

    if ship.location_id != character.station_id {
        return Err(refused("This ship is somewhere else."));
    }

    Ok(ship)
}

/// The flag of the slot the module goes in. `wanted` is the one the player picked, or `ANY_SLOT`.
fn find_slot(
    module: &ItemType,
    ship: &ItemType,
    fitted: &[Item],
    wanted: i64,
    game_data: &StaticData,
) -> Result<i64, Problem> {
    let slot = match Slot::of_type(module.id, game_data) {
        Some(slot) => slot,
        None => return Err(refused("This item can't be fitted yet.")),
    };

    let ship_attributes = type_attributes(ship.id, game_data);
    let count = value(&ship_attributes, slot.count_attribute()) as i64;
    let flags = slot.first_flag()..slot.first_flag() + count;
    let taken = |flag: i64| fitted.iter().any(|item| item.flag_id == flag);

    if wanted != ANY_SLOT {
        if !flags.contains(&wanted) {
            return Err(refused("This module doesn't go in this slot."));
        }

        if taken(wanted) {
            return Err(refused("This slot already has a module."));
        }

        return Ok(wanted);
    }

    for flag in flags {
        if !taken(flag) {
            return Ok(flag);
        }
    }

    Err(refused("This ship has no free slots for this module."))
}

/// Takes one from a stack. The module's change is always the last one.
fn put_in_slot(
    database: &Connection,
    item: &Item,
    ship: &Item,
    flag: i64,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<()> {
    if item.quantity > 1 {
        let rest = items::change_quantity(database, item, item.quantity - 1)?;
        let part = items::create_stack(database, item.type_id, item.owner_id, ship.id, flag, 1)?;
        let assembled = items::assemble(database, &part)?;

        items::record(changes, rest);

        changes.push(Change {
            before: None,
            after: assembled.after,
        });

        return Ok(());
    }

    // The client keeps a module online when it only goes to another slot of the same ship
    let stays_online = item.location_id == ship.id
        && Slot::of_flag(item.flag_id).is_some()
        && items::online_in(database, ship.id)?.contains(&item.id);

    // Ammo stays in a module that goes to another slot
    if item.location_id == ship.id {
        let loaded = ammo::find_loaded(database, ship.id, item.owner_id, item.flag_id)?;

        if let Some(ammo) = loaded {
            let moved = items::change_location(database, &ammo, ship.id, flag)?;
            items::record(changes, moved);
        }
    }

    let mut change = items::change_location(database, item, ship.id, flag)?;

    if !item.assembled {
        let assembled = items::assemble(database, &change.after)?;
        change.after = assembled.after;
    }

    if stays_online {
        items::set_online(database, item.id, true)?;
    }

    changes.push(change);
    Ok(())
}

/// Moves every module of the bound ship to the hangar. Rigs stay, since they can't be removed.
pub fn strip_fitting(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = match call.inventory {
        Some(ship_id) => ship_id,
        None => return Answer::Unhandled,
    };

    changed(strip(&mut server.lock_database(), character, ship_id))
}

fn strip(
    database: &mut Connection,
    character: &Character,
    ship_id: i64,
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let ship = find_item(&transaction, character, ship_id)?;
    let mut changes = Vec::new();

    for module in modules(&transaction, &ship)? {
        if Slot::of_flag(module.item.flag_id) == Some(Slot::Rig) {
            continue;
        }

        ammo::take_out(&transaction, character, &module.item, &mut changes)?;

        let station_id = character.station_id;
        let moved = items::change_location(&transaction, &module.item, station_id, HANGAR_FLAG)?;
        changes.push(moved);
    }

    transaction.commit()?;
    Ok(changes)
}

/// Destroys a rig: (rig). The client asks the player first.
pub fn destroy_rig(call: &Call, character: &Character, server: &Server) -> Answer {
    let rig_id = match integer_at(&call.args, 0) {
        Some(rig_id) => rig_id,
        None => return Answer::Unhandled,
    };

    changed(destroy(&server.lock_database(), character, rig_id))
}

fn destroy(
    database: &Connection,
    character: &Character,
    rig_id: i64,
) -> Result<Vec<Change>, Problem> {
    let rig = find_item(database, character, rig_id)?;

    if Slot::of_flag(rig.flag_id) != Some(Slot::Rig) {
        return Err(refused("Only fitted rigs can be destroyed this way."));
    }

    let removed = items::remove(database, &rig)?;
    Ok(vec![removed])
}

#[cfg(test)]
pub mod tests;
