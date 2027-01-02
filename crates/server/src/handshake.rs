//! The first messages on every connection, before the client has logged in.
//!
//! The server speaks first, with its version. The client answers with its own version, then a
//! command. "QC" only asks how busy the server is, which the login screen does, and the server
//! answers and starts over. "VK" starts a real login: the client asks for "placebo" crypto,
//! meaning none, and the server says "OK CC". Then the client sends the account name and a hash
//! of the password, which the connection checks against the database.
//!
//! If the account is refused, the server says why and closes. If it's accepted, the server sends
//! its own details and a "signed function", a bit of Python the client runs. The client answers
//! with what the function printed, and the server finishes with the session: who the player is,
//! and the IDs this connection goes by from now on.

use wire::PyValue;

use crate::signed_function::SIGNED_FUNCTION;
use crate::text;

/// The client build this server talks to, and the values that go with it.
pub const BIRTHDAY: i64 = 170472;
pub const MACHO_VERSION: i64 = 496;
pub const VERSION: f64 = 24.02;
pub const BUILD: i64 = 3724492;
pub const PROJECT: &[u8] = b"V24.02@ccp";

/// How much of an unexpected message goes into a reject reason.
const SHOWN_CHARACTERS: usize = 200;

const LONGEST_ACCOUNT_NAME: usize = 64;

/// The server's node, as the client sees it. Client IDs end in it. The client accepts any
/// number, and this one matches the recording.
pub const NODE_ID: i64 = 65450;

/// What the client asks for its password to be sent as: 2 means hashed.
const PASSWORD_VERSION: i64 = 2;

/// From CCP's code, as the recording has them. The client answers the challenge with its own
/// number, and nothing checks either.
const CHALLENGE: &[u8] = b"55087";
const BOOT_CODENAME: &[u8] = b"V24.02";
const BOOT_REGION: &[u8] = b"ccp";

/// A player's roles: the base roles every session has, with no GM roles on top.
const PLAYER_ROLE: i64 = 0x6000_0000_8000_0000;

/// A GM's roles on top of those: GML and WORLDMOD. The client shows its GM menus with them, and
/// colors the GM's chat lines.
pub const GM_ROLES: i64 = 0x0040_0000_0000_1000;

/// 30 is a normal player account. 5 is a game session.
const USER_TYPE: i64 = 30;
const SESSION_TYPE: i64 = 5;
const SESSION_INIT_TYPE: i64 = 18;

const COUNTRY_CODE: &[u8] = b"GB";
const DEFAULT_LANGUAGE: &str = "EN";

/// Where the client sends bug reports. Nothing listens here, so reports never reach CCP. Left
/// out, the client would use CCP's own address.
const BUG_REPORT_SERVER: &[u8] = b"http://127.0.0.1:26004/api";

/// The message the handshake is waiting for next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expecting {
    Version,
    Command,
    Crypto,
    Login,
    /// The database's answer, through `accept` or `refuse`. Nothing from the client is expected.
    Account,
    FunctionResult,
    /// The handshake is over.
    Nothing,
}

/// Who this connection is, once the account has been accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub user_id: i64,
    pub client_id: i64,
    pub session_id: i64,
    /// The client's IP address, as text.
    pub address: String,
    pub gm: bool,
}

impl Session {
    fn role(&self) -> i64 {
        if self.gm {
            PLAYER_ROLE | GM_ROLES
        } else {
            PLAYER_ROLE
        }
    }
}

/// What the connection should do after a message.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Send these, in order, and carry on.
    Reply(Vec<PyValue>),
    /// Close the connection. The reason goes in the log, and says what's wrong.
    Reject(String),
    /// The client wants to log in as this account. The connection checks it against the
    /// database, because the handshake itself never touches storage.
    LogIn {
        name: String,
        password_hash: Vec<u8>,
    },
    /// The handshake is over: send these, and the client is logged in.
    LoggedIn(Vec<PyValue>),
}

pub struct Handshake {
    expecting: Expecting,
    language: String,
    session: Option<Session>,
}

impl Handshake {
    pub fn new() -> Handshake {
        Handshake {
            expecting: Expecting::Version,
            language: DEFAULT_LANGUAGE.to_string(),
            session: None,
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
            Expecting::Login => self.handle_login(message),
            Expecting::Account => unexpected("nothing until the account is checked", message),
            Expecting::FunctionResult => self.handle_function_result(message),
            Expecting::Nothing => unexpected("nothing, the handshake is over", message),
        }
    }

    /// The account is fine: send the server's details and the signed function. `image_port`
    /// is where the client gets pictures.
    pub fn accept(
        &mut self,
        session: Session,
        players_online: i64,
        image_port: u16,
    ) -> Vec<PyValue> {
        self.session = Some(session);
        self.expecting = Expecting::FunctionResult;

        vec![
            PyValue::PyInteger(PASSWORD_VERSION),
            server_handshake(players_online, image_port),
        ]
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

    /// The login is a tuple: 64 bytes the placebo crypto doesn't use, then a dict of details.
    fn handle_login(&mut self, message: &PyValue) -> Outcome {
        let items = match message {
            PyValue::PyTuple(items) => items,
            _ => return unexpected("the login", message),
        };

        if items.len() != 2 {
            return unexpected("the login", message);
        }

        let details = match &items[1] {
            PyValue::PyDict(pairs) => pairs,
            _ => return unexpected("the login", message),
        };

        let name = match dict_get(details, b"user_name") {
            Some(PyValue::PyUnicodeString(name)) => name.clone(),
            _ => return Outcome::Reject("the login has no account name".to_string()),
        };

        if name.is_empty() || name.chars().count() > LONGEST_ACCOUNT_NAME {
            let reason = format!("account names must be 1 to {LONGEST_ACCOUNT_NAME} characters");
            return Outcome::Reject(reason);
        }

        let password_hash = match dict_get(details, b"user_password_hash") {
            Some(PyValue::PyString(hash)) => hash.clone(),
            _ => {
                let reason = "the login has no password hash. Logging in through EVE's single \
                              sign-on isn't supported";

                return Outcome::Reject(reason.to_string());
            }
        };

        // Only used for the session, so a strange one is replaced instead of refused
        if let Some(PyValue::PyUnicodeString(language)) = dict_get(details, b"user_languageid") {
            let count = language.chars().count();

            if (2..=8).contains(&count) && language.chars().all(|c| c.is_ascii_alphanumeric()) {
                self.language = language.clone();
            }
        }

        self.expecting = Expecting::Account;

        Outcome::LogIn {
            name,
            password_hash,
        }
    }

    /// The client ran the signed function, and sends back what it printed and returned.
    fn handle_function_result(&mut self, message: &PyValue) -> Outcome {
        let items = match message {
            PyValue::PyTuple(items) => items,
            _ => return unexpected("the signed function's result", message),
        };

        if items.len() != 3 {
            return unexpected("the signed function's result", message);
        }

        let session = match &self.session {
            Some(session) => session,
            None => return Outcome::Reject("the account was never accepted".to_string()),
        };

        let replies = vec![
            acknowledgement(session, &self.language),
            session_start(session, &self.language),
        ];

        self.expecting = Expecting::Nothing;
        Outcome::LoggedIn(replies)
    }
}

/// The account is refused: say why, and the client shows it in a dialog. The connection closes
/// after this. `code` is one the client knows, such as "LoginAuthFailed".
pub fn refuse(code: &str) -> Vec<PyValue> {
    vec![PyValue::PyInteger(PASSWORD_VERSION), transport_closed(code)]
}

/// The client turns this into a GPSTransportClosed exception and reads the code from it.
pub fn transport_closed(code: &str) -> PyValue {
    let name = "carbon.common.script.net.GPSExceptions.GPSTransportClosed";

    let arguments = PyValue::PyTuple(vec![
        PyValue::PyString(code.as_bytes().to_vec()),
        PyValue::PyString(code.as_bytes().to_vec()),
        PyValue::PyDict(Vec::new()),
    ]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(PyValue::PyTuple(vec![
            PyValue::PyToken(name.to_string()),
            arguments,
        ])),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

/// The server's details, with the signed function for the client to run.
fn server_handshake(players_online: i64, image_port: u16) -> PyValue {
    let signed_function = PyValue::PyTuple(vec![
        PyValue::PyBuffer(marshaled(SIGNED_FUNCTION)),
        PyValue::PyInteger(0),
    ]);

    let image_server = format!("http://127.0.0.1:{image_port}/");

    // Settings for the client. Telemetry is left out on purpose: the client only starts it
    // when its key is here.
    let config_values = PyValue::PyDict(vec![
        (
            key("bugReporting_BugReportServer"),
            bytes(BUG_REPORT_SERVER),
        ),
        (key("imageserverurl"), bytes(image_server.as_bytes())),
        (key("defaultPortraitSaveSize"), PyValue::PyInteger(1024)),
        (key("air_npe_enabled"), PyValue::PyInteger(0)),
    ]);

    let details = PyValue::PyDict(vec![
        (key("challenge_responsehash"), bytes(CHALLENGE)),
        (key("macho_version"), PyValue::PyInteger(MACHO_VERSION)),
        (key("boot_version"), PyValue::PyFloat(VERSION)),
        (key("boot_build"), PyValue::PyInteger(BUILD)),
        (key("boot_codename"), bytes(BOOT_CODENAME)),
        (key("boot_region"), bytes(BOOT_REGION)),
        (key("cluster_usercount"), PyValue::PyInteger(players_online)),
        (key("proxy_nodeid"), PyValue::PyInteger(NODE_ID)),
        (key("user_logonqueueposition"), PyValue::PyInteger(1)),
        (key("config_vals"), config_values),
    ]);

    PyValue::PyTuple(vec![
        bytes(b""),
        signed_function,
        PyValue::PyDict(Vec::new()),
        details,
    ])
}

/// Text in Python's marshal format: a type letter, the length, then the text.
fn marshaled(text: &str) -> Vec<u8> {
    let length = text.len() as u32;

    let mut bytes = vec![b't'];
    bytes.extend(length.to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes
}

/// The last handshake message: the client is logged in after this.
fn acknowledgement(session: &Session, language: &str) -> PyValue {
    let session_init = PyValue::PyDict(vec![
        (key("languageID"), bytes(language.as_bytes())),
        (key("countryCode"), bytes(COUNTRY_CODE)),
        (key("userid"), PyValue::PyInteger(session.user_id)),
        (key("maxSessionTime"), PyValue::PyNone),
        (key("userType"), PyValue::PyInteger(USER_TYPE)),
        (key("role"), PyValue::PyInteger(session.role())),
        (key("address"), bytes(session.address.as_bytes())),
        (key("inDetention"), PyValue::PyNone),
    ]);

    PyValue::PyDict(vec![
        (key("live_updates"), PyValue::PyList(Vec::new())),
        (key("session_init"), session_init),
        (key("sessionID"), PyValue::PyInteger(session.session_id)),
        (key("client_hash"), PyValue::PyNone),
        (key("access_token"), PyValue::PyNone),
        (key("computer_hash"), PyValue::PyNone),
        (key("user_clientid"), PyValue::PyInteger(session.client_id)),
    ])
}

/// The session's starting state. The client waits for this before it calls anything.
fn session_start(session: &Session, language: &str) -> PyValue {
    let state = PyValue::PyDict(vec![
        (key("userid"), PyValue::PyInteger(session.user_id)),
        (key("userType"), PyValue::PyInteger(USER_TYPE)),
        (key("role"), PyValue::PyInteger(session.role())),
        (key("address"), bytes(session.address.as_bytes())),
        (key("languageID"), bytes(language.as_bytes())),
        (key("countryCode"), bytes(COUNTRY_CODE)),
    ]);

    let payload = PyValue::PyTuple(vec![
        PyValue::PyInteger(session.session_id),
        PyValue::PyInteger(SESSION_TYPE),
        state,
    ]);

    // A machoNet packet: its type, where it's from, where it's going, the user, the payload,
    // named payload, then eight fields nothing uses yet
    let mut packet = vec![
        PyValue::PyInteger(SESSION_INIT_TYPE),
        machonet_address(1, NODE_ID),
        machonet_address(2, session.client_id),
        PyValue::PyInteger(session.user_id),
        payload,
        PyValue::PyDict(Vec::new()),
    ];

    for _ in 0..8 {
        packet.push(PyValue::PyNone);
    }

    PyValue::PyObject {
        name: "carbon.common.script.net.machoNetPacket.SessionInitialStateNotification".to_string(),
        args: Box::new(PyValue::PyTuple(packet)),
    }
}

/// `kind` 1 is a server node, 2 is a client.
pub fn machonet_address(kind: i64, id: i64) -> PyValue {
    PyValue::PyObject {
        name: "carbon.common.script.net.machoNetPacket.MachoAddress".to_string(),
        args: Box::new(PyValue::PyTuple(vec![
            PyValue::PyInteger(kind),
            PyValue::PyInteger(id),
            PyValue::PyNone,
            PyValue::PyNone,
        ])),
    }
}

fn key(name: &str) -> PyValue {
    PyValue::PyString(name.as_bytes().to_vec())
}

fn bytes(value: &[u8]) -> PyValue {
    PyValue::PyString(value.to_vec())
}

/// The value for a key in a dict whose keys are byte strings, like the login's.
fn dict_get<'a>(pairs: &'a [(PyValue, PyValue)], key: &[u8]) -> Option<&'a PyValue> {
    let wanted = PyValue::PyString(key.to_vec());

    for (name, value) in pairs {
        if *name == wanted {
            return Some(value);
        }
    }

    None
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

    // What the real client sent, from a wiretap recording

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

    fn login(details: Vec<(PyValue, PyValue)>) -> PyValue {
        PyTuple(vec![PyString(vec![0; 64]), PyDict(details)])
    }

    fn recorded_details() -> Vec<(PyValue, PyValue)> {
        let key = |name: &str| PyString(name.as_bytes().to_vec());

        vec![
            (key("boot_version"), PyFloat(24.02)),
            (key("boot_region"), PyString(b"ccp".to_vec())),
            (key("user_sso_token"), PyNone),
            (key("user_password"), PyNone),
            (key("user_password_hash"), PyString(vec![7; 20])),
            (key("boot_codename"), PyString(b"V24.02".to_vec())),
            (key("user_languageid"), PyUnicodeString("EN".to_string())),
            (key("user_affiliateid"), PyInteger(0)),
            (key("macho_version"), PyInteger(496)),
            (key("boot_build"), PyInteger(3724492)),
            (
                key("user_name"),
                PyUnicodeString("ScarletIndustry1".to_string()),
            ),
        ]
    }

    fn without(key: &[u8]) -> Vec<(PyValue, PyValue)> {
        let mut details = recorded_details();
        details.retain(|(name, _)| name != &PyString(key.to_vec()));
        details
    }

    fn at_the_login() -> Handshake {
        let mut handshake = Handshake::new();
        handshake.handle(&client_version(), 0);
        handshake.handle(&vk(), 0);
        handshake.handle(&placebo(), 0);
        handshake
    }

    fn rejected(outcome: Outcome) -> String {
        match outcome {
            Outcome::Reject(reason) => reason,
            other => panic!("expected a reject, got {other:?}"),
        }
    }

    #[test]
    fn the_version_matches_the_recording() {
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
    fn the_recorded_login_gives_the_name_and_hash() {
        let mut handshake = at_the_login();

        assert_eq!(
            handshake.handle(&login(recorded_details()), 0),
            Outcome::LogIn {
                name: "ScarletIndustry1".to_string(),
                password_hash: vec![7; 20],
            }
        );
    }

    #[test]
    fn a_login_without_a_name_is_turned_away() {
        let mut handshake = at_the_login();

        assert_eq!(
            rejected(handshake.handle(&login(without(b"user_name")), 0)),
            "the login has no account name"
        );
    }

    #[test]
    fn names_must_not_be_empty_or_too_long() {
        let mut empty = recorded_details();
        empty[10].1 = PyUnicodeString(String::new());

        let mut too_long = recorded_details();
        too_long[10].1 = PyUnicodeString("a".repeat(65));

        let reason = "account names must be 1 to 64 characters";
        assert_eq!(rejected(at_the_login().handle(&login(empty), 0)), reason);
        assert_eq!(rejected(at_the_login().handle(&login(too_long), 0)), reason);
    }

    #[test]
    fn a_login_without_a_hash_points_at_single_sign_on() {
        let mut handshake = at_the_login();

        assert_eq!(
            rejected(handshake.handle(&login(without(b"user_password_hash")), 0)),
            "the login has no password hash. Logging in through EVE's single sign-on isn't \
             supported"
        );
    }

    #[test]
    fn something_else_at_the_login_says_what_was_expected() {
        let mut handshake = at_the_login();

        assert_eq!(
            rejected(handshake.handle(&PyNone, 0)),
            "expected the login, got None"
        );
    }

    // The IDs and address from the recording, so the replies can be checked against it
    fn recorded_session() -> Session {
        Session {
            user_id: 505,
            client_id: 20000065450,
            session_id: 26971395421240,
            address: "172.19.0.1".to_string(),
            gm: false,
        }
    }

    #[test]
    fn only_gms_get_the_gm_roles() {
        let player = recorded_session();

        let gm = Session {
            gm: true,
            ..recorded_session()
        };

        let role = format!("b\"role\": {}", PLAYER_ROLE | GM_ROLES);

        assert_eq!(gm.role() - player.role(), GM_ROLES);
        assert!(acknowledgement(&gm, "EN").to_string().contains(&role));
        assert!(session_start(&gm, "EN").to_string().contains(&role));
        assert!(!acknowledgement(&player, "EN").to_string().contains(&role));
        assert!(!session_start(&player, "EN").to_string().contains(&role));
    }

    fn function_result() -> PyValue {
        PyTuple(vec![
            PyString(b"44596".to_vec()),
            PyString(Vec::new()),
            PyNone,
        ])
    }

    const IMAGE_PORT: u16 = 26001;

    fn accepted() -> Handshake {
        let mut handshake = at_the_login();
        handshake.handle(&login(recorded_details()), 0);
        handshake.accept(recorded_session(), 0, IMAGE_PORT);
        handshake
    }

    fn logged_in(outcome: Outcome) -> Vec<PyValue> {
        match outcome {
            Outcome::LoggedIn(replies) => replies,
            other => panic!("expected the login to finish, got {other:?}"),
        }
    }

    fn get<'a>(dict: &'a PyValue, name: &str) -> Option<&'a PyValue> {
        match dict {
            PyDict(pairs) => dict_get(pairs, name.as_bytes()),
            _ => panic!("expected a dict, got {dict}"),
        }
    }

    #[test]
    fn the_login_waits_for_the_account_check() {
        let mut handshake = at_the_login();
        handshake.handle(&login(recorded_details()), 0);

        assert_eq!(handshake.expecting(), Expecting::Account);

        assert_eq!(
            rejected(handshake.handle(&PyNone, 0)),
            "expected nothing until the account is checked, got None"
        );
    }

    #[test]
    fn an_accepted_account_gets_the_server_handshake() {
        let mut handshake = at_the_login();
        handshake.handle(&login(recorded_details()), 0);

        let replies = handshake.accept(recorded_session(), 3, IMAGE_PORT);

        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0], PyInteger(2));
        assert_eq!(handshake.expecting(), Expecting::FunctionResult);

        let items = match &replies[1] {
            PyTuple(items) => items,
            other => panic!("expected a tuple, got {other}"),
        };

        assert_eq!(items.len(), 4);
        assert_eq!(items[0], PyString(Vec::new()));

        assert_eq!(
            items[1],
            PyTuple(vec![PyBuffer(marshaled(SIGNED_FUNCTION)), PyInteger(0)])
        );

        assert_eq!(marshaled("None"), b"t\x04\x00\x00\x00None");

        assert_eq!(items[2], PyDict(vec![]));
        assert_eq!(get(&items[3], "cluster_usercount"), Some(&PyInteger(3)));
        assert_eq!(get(&items[3], "proxy_nodeid"), Some(&PyInteger(65450)));
    }

    #[test]
    fn the_client_never_reports_to_ccp() {
        let replies = at_the_login().accept(recorded_session(), 0, IMAGE_PORT);

        let details = match &replies[1] {
            PyTuple(items) => &items[3],
            other => panic!("expected a tuple, got {other}"),
        };

        let config_values = get(details, "config_vals").unwrap();

        assert_eq!(
            get(config_values, "bugReporting_BugReportServer"),
            Some(&PyString(b"http://127.0.0.1:26004/api".to_vec()))
        );

        assert_eq!(
            get(config_values, "monolith_honeycomb_public_write_key"),
            None
        );
    }

    #[test]
    fn pictures_come_from_the_images_port() {
        let replies = at_the_login().accept(recorded_session(), 0, 26101);

        let details = match &replies[1] {
            PyTuple(items) => &items[3],
            other => panic!("expected a tuple, got {other}"),
        };

        let config_values = get(details, "config_vals").unwrap();

        assert_eq!(
            get(config_values, "imageserverurl"),
            Some(&PyString(b"http://127.0.0.1:26101/".to_vec()))
        );
    }

    #[test]
    fn the_function_result_finishes_the_login_like_the_recording() {
        let mut handshake = accepted();

        let replies = logged_in(handshake.handle(&function_result(), 0));

        // The recording's #13, with a player's role and no access token
        let recorded_acknowledgement = PyDict(vec![
            (key("live_updates"), PyList(vec![])),
            (
                key("session_init"),
                PyDict(vec![
                    (key("languageID"), PyString(b"EN".to_vec())),
                    (key("countryCode"), PyString(b"GB".to_vec())),
                    (key("userid"), PyInteger(505)),
                    (key("maxSessionTime"), PyNone),
                    (key("userType"), PyInteger(30)),
                    (key("role"), PyInteger(PLAYER_ROLE)),
                    (key("address"), PyString(b"172.19.0.1".to_vec())),
                    (key("inDetention"), PyNone),
                ]),
            ),
            (key("sessionID"), PyInteger(26971395421240)),
            (key("client_hash"), PyNone),
            (key("access_token"), PyNone),
            (key("computer_hash"), PyNone),
            (key("user_clientid"), PyInteger(20000065450)),
        ]);

        let address = |kind: i64, id: i64| PyObject {
            name: "carbon.common.script.net.machoNetPacket.MachoAddress".to_string(),
            args: Box::new(PyTuple(vec![
                PyInteger(kind),
                PyInteger(id),
                PyNone,
                PyNone,
            ])),
        };

        // And #14, with a player's role
        let recorded_session_start = PyObject {
            name: "carbon.common.script.net.machoNetPacket.SessionInitialStateNotification"
                .to_string(),
            args: Box::new(PyTuple(vec![
                PyInteger(18),
                address(1, 65450),
                address(2, 20000065450),
                PyInteger(505),
                PyTuple(vec![
                    PyInteger(26971395421240),
                    PyInteger(5),
                    PyDict(vec![
                        (key("userid"), PyInteger(505)),
                        (key("userType"), PyInteger(30)),
                        (key("role"), PyInteger(PLAYER_ROLE)),
                        (key("address"), PyString(b"172.19.0.1".to_vec())),
                        (key("languageID"), PyString(b"EN".to_vec())),
                        (key("countryCode"), PyString(b"GB".to_vec())),
                    ]),
                ]),
                PyDict(vec![]),
                PyNone,
                PyNone,
                PyNone,
                PyNone,
                PyNone,
                PyNone,
                PyNone,
                PyNone,
            ])),
        };

        assert_eq!(
            replies,
            vec![recorded_acknowledgement, recorded_session_start]
        );
        assert_eq!(handshake.expecting(), Expecting::Nothing);
    }

    #[test]
    fn the_session_uses_the_clients_language() {
        let mut details = recorded_details();
        details[6].1 = PyUnicodeString("DE".to_string());

        let mut handshake = at_the_login();
        handshake.handle(&login(details), 0);
        handshake.accept(recorded_session(), 0, IMAGE_PORT);

        let replies = logged_in(handshake.handle(&function_result(), 0));
        let session_init = get(&replies[0], "session_init").unwrap();

        assert_eq!(
            get(session_init, "languageID"),
            Some(&PyString(b"DE".to_vec()))
        );
    }

    #[test]
    fn a_refused_account_is_told_why() {
        let replies = refuse("LoginAuthFailed");

        let closed = PyObjectEx {
            is_ex2: false,
            header: Box::new(PyTuple(vec![
                PyToken("carbon.common.script.net.GPSExceptions.GPSTransportClosed".to_string()),
                PyTuple(vec![
                    PyString(b"LoginAuthFailed".to_vec()),
                    PyString(b"LoginAuthFailed".to_vec()),
                    PyDict(vec![]),
                ]),
            ])),
            list: vec![],
            dict: vec![],
        };

        assert_eq!(replies, vec![PyInteger(2), closed]);
    }

    #[test]
    fn anything_after_the_handshake_is_unexpected() {
        let mut handshake = accepted();
        handshake.handle(&function_result(), 0);

        assert_eq!(
            rejected(handshake.handle(&PyNone, 0)),
            "expected nothing, the handshake is over, got None"
        );
    }

    #[test]
    fn the_replies_can_be_encoded() {
        let mut handshake = accepted();
        let mut replies = refuse("LoginAuthFailed");
        replies.extend(at_the_login().accept(recorded_session(), 0, IMAGE_PORT));
        replies.extend(logged_in(handshake.handle(&function_result(), 0)));

        for reply in &replies {
            assert_eq!(&wire::decode(&wire::encode(reply)).unwrap(), reply);
        }
    }
}
