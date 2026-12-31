//! Putting modules online and offline.
//!
//! The client works out by itself whether the ship has enough CPU and power, and the server
//! checks it again.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::client::Server;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::fitting::modules;
use crate::services::fitting::slots::{Slot, has_effect};
use crate::services::fitting::stats::{self, CPU, POWER};
use crate::services::inventory::places::{Problem, find_item, refusal, refused};
use crate::services::values::integer_at;

/// The effect of every module that can be online.
pub const ONLINE: i64 = 16;

/// How far over a module can go, since adding up what modules need isn't exact.
const ROUNDING: f64 = 0.000001;

/// Changes one module: (ship, module). The client has already changed it on its side, and changes
/// it back if the server refuses.
pub fn set_module(call: &Call, character: &Character, server: &Server, online: bool) -> Answer {
    let module_id = match integer_at(&call.args, 1) {
        Some(module_id) => module_id,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();

    match set(&database, &server.game_data, character, module_id, online) {
        Ok(()) => Answer::StatsChanged(PyValue::PyNone),
        Err(problem) => refusal(problem),
    }
}

fn set(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    module_id: i64,
    online: bool,
) -> Result<(), Problem> {
    let module = find_item(database, character, module_id)?;

    if Slot::of_flag(module.flag_id).is_none() {
        return Err(refused("This module isn't fitted."));
    }

    if !has_effect(module.type_id, ONLINE, game_data) {
        return Err(refused("This module can't be put online or offline."));
    }

    if online && !skills::can_use(database, character.id, module.type_id, game_data)? {
        return Err(refused("You don't have the skills to use this module."));
    }

    if online {
        check_resources(database, game_data, character, &module)?;
    }

    items::set_online(database, module.id, online)?;
    Ok(())
}

/// Whether the ship has enough CPU and power left for the module. What the module adds to them
/// itself doesn't count yet.
fn check_resources(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    module: &Item,
) -> Result<(), Problem> {
    let ship = find_item(database, character, module.location_id)?;
    let modules = modules(database, &ship)?;
    let levels = skills::levels(database, character.id)?;
    let stats = stats::stats(&ship, &modules, &levels, game_data);

    for (fitted, module_stats) in modules.iter().zip(&stats.modules) {
        if fitted.item.id != module.id || fitted.online {
            continue;
        }

        for resource in [CPU, POWER] {
            let needed = resource.needed(module_stats);
            let left = resource.output(&stats) - resource.used(&stats, &modules);

            if needed > 0.0 && needed > left + ROUNDING {
                let name = resource.name;
                let unit = resource.unit;

                return Err(Problem::Refused(format!(
                    "This ship doesn't have enough {name}. This module needs {needed:.2} {unit}, \
                     and {left:.2} {unit} is left."
                )));
            }
        }
    }

    Ok(())
}
