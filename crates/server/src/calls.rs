//! Answering what a logged-in client sends.

use tokio::sync::mpsc::UnboundedReceiver;
use wire::PyValue;

use crate::bound::BoundObjects;
use crate::characters::training::{self, Training, history};
use crate::characters::wallet::to_isk;
use crate::characters::{saved, skills};
use crate::client::{Server, shown};
use crate::clock;
use crate::guests::{self, Guest};
use crate::handshake::{NODE_ID, Session};
use crate::items::Change;
use crate::packet::{self, Call, Packet};
use crate::presence;
use crate::services::blueprint_manager;
use crate::services::character::contacts::tell_watchers;
use crate::services::character::skill_history::trained_while_away;
use crate::services::character::skill_queue::notices;
use crate::services::fitting::ammo_info;
use crate::services::fitting::stat_changes::{self, KnownStats};
use crate::services::inventory::naming::name_notice;
use crate::services::inventory::rows::change_notices;
use crate::services::station::guest_notice;
use crate::services::values::text;
use crate::services::wallet::balance_notice;
use crate::services::{self, Answer, Caller, notifications};
use crate::session;

/// A logged-in client.
pub struct Client {
    /// The number of its connection, for the log.
    number: usize,
    session: Session,
    caller: Caller,
    objects: BoundObjects,
    ship_stats: KnownStats,
    /// What the client has to know before it gets the next reply.
    notifications: Vec<PyValue>,
    /// How many notifications about events it's had. A session change isn't one of them.
    events_sent: i64,
    /// When the skill that's training is done, in seconds since 1970.
    training_ends: Option<i64>,
    /// Whether the client still has to hear which skills finished while the character was away.
    trained_notice_due: bool,
    /// Who arrives in the character's station and who leaves it. None while no character is
    /// selected.
    station_events: Option<UnboundedReceiver<guests::Event>>,
    /// Which contacts enter and leave the game, and new notifications. None while no character is
    /// selected.
    character_events: Option<UnboundedReceiver<presence::Event>>,
}

/// Something that happened outside of the client's own calls.
pub enum Event {
    Station(guests::Event),
    Character(presence::Event),
}

/// Shows a text in the middle of the client's screen for a moment.
fn screen_message(message: &str) -> (&'static str, PyValue) {
    let parts = PyValue::PyDict(vec![(text("notify"), text(message))]);
    let args = PyValue::PyTuple(vec![text("CustomNotify"), parts]);

    ("OnRemoteMessage", args)
}

/// Waits for the next event, or forever if there won't be one.
async fn next<T>(events: &mut Option<UnboundedReceiver<T>>) -> T {
    if let Some(events) = events
        && let Some(event) = events.recv().await
    {
        return event;
    }

    // Either no character is selected, or a newer connection is playing it
    std::future::pending().await
}

impl Client {
    pub fn new(number: usize, session: Session, caller: Caller) -> Self {
        Client {
            number,
            session,
            caller,
            objects: BoundObjects::new(),
            ship_stats: KnownStats::default(),
            notifications: Vec::new(),
            events_sent: 0,
            training_ends: None,
            trained_notice_due: false,
            station_events: None,
            character_events: None,
        }
    }

    /// None while no character is selected.
    pub fn character_id(&self) -> Option<i64> {
        let character = self.caller.character.as_ref()?;
        Some(character.id)
    }

    /// What to send back for a message, in order: any notifications, then the reply. Some
    /// messages don't get a reply.
    pub fn answer(&mut self, message: &PyValue, server: &Server) -> Vec<PyValue> {
        let number = self.number;

        let packet = match packet::read(message) {
            Ok(packet) => packet,
            Err(reason) => {
                println!("Connection {number} UNHANDLED message: {reason}");
                return Vec::new();
            }
        };

        let released = packet::released_objects(&packet);

        if packet.kind == packet::NOTIFICATION && !released.is_empty() {
            for id in &released {
                self.objects.remove(id);
            }

            println!("Connection {number} released {} objects", released.len());
            return Vec::new();
        }

        match packet.kind {
            packet::CALL_REQUEST => {
                let reply = self.answer_call(&packet, server);

                // The client lists a guest twice if it's told about them after a reply that
                // already has them
                self.notify_station_events();

                let mut messages = std::mem::take(&mut self.notifications);

                messages.push(reply);
                messages
            }
            packet::PING_REQUEST => vec![packet::ping_response(&packet)],
            _ => {
                println!(
                    "Connection {number} UNHANDLED {} packet: {}",
                    packet.short_name(),
                    shown(message)
                );

                Vec::new()
            }
        }
    }

    /// Every call gets a response.
    fn answer_call(&mut self, packet: &Packet, server: &Server) -> PyValue {
        let call = match packet::read_call(packet, &self.objects) {
            Ok(call) => call,
            Err(reason) => {
                println!(
                    "Connection {} UNHANDLED call, answered None: {reason}",
                    self.number
                );

                return packet::call_response(packet, PyValue::PyNone, &[]);
            }
        };

        let result = match call.method.as_str() {
            // The client asks which node a part of a service is on, then binds it there. This
            // server is the only node
            "MachoResolveObject" => Ok(PyValue::PyInteger(NODE_ID)),
            "MachoBindObject" => self.bind(&call, server),
            _ => self.run_call(&call, server),
        };

        let new_objects = self.objects.take_new();

        match result {
            Ok(result) => packet::call_response(packet, result, &new_objects),
            Err(error) => packet::error_response(packet, error),
        }
    }

    /// Makes an object on the service. The client can send the first call to it along with this,
    /// and then the answer has both.
    fn bind(&mut self, call: &Call, server: &Server) -> Result<PyValue, PyValue> {
        println!("Connection {} bound {}", self.number, call.service);

        let object = self.objects.add(&call.service, None);

        let first_result = match packet::first_call(call) {
            Some(first_call) => self.run_call(&first_call, server)?,
            None => PyValue::PyNone,
        };

        Ok(PyValue::PyTuple(vec![object, first_result]))
    }

    /// Sent before the next reply.
    fn notify(&mut self, name: &str, args: PyValue) {
        let user_id = self.session.user_id;
        let notification = packet::notification(name, args, user_id, self.events_sent);

        self.notifications.push(notification);
        self.events_sent += 1;
    }

    /// Tells the client what changed about items. Ammo leaves its slot before the module does, and
    /// comes after the module it's in.
    fn notify_changes(&mut self, changes: &[Change], server: &Server) {
        let ship_id = match &self.caller.character {
            Some(character) => character.ship_id,
            None => None,
        };

        for (name, args) in ammo_info::unloaded_notices(changes, ship_id) {
            self.notify(name, args);
        }

        let item_changes = ammo_info::item_changes(changes);

        for notice in change_notices(&item_changes, &server.game_data) {
            self.notify("OnItemsChanged", notice);
        }

        if let Some(notice) = blueprint_manager::update_notice(changes, &server.game_data) {
            self.notify("OnBlueprintsUpdated", notice);
        }

        for (name, args) in ammo_info::loaded_notices(changes, ship_id, &server.game_data) {
            self.notify(name, args);
        }

        if stat_changes::is_refit(changes, ship_id) {
            self.update_ship_stats(server);
        }
    }

    /// Tells the client which stats of its ship are different now. After a change of ships there's
    /// nothing to tell, since the client asks for all of them.
    fn update_ship_stats(&mut self, server: &Server) {
        let character = match &self.caller.character {
            Some(character) => character,
            None => return,
        };

        let stats = match stat_changes::current(character, server) {
            Ok(stats) => stats,
            Err(error) => {
                println!("Couldn't load the ship of {}: {error}", character.id);
                return;
            }
        };

        let notice =
            stat_changes::notice(&self.ship_stats, &stats, character.id, &server.game_data);

        if let Some((name, args)) = notice {
            self.notify(name, args);
        }

        self.ship_stats = stats;
    }

    /// Adds the character to the guests of its station.
    fn enter_station(&mut self, server: &Server) {
        let character = match &self.caller.character {
            Some(character) => character,
            None => return,
        };

        let guest = Guest {
            character_id: character.id,
            corporation_id: character.corporation_id,
        };

        let station_id = character.station_id;
        let events = server.guests.enter(station_id, guest, self.number);

        self.station_events = Some(events);
    }

    /// Adds the character to everyone who's in the game, and tells its contacts.
    fn enter_presence(&mut self, server: &Server) {
        let Some(character_id) = self.character_id() else {
            return;
        };

        let entered = server.presence.enter(character_id, self.number);
        self.character_events = Some(entered.events);

        if entered.is_new {
            tell_watchers(
                character_id,
                presence::Event::LoggedOn(character_id),
                server,
            );
        }
    }

    /// Waits until there's something to tell the client, or forever without a character.
    pub async fn next_event(&mut self) -> Event {
        tokio::select! {
            event = next(&mut self.station_events) => Event::Station(event),
            event = next(&mut self.character_events) => Event::Character(event),
        }
    }

    /// What to tell the client about it.
    pub fn tell_event(&mut self, event: &Event) -> Vec<PyValue> {
        match event {
            Event::Station(event) => self.notify_station_event(event),
            Event::Character(event) => {
                let contact = |id| PyValue::PyTuple(vec![PyValue::PyInteger(id)]);

                let (name, args) = match event {
                    presence::Event::LoggedOn(id) => ("OnContactLoggedOn", contact(*id)),
                    presence::Event::LoggedOff(id) => ("OnContactLoggedOff", contact(*id)),
                    presence::Event::Notified(notification) => notifications::notice(notification),
                    presence::Event::Message(message) => screen_message(message),
                    // The window with the channels loads its list again
                    presence::Event::ChannelRenamed => {
                        ("OnRefreshChannels", PyValue::PyTuple(vec![]))
                    }
                };

                self.notify(name, args);
            }
        }

        std::mem::take(&mut self.notifications)
    }

    fn notify_station_event(&mut self, event: &guests::Event) {
        let (name, args) = guest_notice(event);
        self.notify(name, args);
    }

    /// Tells the client everything that's happened in its station so far.
    fn notify_station_events(&mut self) {
        let mut waiting = Vec::new();

        if let Some(events) = &mut self.station_events {
            while let Ok(event) = events.try_recv() {
                waiting.push(event);
            }
        }

        for event in &waiting {
            self.notify_station_event(event);
        }
    }

    /// None while nothing is training.
    pub fn training_ends(&self) -> Option<i64> {
        self.training_ends
    }

    /// Finishes the skill whose time has come, and gives what to tell the client.
    pub fn finish_training(&mut self, server: &Server) -> Vec<PyValue> {
        self.training_ends = None;

        let id = match self.character_id() {
            Some(id) => id,
            None => return Vec::new(),
        };

        let finished = training::finish(&server.lock_database(), id, clock::unix_seconds());

        match finished {
            Ok(training) => {
                for skill in &training.finished {
                    println!(
                        "Connection {} trained skill {} to level {}",
                        self.number, skill.type_id, skill.level
                    );
                }

                self.notify_training(&training, server);
            }
            Err(error) => println!("Couldn't finish the training of {id}: {error}"),
        }

        std::mem::take(&mut self.notifications)
    }

    /// Tells the client about its skills and queue, and what new levels change about its ship.
    fn notify_training(&mut self, training: &Training, server: &Server) {
        let character = match &self.caller.character {
            Some(character) => character,
            None => return,
        };

        let levels = match skills::levels(&server.lock_database(), character.id) {
            Ok(levels) => levels,
            Err(error) => {
                println!("Couldn't load the skills of {}: {error}", character.id);
                return;
            }
        };

        for (name, args) in notices(training, character, &levels, &server.game_data) {
            self.notify(name, args);
        }

        if !training.finished.is_empty() {
            self.update_ship_stats(server);
        }

        self.training_ends = match training.queue.first() {
            Some(first) => first.times.map(|times| times.end),
            None => None,
        };
    }

    /// Tells the client which skills finished since the character was last played, once each time
    /// the character enters the game.
    fn notify_trained_while_away(&mut self, server: &Server) {
        if !self.trained_notice_due {
            return;
        }

        self.trained_notice_due = false;

        let character = match &self.caller.character {
            Some(character) => character,
            None => return,
        };

        let trained =
            history::trained_since(&server.lock_database(), character.id, character.left_at);

        let events = match trained {
            Ok(events) => events,
            Err(error) => {
                println!(
                    "Couldn't load the skill history of {}: {error}",
                    character.id
                );

                return;
            }
        };

        if let Some((name, args)) = trained_while_away(&events, &server.game_data) {
            println!(
                "Connection {} is told about {} skill levels trained while away",
                self.number,
                events.len()
            );

            self.notify(name, args);
        }
    }

    /// Takes the character out of the game, if there is one. Also for a client that disconnected.
    pub fn leave_game(&mut self, server: &Server) {
        self.training_ends = None;
        self.station_events = None;
        self.character_events = None;

        let character = match self.caller.character.take() {
            Some(character) => character,
            None => return,
        };

        let station_id = character.station_id;
        server.guests.leave(station_id, character.id, self.number);
        server.chat.disconnect(character.id);

        if server.presence.leave(character.id, self.number) {
            tell_watchers(
                character.id,
                presence::Event::LoggedOff(character.id),
                server,
            );
        }

        let now = clock::unix_seconds();
        let saved = saved::set_left(&server.lock_database(), character.id, now);

        if let Err(error) = saved {
            println!("Couldn't save when {} left: {error}", character.id);
        }

        println!(
            "Connection {} left the game as {} ({})",
            self.number, character.name, character.id
        );
    }

    /// The result, or the error to show the player when they can't do this. Answering None to the
    /// calls the server can't do yet keeps the client going: an error would stop whatever it was
    /// loading.
    #[expect(clippy::too_many_lines, reason = "to be split in step 2.11")]
    fn run_call(&mut self, call: &Call, server: &Server) -> Result<PyValue, PyValue> {
        let number = self.number;

        match services::call(call, &self.caller, server) {
            Answer::Result(result) => {
                println!(
                    "Connection {number} called {}.{}",
                    call.service, call.method
                );

                Ok(result)
            }
            Answer::Inventory(place_id) => {
                println!("Connection {number} opened the inventory of {place_id}");
                Ok(self.objects.add(&call.service, Some(place_id)))
            }
            Answer::Object => {
                println!("Connection {number} bound {}", call.service);
                Ok(self.objects.add(&call.service, None))
            }
            Answer::Entered(character) => {
                println!(
                    "Connection {number} entered the game as {} ({})",
                    character.name, character.id
                );

                let change = session::enter_game(&self.session, &character, &server.game_data);

                match training::next_end(&server.lock_database(), character.id) {
                    Ok(end) => self.training_ends = end,
                    Err(error) => {
                        println!("Couldn't load the skill queue of {}: {error}", character.id);
                    }
                }

                self.notifications.push(change);
                self.caller.character = Some(character);
                self.ship_stats = KnownStats::default();
                self.update_ship_stats(server);
                self.trained_notice_due = true;
                self.enter_station(server);
                self.enter_presence(server);

                Ok(PyValue::PyNone)
            }
            Answer::NotificationsReady => {
                println!(
                    "Connection {number} called {}.{}",
                    call.service, call.method
                );

                self.notify_trained_while_away(server);
                Ok(PyValue::PyNone)
            }
            Answer::Left => {
                self.leave_game(server);

                // The client stays in the game without a yes. It clears its session by itself
                Ok(PyValue::PyBool(true))
            }
            Answer::Changed { result, changes } => {
                println!(
                    "Connection {number} called {}.{}, {} item changes",
                    call.service,
                    call.method,
                    changes.len()
                );

                self.notify_changes(&changes, server);
                Ok(result)
            }
            Answer::Paid {
                result,
                changes,
                balance,
            } => {
                println!(
                    "Connection {number} called {}.{}, {} item changes, {:.2} ISK left",
                    call.service,
                    call.method,
                    changes.len(),
                    to_isk(balance)
                );

                if let Some(character_id) = self.character_id() {
                    let (name, args) = balance_notice(character_id, balance);
                    self.notify(name, args);
                }

                self.notify_changes(&changes, server);
                Ok(result)
            }
            Answer::Renamed {
                result,
                names,
                changes,
            } => {
                println!(
                    "Connection {number} called {}.{}, {} new names, {} item changes",
                    call.service,
                    call.method,
                    names.len(),
                    changes.len()
                );

                for (id, name) in &names {
                    self.notify("OnCfgDataChanged", name_notice(*id, name));
                }

                self.notify_changes(&changes, server);
                Ok(result)
            }
            Answer::Boarded {
                character,
                created,
                removed,
                result,
            } => {
                let old_ship_id = match &self.caller.character {
                    Some(before) => before.ship_id,
                    None => None,
                };

                println!(
                    "Connection {number} called {}.{}, {} changed ships",
                    call.service, call.method, character.name
                );

                self.notify_changes(&created, server);

                let change = session::change_ship(&self.session, old_ship_id, character.ship_id);

                self.notifications.push(change);
                self.caller.character = Some(character);

                self.notify_changes(&removed, server);
                self.update_ship_stats(server);
                Ok(result)
            }
            Answer::StatsChanged(result) => {
                println!(
                    "Connection {number} called {}.{}",
                    call.service, call.method
                );

                self.update_ship_stats(server);
                Ok(result)
            }
            Answer::Trained { result, training } => {
                println!(
                    "Connection {number} called {}.{}, {} skills in the queue",
                    call.service,
                    call.method,
                    training.queue.len()
                );

                self.notify_training(&training, server);
                Ok(result)
            }
            Answer::Notified { result, name, args } => {
                println!(
                    "Connection {number} called {}.{}",
                    call.service, call.method
                );

                self.notify(name, args);
                Ok(result)
            }
            Answer::Refused(reason) => {
                println!(
                    "Connection {number} called {}.{}, refused: {reason}",
                    call.service, call.method
                );

                Err(services::user_error(&reason))
            }
            Answer::CommandFailed(reason) => {
                println!(
                    "Connection {number} called {}.{}, failed: {reason}",
                    call.service, call.method
                );

                Err(services::command_error(&reason))
            }
            Answer::Question(name) => {
                println!(
                    "Connection {number} called {}.{}, asked the player: {name}",
                    call.service, call.method
                );

                Err(services::question(name))
            }
            Answer::NoSpace { available, volume } => {
                println!(
                    "Connection {number} called {}.{}, refused: {volume} m³ doesn't fit in {available} m³",
                    call.service, call.method
                );

                Err(services::no_space_error(available, volume))
            }
            Answer::ClientError(report) => {
                println!("Connection {number} reported a client error:{report}");
                Ok(PyValue::PyNone)
            }
            Answer::Unhandled => {
                println!(
                    "Connection {number} UNHANDLED {}.{}{}, answered None",
                    call.service,
                    call.method,
                    shown(&call.args)
                );

                Ok(PyValue::PyNone)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::contacts;
    use crate::items;
    use crate::packet::tests::{call_to_object, call_to_service, fields, packet};
    use crate::services::fitting::tests::bob_with_a_strong_cannon;
    use crate::services::tests::{ACCOUNT_ID, caller, create_character, server};
    use crate::services::values::text;
    use crate::session::tests::session;

    fn number(number: i64) -> PyValue {
        PyValue::PyInteger(number)
    }

    /// What's bound and which part of it, the way the recording has it.
    fn part() -> PyValue {
        PyValue::PyTuple(vec![number(90_000_001), number(1)])
    }

    /// The payload and the named values of the reply.
    fn answer(client: &mut Client, message: &PyValue, server: &Server) -> (PyValue, PyValue) {
        let messages = client.answer(message, server);
        let fields = fields(&messages[0]);

        assert_eq!(messages.len(), 1);
        (fields[4].clone(), fields[5].clone())
    }

    #[test]
    fn picking_a_character_changes_the_session_before_the_reply() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let args = vec![number(id), PyValue::PyNone, PyValue::PyBool(false)];
        let select = call_to_service("charUnboundMgr", "SelectCharacterID", args);

        let first = client.answer(&select, &server);
        let second = client.answer(&select, &server);

        // A session change, then the response
        assert_eq!(first.len(), 2);
        assert_eq!(fields(&first[0])[0], number(16));
        assert_eq!(fields(&first[1])[0], number(7));
        assert_eq!(fields(&first[1])[4].to_string(), "(SubStream(None),)");

        // Picking again is an error, and nothing changes
        assert_eq!(second.len(), 1);
        assert_eq!(fields(&second[0])[0], number(15));
    }

    #[test]
    fn another_character_can_be_picked_after_logging_off() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");
        let mut client = Client::new(1, session(), caller());

        let pick_bob = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(bob)]);
        let pick_ann = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(ann)]);
        let log_off = call_to_service("userSvc", "UserLogOffCharacter", vec![]);

        client.answer(&pick_bob, &server);
        assert_eq!(client.character_id(), Some(bob));

        let (payload, _) = answer(&mut client, &log_off, &server);
        assert_eq!(payload.to_string(), "(SubStream(True),)");
        assert_eq!(client.character_id(), None);

        assert_eq!(client.answer(&pick_ann, &server).len(), 2);
        assert_eq!(client.character_id(), Some(ann));
    }

    #[test]
    fn skills_that_finished_while_away_are_announced_once() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");

        {
            let database = server.lock_database();
            let game_data = &server.game_data;

            saved::set_left(&database, id, 1000).unwrap();
            training::save(&database, id, &[(103, 1)], true, 1.0, 1000, game_data).unwrap();
        }

        let mut client = Client::new(1, session(), caller());
        let pick = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);

        let ready = call_to_service("skillMgr2", "CheckAndSendNotifications", vec![]);

        // Entering is too early: only the session change and the response
        assert_eq!(client.answer(&pick, &server).len(), 2);

        let messages = client.answer(&ready, &server);

        assert_eq!(messages.len(), 2);
        assert!(messages[0].to_string().contains("OnLogonSkillsTrained"));

        // The client can ask again
        assert_eq!(client.answer(&ready, &server).len(), 1);

        client.leave_game(&server);
        assert_eq!(client.character_id(), None);

        // Nothing finished since then
        client.answer(&pick, &server);
        assert_eq!(client.answer(&ready, &server).len(), 1);
    }

    #[test]
    fn every_object_is_on_this_node() {
        let mut client = Client::new(1, session(), caller());
        let message = call_to_service("populationCap", "MachoResolveObject", vec![part()]);

        let (payload, _) = answer(&mut client, &message, &server());

        assert_eq!(payload.to_string(), "(SubStream(65450),)");
    }

    #[test]
    fn binding_answers_the_first_call_too() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let first_call = PyValue::PyTuple(vec![
            text("GetCharacterLoadSlot"),
            PyValue::PyTuple(vec![number(id)]),
            PyValue::PyDict(vec![]),
        ]);

        let args = vec![part(), first_call];
        let message = call_to_service("populationCap", "MachoBindObject", args);

        let (payload, named) = answer(&mut client, &message, &server);
        let payload = payload.to_string();
        let named = named.to_string();

        // Shaped like the recording's #74
        assert!(
            payload.starts_with("(SubStream((SubStruct(SubStream((b\"N=65450:1\", "),
            "{payload}"
        );

        assert!(payload.contains("{200: "), "{payload}");

        assert!(
            named.starts_with("{b\"OID+\": {b\"N=65450:1\": "),
            "{named}"
        );
    }

    #[test]
    fn a_call_to_an_object_goes_to_its_service() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let args = vec![part(), PyValue::PyNone];
        let bind = call_to_service("populationCap", "MachoBindObject", args);
        answer(&mut client, &bind, &server);

        let call = call_to_object("N=65450:1", "GetCharacterLoadSlot", vec![number(id)]);
        let (payload, named) = answer(&mut client, &call, &server);

        assert!(payload.to_string().contains("{200: "), "{payload}");
        assert_eq!(named, PyValue::PyDict(vec![]));
    }

    #[test]
    fn opening_the_hangar_binds_a_second_object() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        client.answer(&select, &server);

        let first_call = PyValue::PyTuple(vec![
            text("GetInventory"),
            PyValue::PyTuple(vec![number(10004), PyValue::PyNone]),
            PyValue::PyDict(vec![]),
        ]);

        let bind = call_to_service("invbroker", "MachoBindObject", vec![part(), first_call]);
        let (payload, named) = answer(&mut client, &bind, &server);

        // Shaped like the recording's #219
        assert!(payload.to_string().contains("N=65450:2"), "{payload}");
        assert!(named.to_string().contains("N=65450:2"), "{named}");

        let list = call_to_object("N=65450:2", "List", vec![]);
        let (payload, _) = answer(&mut client, &list, &server);

        assert!(
            payload.to_string().contains("itemID=1000000000001"),
            "{payload}"
        );
    }

    #[test]
    fn moving_items_tells_the_client_before_the_reply() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let rope = items::create_stack(&server.lock_database(), 101, id, 2000, 4, 9).unwrap();
        let ship = 1_000_000_000_001;
        let mut client = Client::new(1, session(), caller());

        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        client.answer(&select, &server);

        let first_call = PyValue::PyTuple(vec![
            text("GetInventoryFromId"),
            PyValue::PyTuple(vec![number(ship), PyValue::PyNone]),
            PyValue::PyDict(vec![]),
        ]);

        let bind = call_to_service("invbroker", "MachoBindObject", vec![part(), first_call]);
        answer(&mut client, &bind, &server);

        // All nine don't fit
        let items = PyValue::PyList(vec![number(rope.id)]);
        let add = call_to_object("N=65450:2", "MultiAdd", vec![items, number(2000)]);
        let refused = client.answer(&add, &server);

        assert_eq!(refused.len(), 1);
        assert_eq!(fields(&refused[0])[0], number(15));

        let refusal = fields(&refused[0])[4].to_string();
        assert!(refusal.contains("NotEnoughSpecialBaySpace"), "{refusal}");

        items::change_quantity(&server.lock_database(), &rope, 3).unwrap();
        let moved = client.answer(&add, &server);

        assert_eq!(moved.len(), 2);
        assert_eq!(fields(&moved[0])[0], number(12));
        assert_eq!(fields(&moved[0])[5].to_string(), "{b\"sn\": 0}");
        assert_eq!(fields(&moved[1])[0], number(7));
    }

    /// What a notification says, which is encoded inside its payload.
    fn notified(message: &PyValue) -> String {
        let payload = match &fields(message)[4] {
            PyValue::PyTuple(payload) => payload[0].clone(),
            other => panic!("expected a payload, got {other}"),
        };

        match &payload {
            PyValue::PyTuple(parts) => match &parts[1] {
                PyValue::PyBuffer(body) => wire::decode(body).unwrap().to_string(),
                other => panic!("expected a buffer, got {other}"),
            },
            other => panic!("expected a tuple, got {other}"),
        }
    }

    #[test]
    fn the_client_is_told_when_a_module_changes_the_ship() {
        let (server, bob, cannon) = bob_with_a_strong_cannon();
        let id = cannon.owner_id;
        let ship = 1_000_000_000_001;

        let nobody = Caller {
            character: None,
            ..bob
        };

        let mut client = Client::new(1, session(), nobody);
        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        client.answer(&select, &server);

        let first_call = PyValue::PyTuple(vec![
            text("GetInventoryFromId"),
            PyValue::PyTuple(vec![number(ship), PyValue::PyNone]),
            PyValue::PyDict(vec![]),
        ]);

        let bind = call_to_service("invbroker", "MachoBindObject", vec![part(), first_call]);
        answer(&mut client, &bind, &server);

        let module = vec![number(ship), number(cannon.id)];
        let online = call_to_service("dogmaIM", "SetModuleOnline", module.clone());
        let offline = call_to_service("dogmaIM", "TakeModuleOffline", module);
        let strip = call_to_object("N=65450:2", "StripFitting", vec![]);

        // Each call with how many messages there are, and the new and old size of the cargo hold.
        // Stripping also has an item change, which comes first
        let cases = [
            (&online, 2, "2.5", "1.5"),
            (&offline, 2, "1.5", "2.5"),
            (&online, 2, "2.5", "1.5"),
            (&strip, 3, "1.5", "2.5"),
        ];

        for (call, count, new, old) in cases {
            let messages = client.answer(call, &server);
            assert_eq!(messages.len(), count);

            let notice = notified(&messages[count - 2]);
            let change = format!("b\"OnModuleAttributeChange\", {id}, {ship}, 38, ");

            assert!(notice.contains(&change), "{notice}");
            assert!(notice.contains(&format!("{new}, {old}, None)")), "{notice}");
        }
    }

    #[test]
    fn players_in_the_same_station_see_each_other() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");
        let mut bobs_client = Client::new(1, session(), caller());
        let mut anns_client = Client::new(2, session(), caller());

        let pick_bob = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(bob)]);
        let pick_ann = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(ann)]);
        let guests = call_to_service("station", "GetGuests", vec![]);

        bobs_client.answer(&pick_bob, &server);
        anns_client.answer(&pick_ann, &server);

        // Bob hears about Ann before getting the list with both of them
        let messages = bobs_client.answer(&guests, &server);
        assert_eq!(messages.len(), 2);

        let arrived = notified(&messages[0]);
        assert!(
            arrived.contains(&format!("([{ann}, 5, None, None],)")),
            "{arrived}"
        );

        let list = fields(&messages[1])[4].to_string();
        let both = format!("[[{bob}, 5, None, None], [{ann}, 5, None, None]]");
        assert!(list.contains(&both), "{list}");

        anns_client.leave_game(&server);

        let messages = bobs_client.answer(&guests, &server);
        assert_eq!(messages.len(), 2);
        assert!(messages[0].to_string().contains("OnCharNoLongerInStation"));

        let list = fields(&messages[1])[4].to_string();
        assert!(!list.contains(&ann.to_string()), "{list}");
    }

    #[tokio::test]
    async fn players_who_watch_each_other_are_told_who_is_in_the_game() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        for (one, other) in [(bob, ann), (ann, bob)] {
            contacts::save(&server.lock_database(), one, other, 5, true).unwrap();
        }

        let mut bobs_client = Client::new(1, session(), caller());
        let mut anns_client = Client::new(2, session(), caller());

        let pick_bob = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(bob)]);
        let pick_ann = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(ann)]);

        bobs_client.answer(&pick_bob, &server);
        bobs_client.station_events = None;

        anns_client.answer(&pick_ann, &server);
        anns_client.leave_game(&server);

        for name in ["OnContactLoggedOn", "OnContactLoggedOff"] {
            let event = bobs_client.next_event().await;
            let messages = bobs_client.tell_event(&event);

            assert_eq!(messages.len(), 1);
            assert!(messages[0].to_string().contains(name), "{}", messages[0]);

            let arguments = notified(&messages[0]);
            assert!(arguments.contains(&format!("({ann},)")), "{arguments}");
        }
    }

    #[test]
    fn the_client_is_told_when_a_skill_is_trained() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        let log_off = call_to_service("userSvc", "UserLogOffCharacter", vec![]);

        client.answer(&select, &server);
        assert_eq!(client.training_ends(), None);

        let sailing = PyValue::PyTuple(vec![number(103), number(1)]);
        let queue = PyValue::PyDict(vec![(number(0), sailing)]);
        let save = call_to_service("skillMgr2", "SaveNewQueue", vec![queue]);

        // The new queue, then the reply
        assert_eq!(client.answer(&save, &server).len(), 2);
        assert!(client.training_ends().unwrap() > clock::unix_seconds());

        // It goes on after logging off, but nobody has to be told then
        client.answer(&log_off, &server);
        assert_eq!(client.training_ends(), None);

        client.answer(&select, &server);
        assert!(client.training_ends().is_some());

        let query = "UPDATE skill_queue SET starts_at = 0, ends_at = 1";
        server.lock_database().execute(query, []).unwrap();

        // The skill, what it changes, and the queue
        let messages = client.finish_training(&server);
        assert_eq!(messages.len(), 3);
        assert!(notified(&messages[0]).contains("(103, 1, 250, 1, None)"));
        assert_eq!(notified(&messages[2]), "(0, (1, ([],)))");
        assert_eq!(client.training_ends(), None);
    }

    #[test]
    fn boarding_a_ship_changes_the_session_before_the_reply() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let old = 1_000_000_000_001;
        let new = items::create_assembled(&server.lock_database(), 100, id, 2000, 4).unwrap();
        let mut client = Client::new(1, session(), caller());

        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        client.answer(&select, &server);

        let board = call_to_service("ship", "Board", vec![number(new), number(old)]);
        let messages = client.answer(&board, &server);

        assert_eq!(messages.len(), 2);
        assert_eq!(fields(&messages[0])[0], number(16));

        let change = fields(&messages[0])[4].to_string();
        let expected = format!("{{b\"shipid\": ({old}, {new})}}");

        assert!(change.contains(&expected), "{change}");
        assert_eq!(fields(&messages[1])[0], number(7));

        // The next call comes from someone in the new ship
        assert_eq!(client.caller.character.unwrap().ship_id, Some(new));
    }

    #[test]
    fn a_capsule_appears_before_it_is_boarded_and_goes_after_it_is_left() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let ship = 1_000_000_000_001;
        let capsule = ship + 1;
        let mut client = Client::new(1, session(), caller());

        let select = call_to_service("charUnboundMgr", "SelectCharacterID", vec![number(id)]);
        client.answer(&select, &server);

        let leave = call_to_service("ship", "LeaveShip", vec![number(ship)]);
        let board = call_to_service("ship", "Board", vec![number(ship), number(capsule)]);

        // An item change is 12, a session change is 16 and the reply is 7
        let cases = [
            (leave, [12, 16, 7], format!("({ship}, {capsule})")),
            (board, [16, 12, 7], format!("({capsule}, {ship})")),
        ];

        for (call, order, ships) in cases {
            let messages = client.answer(&call, &server);
            assert_eq!(messages.len(), 3);

            for (message, kind) in messages.iter().zip(order) {
                let fields = fields(message);
                assert_eq!(fields[0], number(kind));

                if kind == 16 {
                    let change = fields[4].to_string();
                    assert!(change.contains(&ships), "{change}");
                }
            }
        }
    }

    #[test]
    fn a_released_object_cannot_be_called() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let mut client = Client::new(1, session(), caller());

        let args = vec![part(), PyValue::PyNone];
        let bind = call_to_service("populationCap", "MachoBindObject", args);
        answer(&mut client, &bind, &server);

        let released = PyValue::PyDict(vec![(text("N=65450:1"), number(5))]);
        let named = PyValue::PyDict(vec![(text("OID-"), released)]);
        let nobody = PyValue::PyNone;
        let release = packet("Notification", 12, nobody.clone(), nobody, named);

        assert_eq!(client.answer(&release, &server), vec![]);

        let call = call_to_object("N=65450:1", "GetCharacterLoadSlot", vec![number(id)]);
        let (payload, _) = answer(&mut client, &call, &server);

        assert_eq!(payload.to_string(), "(SubStream(None),)");
    }
}
