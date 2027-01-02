//! What the client asks about the character that's in the game.
//!
//! Most of it doesn't exist yet, so most answers are empty. They still need the right shape: the
//! client reads them right away, and None stops whatever was loading.

pub mod achievements;
pub mod appearance;
pub mod assets;
pub mod bookmarks;
pub mod bounties;
pub mod contacts;
pub mod crimewatch;
pub mod decorations;
pub mod home_station;
pub mod jump_clones;
pub mod manager;
pub mod notepad;
pub mod notes;
pub mod portrait_upload;
pub mod skill_history;
pub mod skill_queue;
pub mod skills;
pub mod standings;

use crate::characters::saved::{self, Character};
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::integer_at;

/// The character whose ID is the call's first argument, who can be anyone's. The error is what to
/// answer without one.
pub fn asked_about(call: &Call, server: &Server) -> Result<Character, Box<Answer>> {
    let character_id = match integer_at(&call.args, 0) {
        Some(character_id) => character_id,
        None => return Err(Box::new(Answer::Unhandled)),
    };

    match saved::find(&server.lock_database(), character_id) {
        Ok(Some(character)) => Ok(character),
        Ok(None) => Err(Box::new(Answer::Unhandled)),
        Err(error) => {
            println!("Couldn't load character {character_id}: {error}");

            let reason = "The server couldn't load this character.";
            Err(Box::new(Answer::Refused(reason.to_string())))
        }
    }
}
