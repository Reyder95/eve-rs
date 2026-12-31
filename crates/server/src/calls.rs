//! Answering what a logged-in client sends.

use wire::PyValue;

use crate::bound::BoundObjects;
use crate::client::{Server, shown};
use crate::handshake::{NODE_ID, Session};
use crate::packet::{self, Call, Packet};
use crate::services::{self, Answer, Caller};
use crate::session;

/// A logged-in client.
pub struct Client {
    /// The number of its connection, for the log.
    number: usize,
    session: Session,
    caller: Caller,
    objects: BoundObjects,
    /// What the client has to know before it gets the next reply.
    notifications: Vec<PyValue>,
}

impl Client {
    pub fn new(number: usize, session: Session, caller: Caller) -> Self {
        Client {
            number,
            session,
            caller,
            objects: BoundObjects::new(),
            notifications: Vec::new(),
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
            Err(refusal) => packet::error_response(packet, services::user_error(&refusal)),
        }
    }

    /// Makes an object on the service. The client can send the first call to it along with this,
    /// and then the answer has both.
    fn bind(&mut self, call: &Call, server: &Server) -> Result<PyValue, String> {
        println!("Connection {} bound {}", self.number, call.service);

        let object = self.objects.add(&call.service, None);

        let first_result = match packet::first_call(call) {
            Some(first_call) => self.run_call(&first_call, server)?,
            None => PyValue::PyNone,
        };

        Ok(PyValue::PyTuple(vec![object, first_result]))
    }

    /// The result, or why the player can't do this. Answering None to the calls the server can't
    /// do yet keeps the client going: an error would stop whatever it was loading.
    fn run_call(&mut self, call: &Call, server: &Server) -> Result<PyValue, String> {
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
            Answer::Entered(character) => {
                println!(
                    "Connection {number} entered the game as {} ({})",
                    character.name, character.id
                );

                let change = session::enter_game(&self.session, &character, &server.game_data);

                self.notifications.push(change);
                self.caller.character = Some(character);

                Ok(PyValue::PyNone)
            }
            Answer::Refused(reason) => {
                println!(
                    "Connection {number} called {}.{}, refused: {reason}",
                    call.service, call.method
                );

                Err(reason)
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
    use crate::packet::tests::{call_to_object, call_to_service, fields, packet};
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
