//! The chat server. The client has a connection of its own for chat, which speaks XMPP over TLS.
//!
//! A player signs in to it with a code from the game connection. The code works once, and the
//! client asks for another each time it connects.

pub mod connection;
pub mod player_channels;

mod management;
mod outbox;
mod private;
mod queries;
mod reader;
mod rooms;
mod stanzas;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use static_data::StaticData;

use crate::characters::saved::Character;
use crate::random;
use crate::services::character_details::{character_type, find_location};
use outbox::Outbox;
use rooms::Rooms;

pub use management::{grant_ownership, invite};
pub use stanzas::DOMAIN;

/// The client can't be told to use another one.
pub const PORT: u16 = 5222;

const CODE_BYTES: usize = 16;
const CHANNEL_KEY_BYTES: usize = 8;

/// The reason in a declined invite that the client shows as the player being offline or
/// unreachable.
const UNREACHABLE: &str = "blocked";

#[derive(Default)]
pub struct Chat {
    /// The code each character can sign in with.
    codes: Mutex<HashMap<i64, String>>,
    /// The newest chat connection of each character.
    speakers: Mutex<HashMap<i64, Speaker>>,
    rooms: Rooms,
    next_connection: AtomicUsize,
}

/// What the others in a channel know about a player.
#[derive(Debug, PartialEq)]
struct Member {
    character_id: i64,
    name: String,
    corporation_id: i64,
    type_id: i64,
    gender: i64,
    gm: bool,
}

/// A player with a chat connection.
#[derive(Clone)]
struct Speaker {
    member: Arc<Member>,
    connection: usize,
    outbox: Outbox,
}

impl Chat {
    /// Replaces the character's code, if it has one.
    pub fn create_code(&self, character_id: i64) -> Result<String, String> {
        let code = random::hex(CODE_BYTES)?;
        lock(&self.codes).insert(character_id, code.clone());

        Ok(code)
    }

    /// Ends the character's chat, for when it leaves the game.
    pub fn disconnect(&self, character_id: i64) {
        lock(&self.codes).remove(&character_id);

        if let Some(speaker) = lock(&self.speakers).remove(&character_id) {
            speaker.outbox.close();
        }

        self.rooms.leave_conversations(character_id);
    }

    pub fn is_online(&self, character_id: i64) -> bool {
        lock(&self.speakers).contains_key(&character_id)
    }

    /// Opens a conversation and gives its channel, or None if the character is in too many. The
    /// other player is invited later, when the client sends the first line.
    pub fn open_private(
        &self,
        character_id: i64,
        opened_with: i64,
    ) -> Result<Option<String>, String> {
        let channel = private::channel(&random::hex(CHANNEL_KEY_BYTES)?);

        let opened = self.rooms.open_private(&channel, character_id, opened_with);

        Ok(opened.then_some(channel))
    }

    /// Invites a player to a private conversation or a player's channel that `from` is in. The key
    /// is for a channel with a password.
    fn invite(&self, channel: &str, from: i64, to: i64, key: Option<&str>) {
        let invited = lock(&self.speakers).get(&to).cloned();

        match invited {
            Some(speaker) if self.rooms.invite(channel, from, to) => {
                speaker.outbox.send(stanzas::invited(channel, from, key));
            }
            _ => self.decline(channel, to, from, UNREACHABLE),
        }
    }

    /// Tells `to` that the character doesn't accept the invite.
    fn decline(&self, channel: &str, character_id: i64, to: i64, reason: &str) {
        if !self.rooms.decline(channel, character_id, to) {
            return;
        }

        if let Some(speaker) = lock(&self.speakers).get(&to) {
            let declined = stanzas::declined(channel, character_id, reason);
            speaker.outbox.send(declined);
        }
    }

    /// Whether the code is right. It doesn't work again after this.
    fn use_code(&self, character_id: i64, code: &str) -> bool {
        let mut codes = lock(&self.codes);
        let right = codes.get(&character_id).is_some_and(|it| it == code);

        if right {
            codes.remove(&character_id);
        }

        right
    }

    fn sign_in(&self, character: &Character, gm: bool, outbox: Outbox) -> Speaker {
        let speaker = Speaker {
            member: Arc::new(Member::new(character, gm)),
            connection: self.next_connection.fetch_add(1, Ordering::Relaxed),
            outbox,
        };

        let before = lock(&self.speakers).insert(character.id, speaker.clone());

        if let Some(before) = before {
            before.outbox.close();
        }

        speaker
    }

    /// Does nothing if the character has a newer connection.
    fn sign_out(&self, speaker: &Speaker) {
        let mut speakers = lock(&self.speakers);
        let character_id = speaker.member.character_id;
        let newest = speakers.get(&character_id).map(|it| it.connection);

        if newest == Some(speaker.connection) {
            speakers.remove(&character_id);
        }
    }
}

impl Member {
    fn new(character: &Character, gm: bool) -> Self {
        Member {
            character_id: character.id,
            name: character.name.clone(),
            corporation_id: character.corporation_id,
            type_id: character_type(character.bloodline_id),
            gender: character.gender,
            gm,
        }
    }
}

/// The channels a character is always in: Local and its corporation's.
pub fn channels(character: &Character, game_data: &StaticData) -> Vec<String> {
    let mut channels = Vec::new();

    if let Some(system_id) = find_location(character.station_id, game_data).solar_system_id {
        channels.push(format!("local_{system_id}"));
    }

    channels.push(format!("corp_{}", character.corporation_id));
    channels
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn bob() -> Member {
        Member {
            character_id: 1,
            name: "Bob".to_string(),
            corporation_id: 5,
            type_id: 1386,
            gender: 0,
            gm: false,
        }
    }

    #[test]
    fn a_code_works_once() {
        let chat = Chat::default();
        let old = chat.create_code(1).unwrap();
        let new = chat.create_code(1).unwrap();

        assert!(!chat.use_code(1, &old));
        assert!(!chat.use_code(2, &new));
        assert!(chat.use_code(1, &new));
        assert!(!chat.use_code(1, &new));
    }

    #[test]
    fn leaving_the_game_cancels_the_code() {
        let chat = Chat::default();
        let code = chat.create_code(1).unwrap();
        chat.disconnect(1);

        assert!(!chat.use_code(1, &code));
    }
}
