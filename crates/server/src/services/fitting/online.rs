//! Putting modules online and offline.
//!
//! The client works out by itself whether the ship has enough CPU and power. The server doesn't
//! check that yet.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::client::Server;
use crate::items;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::fitting::slots::{Slot, has_effect};
use crate::services::inventory::places::{Problem, find_item, refusal, refused};
use crate::services::values::integer_at;

/// The effect of every module that can be online.
pub const ONLINE: i64 = 16;

/// Changes one module: (ship, module). The client has already changed it on its side, and changes
/// it back if the server refuses.
pub fn set_module(call: &Call, character: &Character, server: &Server, online: bool) -> Answer {
    let module_id = match integer_at(&call.args, 1) {
        Some(module_id) => module_id,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();

    match set(&database, &server.game_data, character, module_id, online) {
        Ok(()) => Answer::Result(PyValue::PyNone),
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

    items::set_online(database, module.id, online)?;
    Ok(())
}
