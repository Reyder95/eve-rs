//! The first messages on every connection, before the client has logged in.
//!
//! The server speaks first, with its version. The client answers with its own version, then a
//! command. "QC" only asks how busy the server is, which the login screen does, and the server
//! answers and starts over. "VK" starts a real login: the client asks for "placebo" crypto,
//! meaning none, and the server says "OK CC". The login itself comes after that.

use wire::PyValue;

use crate::text;

/// The client build this server talks to, and the values that go with it.
pub const BIRTHDAY: i64 = 170472;
pub const MACHO_VERSION: i64 = 496;
pub const VERSION: f64 = 24.02;
pub const BUILD: i64 = 3724492;
pub const PROJECT: &[u8] = b"V24.02@ccp";

/// How much of an unexpected message goes into a reject reason.
const SHOWN_CHARACTERS: usize = 200;

/// The message the handshake is waiting for next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expecting {
    Version,
    Command,
    Crypto,
    Login,
}

/// What the connection should do after a message.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Send these, in order, and carry on.
    Reply(Vec<PyValue>),
    /// Close the connection. The reason goes in the log, and says what's wrong.
    Reject(String),
}

pub struct Handshake {
    expecting: Expecting,
}

impl Handshake {
    pub fn new() -> Handshake {
        Handshake {
            expecting: Expecting::Version,
        }
    }

    #[cfg(test)]
    pub fn expecting(&self) -> Expecting {
        self.expecting
    }

    pub fn handle(&mut self, message: &PyValue, players_online: i64) -> Outcome {
        match self.expecting {
            Expecting::Version => self.handle_version(message),
            Expecting::Command => self.handle_command(message, players_online),
            Expecting::Crypto => self.handle_crypto(message),
            Expecting::Login => Outcome::Reject("logging in isn't built yet".to_string()),
        }
    }

    fn handle_version(&mut self, message: &PyValue) -> Outcome {
        let items = match message {
            PyValue::PyTuple(items) => items,
            _ => return unexpected("the client's version", message),
        };

        if items.len() != 6 {
            return unexpected("the client's version", message);
        }

        if items[0] != PyValue::PyInteger(BIRTHDAY) {
            let reason = format!(
                "the client isn't EVE Online: it sent {} where EVE sends {BIRTHDAY}",
                items[0]
            );

            return Outcome::Reject(reason);
        }

        if items[1] != PyValue::PyInteger(MACHO_VERSION) {
            let reason = format!(
                "the client speaks protocol version {}, but this server needs {MACHO_VERSION}. \
                 Use client build {BUILD}",
                items[1]
            );

            return Outcome::Reject(reason);
        }

        if items[4] != PyValue::PyInteger(BUILD) {
            let reason = format!(
                "the client is build {}, but this server needs build {BUILD}",
                items[4]
            );

            return Outcome::Reject(reason);
        }

        self.expecting = Expecting::Command;
        Outcome::Reply(Vec::new())
    }

    fn handle_command(&mut self, message: &PyValue, players_online: i64) -> Outcome {
        let items = match message {
            PyValue::PyTuple(items) => items,
            _ => return unexpected("a QC or VK command", message),
        };

        let queue_check = vec![PyValue::PyNone, PyValue::PyString(b"QC".to_vec())];

        if *items == queue_check {
            // No queue, then everything again from the top
            self.expecting = Expecting::Version;
            let replies = vec![PyValue::PyInteger(0), version(players_online)];
            return Outcome::Reply(replies);
        }

        // The key after "VK" isn't checked by anything, so any value will do
        if items.len() == 3
            && items[0] == PyValue::PyNone
            && items[1] == PyValue::PyString(b"VK".to_vec())
        {
            self.expecting = Expecting::Crypto;
            return Outcome::Reply(Vec::new());
        }

        unexpected("a QC or VK command", message)
    }

    fn handle_crypto(&mut self, message: &PyValue) -> Outcome {
        let items = match message {
            PyValue::PyTuple(items) => items,
            _ => return unexpected("the crypto request", message),
        };

        if items.len() != 2 {
            return unexpected("the crypto request", message);
        }

        let name = match &items[0] {
            PyValue::PyString(name) => name,
            _ => return unexpected("the crypto request", message),
        };

        if name != b"placebo" {
            let reason = format!(
                "the client wants \"{}\" encryption, which this server doesn't do. \
                 Set cryptopack=Placebo in the client's start.ini",
                name.escape_ascii()
            );

            return Outcome::Reject(reason);
        }

        self.expecting = Expecting::Login;
        Outcome::Reply(vec![PyValue::PyString(b"OK CC".to_vec())])
    }
}

/// What the server sends first, and again after a queue check.
pub fn version(players_online: i64) -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyInteger(BIRTHDAY),
        PyValue::PyInteger(MACHO_VERSION),
        PyValue::PyInteger(players_online),
        PyValue::PyFloat(VERSION),
        PyValue::PyInteger(BUILD),
        PyValue::PyString(PROJECT.to_vec()),
        PyValue::PyNone,
    ])
}

fn unexpected(wanted: &str, message: &PyValue) -> Outcome {
    let shown = text::shorten(&message.to_string(), SHOWN_CHARACTERS);
    Outcome::Reject(format!("expected {wanted}, got {shown}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::PyValue::*;

    // What the real client sent, from a wiretap recording of EveJS

    fn client_version() -> PyValue {
        PyTuple(vec![
            PyInteger(170472),
            PyInteger(496),
            PyInteger(0),
            PyFloat(24.02),
            PyInteger(3724492),
            PyString(b"V24.02@ccp".to_vec()),
        ])
    }

    fn queue_check() -> PyValue {
        PyTuple(vec![PyNone, PyString(b"QC".to_vec())])
    }

    fn vk() -> PyValue {
        PyTuple(vec![
            PyNone,
            PyString(b"VK".to_vec()),
            PyString(b"57423".to_vec()),
        ])
    }

    fn placebo() -> PyValue {
        PyTuple(vec![PyString(b"placebo".to_vec()), PyDict(vec![])])
    }

    fn rejected(outcome: Outcome) -> String {
        match outcome {
            Outcome::Reject(reason) => reason,
            Outcome::Reply(replies) => panic!("expected a reject, got replies {replies:?}"),
        }
    }

    #[test]
    fn the_version_matches_what_evejs_sent() {
        let recorded = PyTuple(vec![
            PyInteger(170472),
            PyInteger(496),
            PyInteger(65),
            PyFloat(24.02),
            PyInteger(3724492),
            PyString(b"V24.02@ccp".to_vec()),
            PyNone,
        ]);

        assert_eq!(version(65), recorded);
    }

    #[test]
    fn the_recorded_login_runs_through() {
        let mut handshake = Handshake::new();

        // The login screen checks the queue first
        assert_eq!(
            handshake.handle(&client_version(), 0),
            Outcome::Reply(vec![])
        );

        assert_eq!(
            handshake.handle(&queue_check(), 0),
            Outcome::Reply(vec![PyInteger(0), version(0)])
        );

        assert_eq!(handshake.expecting(), Expecting::Version);

        // Then logs in on the same connection
        assert_eq!(
            handshake.handle(&client_version(), 0),
            Outcome::Reply(vec![])
        );

        assert_eq!(handshake.handle(&vk(), 0), Outcome::Reply(vec![]));

        assert_eq!(
            handshake.handle(&placebo(), 0),
            Outcome::Reply(vec![PyString(b"OK CC".to_vec())])
        );

        assert_eq!(handshake.expecting(), Expecting::Login);
    }

    #[test]
    fn a_different_client_is_turned_away() {
        let mut wrong_build = client_version();
        let mut wrong_protocol = client_version();
        let mut not_eve = client_version();

        if let PyTuple(items) = &mut wrong_build {
            items[4] = PyInteger(3800000);
        }

        if let PyTuple(items) = &mut wrong_protocol {
            items[1] = PyInteger(500);
        }

        if let PyTuple(items) = &mut not_eve {
            items[0] = PyInteger(1);
        }

        assert_eq!(
            rejected(Handshake::new().handle(&wrong_build, 0)),
            "the client is build 3800000, but this server needs build 3724492"
        );

        assert_eq!(
            rejected(Handshake::new().handle(&wrong_protocol, 0)),
            "the client speaks protocol version 500, but this server needs 496. \
             Use client build 3724492"
        );

        assert_eq!(
            rejected(Handshake::new().handle(&not_eve, 0)),
            "the client isn't EVE Online: it sent 1 where EVE sends 170472"
        );
    }

    #[test]
    fn encryption_points_at_start_ini() {
        let mut handshake = Handshake::new();
        handshake.handle(&client_version(), 0);
        handshake.handle(&vk(), 0);

        let request = PyTuple(vec![PyString(b"cryptoapi".to_vec()), PyDict(vec![])]);

        assert_eq!(
            rejected(handshake.handle(&request, 0)),
            "the client wants \"cryptoapi\" encryption, which this server doesn't do. \
             Set cryptopack=Placebo in the client's start.ini"
        );
    }

    #[test]
    fn anything_else_says_what_was_expected() {
        assert_eq!(
            rejected(Handshake::new().handle(&PyInteger(5), 0)),
            "expected the client's version, got 5"
        );

        let mut handshake = Handshake::new();
        handshake.handle(&client_version(), 0);
        let unknown = PyTuple(vec![PyNone, PyString(b"XX".to_vec())]);

        assert_eq!(
            rejected(handshake.handle(&unknown, 0)),
            "expected a QC or VK command, got (None, b\"XX\")"
        );
    }

    #[test]
    fn the_login_is_not_built_yet() {
        let mut handshake = Handshake::new();
        handshake.handle(&client_version(), 0);
        handshake.handle(&vk(), 0);
        handshake.handle(&placebo(), 0);

        assert_eq!(
            rejected(handshake.handle(&PyNone, 0)),
            "logging in isn't built yet"
        );
    }
}
