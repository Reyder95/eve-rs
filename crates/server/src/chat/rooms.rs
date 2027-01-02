//! Who is in each chat channel. Everyone there is told when someone joins, speaks or leaves.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use super::player_channels::rights::Standing;
use super::private::{self, Conversations};
use super::{Member, Speaker, player_channels, stanzas};

type Room = BTreeMap<i64, Occupant>;

#[derive(Default)]
pub struct Rooms(Mutex<Channels>);

#[derive(Default)]
struct Channels {
    /// Who's there by channel, and then by character ID. A channel is removed when it's empty.
    rooms: HashMap<String, Room>,
    conversations: Conversations,
}

struct Occupant {
    speaker: Speaker,
    standing: Standing,
}

impl Rooms {
    /// Joins a channel where everyone can speak. Gives false if it's a private conversation that
    /// the player isn't invited to.
    pub fn join(&self, channel: &str, speaker: &Speaker, request_id: &str) -> bool {
        self.join_as(Standing::Speaker, channel, speaker, request_id)
    }

    /// The client can join a channel it's already in. It only gets the answer then.
    pub fn join_as(
        &self,
        standing: Standing,
        channel: &str,
        speaker: &Speaker,
        request_id: &str,
    ) -> bool {
        let member = &speaker.member;
        let mut channels = self.lock();
        let mut said_before = Vec::new();

        if private::is_private(channel) {
            match channels.conversations.join(channel, member.character_id) {
                Some(lines) => said_before = lines,
                None => return false,
            }
        }

        let room = channels.rooms.entry(channel.to_string()).or_default();

        let answer = stanzas::joined(channel, member, &standing, request_id);
        let arrived: Arc<str> = stanzas::arrived(channel, member, &standing).into();

        let occupant = Occupant {
            speaker: speaker.clone(),
            standing,
        };

        let before = room.insert(member.character_id, occupant);

        let was_connected = before.as_ref().map(|before| before.speaker.connection);

        speaker.outbox.send(answer);

        if was_connected != Some(speaker.connection) {
            let others: String = others(room, speaker)
                .map(|other| stanzas::present(channel, &other.speaker.member, &other.standing))
                .collect();

            if !others.is_empty() {
                speaker.outbox.send(others);
            }
        }

        // The others already see a player whose old connection hasn't left yet
        if before.is_none() {
            for other in others(room, speaker) {
                other.speaker.outbox.send(arrived.clone());
            }
        }

        for line in said_before {
            speaker.outbox.send(line);
        }

        true
    }

    pub fn speak(&self, channel: &str, speaker: &Speaker, message_id: &str, text: &str) {
        let character_id = speaker.member.character_id;
        let mut channels = self.lock();

        let can_speak = channels
            .find(channel, character_id)
            .is_some_and(|it| !matches!(it.standing, Standing::Listener(_)));

        if !can_speak {
            // The client sends its first line right after the invite. If that was declined, the
            // player has already been told.
            if !private::is_private(channel) {
                let refused = stanzas::can_not_speak(channel, character_id, message_id);
                speaker.outbox.send(refused);
            }

            return;
        }

        let line: Arc<str> = stanzas::line(channel, character_id, message_id, text).into();
        channels.send_all(channel, &line);
        channels.conversations.add_line(channel, line);
    }

    /// Sends a message to everyone in the channel.
    pub fn send_all(&self, channel: &str, message: impl Into<Arc<str>>) {
        self.lock().send_all(channel, &message.into());
    }

    pub fn members(&self, channel: &str) -> Vec<Arc<Member>> {
        self.lock().rooms.get(channel).map_or(Vec::new(), |room| {
            room.values().map(|it| it.speaker.member.clone()).collect()
        })
    }

    /// Whether this connection of the player is in the channel.
    pub fn is_in(&self, channel: &str, speaker: &Speaker) -> bool {
        self.lock()
            .find(channel, speaker.member.character_id)
            .is_some_and(|it| it.speaker.connection == speaker.connection)
    }

    pub fn is_listener(&self, channel: &str, character_id: i64) -> bool {
        self.lock()
            .find(channel, character_id)
            .is_some_and(|it| matches!(it.standing, Standing::Listener(_)))
    }

    /// Changes what a player can do in a channel, and tells everyone there if it's different.
    pub fn set_standing(&self, channel: &str, character_id: i64, standing: Standing) {
        let mut channels = self.lock();

        let Some(occupant) = channels
            .rooms
            .get_mut(channel)
            .and_then(|room| room.get_mut(&character_id))
        else {
            return;
        };

        if occupant.standing == standing {
            return;
        }

        let member = occupant.speaker.member.clone();
        let changed = stanzas::present(channel, &member, &standing);
        let is_operator = standing.is_operator();
        let before = std::mem::replace(&mut occupant.standing, standing);

        // The client of a muted player only lets them speak again once they're a normal speaker
        if is_operator && matches!(before, Standing::Listener(_)) {
            let speaker = stanzas::present(channel, &member, &Standing::Speaker);
            channels.send_all(channel, &speaker.into());
        }

        channels.send_all(channel, &changed.into());
    }

    /// Gives false if the character is in too many conversations.
    pub fn open_private(&self, channel: &str, character_id: i64, opened_with: i64) -> bool {
        self.lock()
            .conversations
            .open(channel, character_id, opened_with)
    }

    /// Gives false if the player can't be invited, or is already in the channel.
    pub fn invite(&self, channel: &str, from: i64, to: i64) -> bool {
        let mut channels = self.lock();

        if player_channels::id(channel).is_some() {
            let is_in = |id| channels.find(channel, id).is_some();
            return is_in(from) && !is_in(to);
        }

        channels.conversations.invite(channel, from, to)
    }

    /// Gives false if there was nothing to decline.
    pub fn decline(&self, channel: &str, character_id: i64, to: i64) -> bool {
        let mut channels = self.lock();

        if player_channels::id(channel).is_some() {
            let is_in = |id| channels.find(channel, id).is_some();
            return is_in(to) && !is_in(character_id);
        }

        let declined = channels.conversations.decline(channel, character_id, to);

        if declined && !channels.conversations.is_open(channel) {
            channels.rooms.remove(channel);
        }

        declined
    }

    /// How many players are in a channel. None if it's a private conversation that the character
    /// isn't in.
    pub fn occupants(&self, channel: &str, character_id: i64) -> Option<usize> {
        let channels = self.lock();
        let is_member = channels.conversations.has_member(channel, character_id);

        if private::is_private(channel) && !is_member {
            return None;
        }

        Some(channels.rooms.get(channel).map_or(0, Room::len))
    }

    /// Takes everyone out of a deleted channel. The client closes a channel when it's told that its
    /// own player left.
    pub fn remove(&self, channel: &str) {
        let Some(room) = self.lock().rooms.remove(channel) else {
            return;
        };

        for (character_id, occupant) in &room {
            let left = stanzas::left(channel, *character_id);
            occupant.speaker.outbox.send(left);
        }
    }

    /// Takes one player out of a channel. The player is told too, which closes it.
    pub fn remove_player(&self, channel: &str, character_id: i64) {
        let mut channels = self.lock();
        let left = stanzas::left(channel, character_id);
        channels.send_all(channel, &left.into());
        channels.take_out(channel, character_id);
    }

    /// Leaves a channel because the player closed it. A private conversation then needs a new
    /// invite.
    pub fn close(&self, channel: &str, speaker: &Speaker) {
        self.leave(channel, speaker);

        self.lock()
            .conversations
            .leave(channel, speaker.member.character_id);
    }

    pub fn leave_conversations(&self, character_id: i64) {
        self.lock().conversations.leave_all(character_id);
    }

    /// Does nothing if a newer connection of the same player is in the channel.
    pub fn leave(&self, channel: &str, speaker: &Speaker) {
        let character_id = speaker.member.character_id;
        let mut channels = self.lock();

        let connected = channels
            .find(channel, character_id)
            .map(|it| it.speaker.connection);

        if connected != Some(speaker.connection) {
            return;
        }

        channels.take_out(channel, character_id);
        let left = stanzas::left(channel, character_id);
        channels.send_all(channel, &left.into());
    }

    fn lock(&self) -> MutexGuard<'_, Channels> {
        match self.0.lock() {
            Ok(channels) => channels,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Channels {
    fn find(&self, channel: &str, character_id: i64) -> Option<&Occupant> {
        self.rooms.get(channel)?.get(&character_id)
    }

    fn send_all(&self, channel: &str, message: &Arc<str>) {
        let Some(room) = self.rooms.get(channel) else {
            return;
        };

        for occupant in room.values() {
            occupant.speaker.outbox.send(message.clone());
        }
    }

    fn take_out(&mut self, channel: &str, character_id: i64) {
        let Some(room) = self.rooms.get_mut(channel) else {
            return;
        };

        room.remove(&character_id);

        if room.is_empty() {
            self.rooms.remove(channel);
        }
    }
}

fn others<'a>(room: &'a Room, speaker: &Speaker) -> impl Iterator<Item = &'a Occupant> {
    let character_id = speaker.member.character_id;

    room.values()
        .filter(move |other| other.speaker.member.character_id != character_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Member;
    use crate::chat::outbox::Outbox;
    use tokio::sync::mpsc::Receiver;

    const ROOM: &str = "corp_5";

    fn speaker(character_id: i64, connection: usize) -> (Speaker, Receiver<Arc<str>>) {
        let (outbox, waiting) = Outbox::new();

        let member = Member {
            character_id,
            name: format!("Player {character_id}"),
            corporation_id: 5,
            type_id: 1386,
            gender: 0,
            gm: false,
        };

        let speaker = Speaker {
            member: Arc::new(member),
            connection,
            outbox,
        };

        (speaker, waiting)
    }

    fn next(waiting: &mut Receiver<Arc<str>>) -> String {
        waiting.try_recv().unwrap().to_string()
    }

    #[test]
    fn everyone_hears_who_joins_speaks_and_leaves() {
        let rooms = Rooms::default();
        let (bob, mut for_bob) = speaker(1, 10);
        let (ann, mut for_ann) = speaker(2, 11);

        rooms.join(ROOM, &bob, "id1");
        assert_eq!(
            next(&mut for_bob),
            stanzas::joined(ROOM, &bob.member, &Standing::Speaker, "id1")
        );

        rooms.join(ROOM, &ann, "id1");
        assert_eq!(
            next(&mut for_bob),
            stanzas::present(ROOM, &ann.member, &Standing::Speaker)
        );
        assert_eq!(
            next(&mut for_ann),
            stanzas::joined(ROOM, &ann.member, &Standing::Speaker, "id1")
        );
        assert_eq!(
            next(&mut for_ann),
            stanzas::present(ROOM, &bob.member, &Standing::Speaker)
        );

        rooms.speak(ROOM, &ann, "id2", "hello");
        let line = stanzas::line(ROOM, 2, "id2", "hello");
        assert_eq!(next(&mut for_bob), line);
        assert_eq!(next(&mut for_ann), line);

        rooms.leave(ROOM, &ann);
        assert_eq!(next(&mut for_bob), stanzas::left(ROOM, 2));
        assert!(for_ann.try_recv().is_err());

        rooms.leave(ROOM, &bob);
        assert!(rooms.lock().rooms.is_empty());
    }

    #[test]
    fn joining_twice_only_answers_the_player() {
        let rooms = Rooms::default();
        let (bob, mut for_bob) = speaker(1, 10);
        let (ann, mut for_ann) = speaker(2, 11);

        rooms.join(ROOM, &bob, "id1");
        rooms.join(ROOM, &ann, "id1");
        while for_bob.try_recv().is_ok() {}
        while for_ann.try_recv().is_ok() {}

        rooms.join(ROOM, &ann, "id2");
        assert_eq!(
            next(&mut for_ann),
            stanzas::joined(ROOM, &ann.member, &Standing::Speaker, "id2")
        );
        assert!(for_ann.try_recv().is_err());
        assert!(for_bob.try_recv().is_err());
    }

    #[test]
    fn a_new_connection_takes_over_from_the_old_one() {
        let rooms = Rooms::default();
        let (bob, mut for_bob) = speaker(1, 10);
        let (old, _old_waiting) = speaker(2, 11);
        let (new, mut for_new) = speaker(2, 12);

        rooms.join(ROOM, &bob, "id1");
        rooms.join(ROOM, &old, "id1");
        while for_bob.try_recv().is_ok() {}

        rooms.join(ROOM, &new, "id1");
        rooms.leave(ROOM, &old);
        assert!(for_bob.try_recv().is_err());
        assert_eq!(
            next(&mut for_new),
            stanzas::joined(ROOM, &new.member, &Standing::Speaker, "id1")
        );
        assert_eq!(
            next(&mut for_new),
            stanzas::present(ROOM, &bob.member, &Standing::Speaker)
        );

        rooms.speak(ROOM, &new, "id2", "still here");
        assert_eq!(
            next(&mut for_bob),
            stanzas::line(ROOM, 2, "id2", "still here")
        );
    }

    #[test]
    fn a_listener_can_speak_after_a_change() {
        let rooms = Rooms::default();
        let (bob, mut for_bob) = speaker(1, 10);
        let muted = Standing::Listener("loud".to_string());

        rooms.join_as(muted, ROOM, &bob, "id1");
        next(&mut for_bob);

        rooms.speak(ROOM, &bob, "id2", "hello");
        assert_eq!(next(&mut for_bob), stanzas::can_not_speak(ROOM, 1, "id2"));

        rooms.set_standing(ROOM, 1, Standing::Speaker);
        let changed = stanzas::present(ROOM, &bob.member, &Standing::Speaker);
        assert_eq!(next(&mut for_bob), changed);

        // Nothing is sent if nothing changes
        rooms.set_standing(ROOM, 1, Standing::Speaker);
        rooms.speak(ROOM, &bob, "id3", "hello");
        let line = stanzas::line(ROOM, 1, "id3", "hello");
        assert_eq!(next(&mut for_bob), line);

        rooms.remove_player(ROOM, 1);
        assert_eq!(next(&mut for_bob), stanzas::left(ROOM, 1));
        assert!(rooms.lock().rooms.is_empty());
    }

    #[test]
    fn only_members_can_speak() {
        let rooms = Rooms::default();
        let (bob, mut for_bob) = speaker(1, 10);
        let (ann, mut for_ann) = speaker(2, 11);

        rooms.join(ROOM, &bob, "id1");
        next(&mut for_bob);

        rooms.speak(ROOM, &ann, "id2", "hello");
        assert_eq!(next(&mut for_ann), stanzas::can_not_speak(ROOM, 2, "id2"));
        assert!(for_bob.try_recv().is_err());
    }
}
