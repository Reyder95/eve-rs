//! Private conversations: who can join each one, and its last lines for players who join later.
//!
//! The client only invites the other player with its first line, so that line is always said before
//! they join.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem;
use std::sync::Arc;

const PREFIX: &str = "private_";

/// How many conversations a character can be in or invited to.
const MOST_CONVERSATIONS: usize = 50;

const MOST_LINES: usize = 50;

/// The conversations by channel name. One is removed when nobody can join it anymore.
#[derive(Default)]
pub struct Conversations(HashMap<String, Conversation>);

struct Conversation {
    /// Who it was opened with. The client closes it if they decline.
    opened_with: i64,
    members: BTreeMap<i64, Access>,
    lines: VecDeque<Arc<str>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Invited,
    /// Also while they're disconnected, so they can join again.
    Joined,
}

pub fn channel(key: &str) -> String {
    format!("{PREFIX}{key}")
}

pub fn is_private(channel: &str) -> bool {
    channel.starts_with(PREFIX)
}

impl Conversations {
    /// Gives false if the character is in too many.
    pub fn open(&mut self, channel: &str, character_id: i64, opened_with: i64) -> bool {
        if self.is_full(character_id) {
            return false;
        }

        let conversation = Conversation {
            opened_with,
            members: BTreeMap::from([(character_id, Access::Invited)]),
            lines: VecDeque::new(),
        };

        self.0.insert(channel.to_string(), conversation);
        true
    }

    pub fn is_open(&self, channel: &str) -> bool {
        self.0.contains_key(channel)
    }

    pub fn has_member(&self, channel: &str, character_id: i64) -> bool {
        self.0
            .get(channel)
            .is_some_and(|it| it.members.contains_key(&character_id))
    }

    /// Gives false if the one inviting isn't in it, or if the other is in too many.
    pub fn invite(&mut self, channel: &str, from: i64, to: i64) -> bool {
        if !self.has_member(channel, from) || self.is_full(to) {
            return false;
        }

        if let Some(conversation) = self.0.get_mut(channel) {
            conversation.members.entry(to).or_insert(Access::Invited);
        }

        true
    }

    /// Gives false if the character has nothing to decline, or if it answers someone who isn't in
    /// the conversation.
    pub fn decline(&mut self, channel: &str, character_id: i64, to: i64) -> bool {
        let Some(conversation) = self.0.get_mut(channel) else {
            return false;
        };

        let opened_with = conversation.opened_with == character_id;
        let access = conversation.members.get(&character_id);

        let can_decline = match access {
            Some(Access::Invited) => true,
            Some(Access::Joined) => false,
            None => opened_with,
        };

        if !can_decline || !conversation.members.contains_key(&to) {
            return false;
        }

        conversation.members.remove(&character_id);

        if opened_with {
            self.0.remove(channel);
        }

        true
    }

    /// The lines the character hasn't seen, or None if it can't join. The client shows every line
    /// it gets, so a player who joins again after a lost connection doesn't get them twice.
    pub fn join(&mut self, channel: &str, character_id: i64) -> Option<Vec<Arc<str>>> {
        let conversation = self.0.get_mut(channel)?;
        let access = conversation.members.get_mut(&character_id)?;

        match mem::replace(access, Access::Joined) {
            Access::Invited => Some(conversation.lines.iter().cloned().collect()),
            Access::Joined => Some(Vec::new()),
        }
    }

    pub fn add_line(&mut self, channel: &str, line: Arc<str>) {
        let Some(conversation) = self.0.get_mut(channel) else {
            return;
        };

        if conversation.lines.len() == MOST_LINES {
            conversation.lines.pop_front();
        }

        conversation.lines.push_back(line);
    }

    /// The character needs a new invite to join again.
    pub fn leave(&mut self, channel: &str, character_id: i64) {
        let Some(conversation) = self.0.get_mut(channel) else {
            return;
        };

        conversation.members.remove(&character_id);

        if conversation.members.is_empty() {
            self.0.remove(channel);
        }
    }

    pub fn leave_all(&mut self, character_id: i64) {
        self.0.retain(|_, conversation| {
            conversation.members.remove(&character_id);
            !conversation.members.is_empty()
        });
    }

    fn is_full(&self, character_id: i64) -> bool {
        let conversations = self
            .0
            .values()
            .filter(|it| it.members.contains_key(&character_id));

        conversations.count() >= MOST_CONVERSATIONS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOB: i64 = 1;
    const ANN: i64 = 2;
    const CARL: i64 = 3;

    fn bob_and_ann() -> Conversations {
        let mut conversations = Conversations::default();
        assert!(conversations.open("private_a", BOB, ANN));
        conversations.join("private_a", BOB).unwrap();
        conversations
    }

    #[test]
    fn the_first_join_gets_the_lines_said_before() {
        let mut conversations = bob_and_ann();
        assert!(conversations.join("private_a", ANN).is_none());

        for number in 0..MOST_LINES + 5 {
            conversations.add_line("private_a", number.to_string().into());
        }

        assert!(conversations.invite("private_a", BOB, ANN));
        let lines = conversations.join("private_a", ANN).unwrap();
        assert_eq!(lines.len(), MOST_LINES);
        assert_eq!(lines[0].as_ref(), "5");

        // Inviting someone who's already there changes nothing
        assert!(conversations.invite("private_a", BOB, ANN));
        assert!(conversations.join("private_a", ANN).unwrap().is_empty());
    }

    #[test]
    fn only_members_can_invite() {
        let mut conversations = bob_and_ann();

        assert!(!conversations.invite("private_a", CARL, CARL));
        assert!(!conversations.invite("private_b", BOB, ANN));
        assert!(conversations.join("private_a", CARL).is_none());
    }

    #[test]
    fn it_ends_when_the_other_player_declines() {
        let mut conversations = bob_and_ann();
        conversations.invite("private_a", BOB, ANN);
        conversations.invite("private_a", BOB, CARL);

        assert!(conversations.decline("private_a", CARL, BOB));
        assert!(!conversations.decline("private_a", CARL, BOB));
        assert!(conversations.is_open("private_a"));

        assert!(!conversations.decline("private_a", ANN, CARL));
        assert!(conversations.decline("private_a", ANN, BOB));
        assert!(!conversations.is_open("private_a"));
    }

    #[test]
    fn a_player_who_joined_can_not_decline() {
        let mut conversations = bob_and_ann();
        conversations.invite("private_a", BOB, ANN);
        conversations.join("private_a", ANN);

        assert!(!conversations.decline("private_a", ANN, BOB));
        assert!(conversations.is_open("private_a"));
    }

    #[test]
    fn it_ends_when_everyone_has_left() {
        let mut conversations = bob_and_ann();
        conversations.invite("private_a", BOB, ANN);

        conversations.leave("private_a", BOB);
        assert!(conversations.join("private_a", BOB).is_none());
        assert!(conversations.is_open("private_a"));

        conversations.leave_all(ANN);
        assert!(!conversations.is_open("private_a"));
    }

    #[test]
    fn a_character_can_not_be_in_too_many() {
        let mut conversations = Conversations::default();

        for number in 0..MOST_CONVERSATIONS {
            assert!(conversations.open(&channel(&number.to_string()), BOB, ANN));
        }

        assert!(!conversations.open("private_more", BOB, ANN));
        assert!(conversations.open("private_ann", ANN, BOB));
        assert!(!conversations.invite("private_ann", ANN, BOB));
    }
}
