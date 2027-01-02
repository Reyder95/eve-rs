//! Who is in the game, wherever they are. Players who watch each other are told when one of them
//! enters or leaves, and everyone is told about their new notifications.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::characters::notifications::Notification;

/// The characters in the game, by ID. They're removed when they leave it.
#[derive(Default)]
pub struct Presence(Mutex<HashMap<i64, Present>>);

/// What a character in the game is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A contact entered the game.
    LoggedOn(i64),
    /// A contact left it.
    LoggedOff(i64),
    Notified(Notification),
    /// A text to show on the screen.
    Message(String),
    /// A chat channel the character is in has another name.
    ChannelRenamed,
}

struct Present {
    connection: usize,
    events: UnboundedSender<Event>,
}

/// A character that entered the game.
pub struct Entered {
    /// What it's told from now on.
    pub events: UnboundedReceiver<Event>,
    /// False if an older connection was still playing the character.
    pub is_new: bool,
}

impl Presence {
    pub fn enter(&self, character_id: i64, connection: usize) -> Entered {
        let (sender, events) = mpsc::unbounded_channel();

        let present = Present {
            connection,
            events: sender,
        };

        Entered {
            events,
            is_new: self.lock().insert(character_id, present).is_none(),
        }
    }

    /// False if a newer connection is playing the character, which then stays in the game.
    pub fn leave(&self, character_id: i64, connection: usize) -> bool {
        let mut characters = self.lock();

        let is_newest = characters
            .get(&character_id)
            .is_some_and(|present| present.connection == connection);

        if is_newest {
            characters.remove(&character_id);
        }

        is_newest
    }

    pub fn is_online(&self, character_id: i64) -> bool {
        self.lock().contains_key(&character_id)
    }

    /// Tells the ones of these characters that are in the game.
    pub fn tell(&self, character_ids: &[i64], event: &Event) {
        let characters = self.lock();

        for id in character_ids {
            if let Some(present) = characters.get(id) {
                // Fails when that client is disconnecting
                let _ = present.events.send(event.clone());
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i64, Present>> {
        match self.0.lock() {
            Ok(characters) => characters,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_characters_in_the_game_are_told() {
        let presence = Presence::default();
        let mut bob = presence.enter(1, 10);
        let mut ann = presence.enter(2, 11);

        presence.tell(&[1, 3], &Event::LoggedOn(2));

        assert_eq!(bob.events.try_recv(), Ok(Event::LoggedOn(2)));
        assert!(ann.events.try_recv().is_err());

        assert!(presence.leave(1, 10));
        assert!(!presence.is_online(1));
        assert!(presence.is_online(2));
    }

    #[test]
    fn logging_in_again_keeps_the_character_in_the_game() {
        let presence = Presence::default();

        assert!(presence.enter(1, 10).is_new);
        assert!(!presence.enter(1, 11).is_new);

        assert!(!presence.leave(1, 10));
        assert!(presence.is_online(1));

        assert!(presence.leave(1, 11));
        assert!(!presence.leave(1, 11));
    }
}
