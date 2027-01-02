//! Telling the client when the stats of its ship change.
//!
//! The fitting window works the stats out by itself. The rest of the client, such as the size of
//! the cargo hold, uses what the server sent last.

use std::collections::BTreeMap;

use static_data::{Attributes, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::clock;
use crate::items::{Change, Item};
use crate::services::dogma::ship_and_levels;
use crate::services::fitting::ammo_info::Notice;
use crate::services::fitting::slots::Slot;
use crate::services::fitting::stats;
use crate::services::values::text;

/// The stats the client has: those of the ship the character is in, and of its modules.
#[derive(Debug, Default, PartialEq)]
pub struct KnownStats {
    ship_id: Option<i64>,
    /// By item ID.
    items: BTreeMap<i64, Attributes>,
}

pub fn current(character: &Character, server: &Server) -> rusqlite::Result<KnownStats> {
    let (ship, modules, levels) = ship_and_levels(character, server)?;

    let ship = match ship {
        Some(ship) => ship,
        None => return Ok(KnownStats::default()),
    };

    let stats = stats::stats(&ship, &modules, &levels, &server.game_data);
    let mut items = BTreeMap::from([(ship.id, stats.ship)]);

    for (module, module_stats) in modules.iter().zip(stats.modules) {
        items.insert(module.item.id, module_stats.module);
    }

    Ok(KnownStats {
        ship_id: Some(ship.id),
        items,
    })
}

/// Whether any of these changes are to what's fitted to the ship.
pub fn is_refit(changes: &[Change], ship_id: Option<i64>) -> bool {
    let fitted =
        |item: &Item| Some(item.location_id) == ship_id && Slot::of_flag(item.flag_id).is_some();

    for change in changes {
        let was_fitted = match &change.before {
            Some(before) => fitted(before),
            None => false,
        };

        if was_fitted || fitted(&change.after) {
            return true;
        }
    }

    false
}

/// What tells the client about every stat that's different now. None if there aren't any, or if
/// the character is in another ship. The client asks for the stats of new ships and modules
/// itself.
pub fn notice(
    before: &KnownStats,
    after: &KnownStats,
    character_id: i64,
    game_data: &StaticData,
) -> Option<Notice> {
    if before.ship_id != after.ship_id {
        return None;
    }

    let mut changes = Vec::new();

    for (item_id, new) in &after.items {
        let old = match before.items.get(item_id) {
            Some(old) => old,
            None => continue,
        };

        for (attribute_id, new_value, old_value) in differences(old, new, game_data) {
            // Its name, the owner, the item, the attribute, when, the new value, the old value,
            // None
            changes.push(PyValue::PyTuple(vec![
                text("OnModuleAttributeChange"),
                PyValue::PyInteger(character_id),
                PyValue::PyInteger(*item_id),
                PyValue::PyInteger(attribute_id),
                PyValue::PyInteger(clock::now()),
                PyValue::PyFloat(new_value),
                PyValue::PyFloat(old_value),
                PyValue::PyNone,
            ]));
        }
    }

    if changes.is_empty() {
        return None;
    }

    let args = PyValue::PyTuple(vec![PyValue::PyList(changes)]);
    Some(("OnModuleAttributeChanges", args))
}

/// The attributes that differ, each with its new and old value. An attribute that's only in one
/// of them has its default in the other.
fn differences(old: &Attributes, new: &Attributes, game_data: &StaticData) -> Vec<(i64, f64, f64)> {
    let default = |id: &i64| match game_data.attribute_rules.get(id) {
        Some(rule) => rule.default,
        None => 0.0,
    };

    let mut found = Vec::new();

    for (id, new_value) in new {
        let old_value = match old.get(id) {
            Some(value) => *value,
            None => default(id),
        };

        if *new_value != old_value {
            found.push((*id, *new_value, old_value));
        }
    }

    for (id, old_value) in old {
        if !new.contains_key(id) {
            found.push((*id, default(id), *old_value));
        }
    }

    found
}
