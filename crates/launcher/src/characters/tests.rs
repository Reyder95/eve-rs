//! Tests of the server sets against a stand-in server.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use super::*;
use crate::characters::view::SetView;

/// A server where every account has one character, which is in the game. `accepts` is the key
/// that works.
struct StandIn {
    address: SocketAddr,
    accepts: Arc<Mutex<String>>,
    /// The first line and body of each request.
    asked: Arc<Mutex<Vec<String>>>,
}

fn stand_in() -> StandIn {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let accepts = Arc::new(Mutex::new("the key".to_string()));
    let asked = Arc::new(Mutex::new(Vec::new()));

    let accepted = accepts.clone();
    let log = asked.clone();

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read_request(&mut stream);
            let answer = answer(&request, &accepted.lock().unwrap());

            log.lock().unwrap().push(request);
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });

    StandIn {
        address,
        accepts,
        asked,
    }
}

fn read_request(stream: &mut impl Read) -> String {
    let mut request = String::new();
    let mut bytes = [0; 1024];

    // Every request ends with a JSON object
    while !request.ends_with('}') {
        let count = stream.read(&mut bytes).unwrap();
        request.push_str(&String::from_utf8_lossy(&bytes[..count]));
    }

    request
}

fn answer(request: &str, accepts: &str) -> String {
    if request.starts_with("POST /launcher/sign-in ") {
        return format!("HTTP/1.1 200 OK\r\n\r\n{{\"account\":\"Scarlet\",\"key\":\"{accepts}\"}}");
    }

    if !request.contains(&format!("\"key\":\"{accepts}\"")) {
        let refusal = "{\"error\":\"notSignedIn\",\"message\":\"not signed in\"}";
        return format!("HTTP/1.1 401 Unauthorized\r\n\r\n{refusal}");
    }

    if request.starts_with("POST /launcher/characters ") {
        let bob = "{\"id\":1,\"name\":\"Bob\",\"ship\":\"Dinghy\",\"station\":null}";
        let logins = "\"loggedIn\":true,\"inGame\":1";
        return format!("HTTP/1.1 200 OK\r\n\r\n{{\"characters\":[{bob}],{logins}}}");
    }

    if request.starts_with("POST /launcher/code ") {
        return "HTTP/1.1 200 OK\r\n\r\n{\"code\":\"a code\"}".to_string();
    }

    "HTTP/1.1 200 OK\r\n\r\n{}".to_string()
}

impl StandIn {
    fn in_use(&self, id: &str, external: bool) -> InUse {
        InUse {
            external,
            address: Some(self.address),
            server: Some(Description {
                id: id.to_string(),
                check_passwords: false,
                auto_create_accounts: true,
            }),
            problem: None,
        }
    }

    fn times_asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

const SCARLET: Login = Login {
    account: "scarlet",
    password: "",
};

fn view_in_use(sets: &ServerSets, in_use: &InUse) -> SetView {
    for view in view::all(sets, in_use) {
        if view.in_use {
            return view;
        }
    }

    panic!("no server set is in use");
}

#[test]
fn signing_in_makes_the_server_set() {
    let server = stand_in();
    let in_use = server.in_use("home", false);
    let mut sets = ServerSets::default();

    sign_in(&mut sets, &in_use, LOCAL, &SCARLET).unwrap();

    let view = view_in_use(&sets, &in_use);
    assert_eq!(view.name, "Local");
    assert_eq!(view.accounts[0].name, "Scarlet");
    assert_eq!(view.accounts[0].characters[0].name, "Bob");
    assert!(view.accounts[0].logged_in);
    assert_eq!(view.accounts[0].in_game, Some(1));

    // Everything is saved except who's logged in
    let saved = sets.to_save();
    assert_eq!(saved.sets[0].accounts[0].in_game, None);
    sets.clear_logins();
    assert_eq!(saved, sets);

    // Signing in again replaces the account
    sign_in(&mut sets, &in_use, LOCAL, &SCARLET).unwrap();
    assert_eq!(sets.sets[0].accounts.len(), 1);

    let code = login_code(&mut sets, &in_use, LOCAL, "Scarlet", Some(1));
    assert_eq!(code, Ok("a code".to_string()));

    sign_out(&mut sets, &in_use, LOCAL, "Scarlet").unwrap();
    assert_eq!(sets.to_save(), ServerSets::default());
}

#[test]
fn a_refused_key_needs_a_new_sign_in_but_keeps_the_characters() {
    let server = stand_in();
    let in_use = server.in_use("home", false);
    let mut sets = ServerSets::default();
    sign_in(&mut sets, &in_use, LOCAL, &SCARLET).unwrap();

    *server.accepts.lock().unwrap() = "another key".to_string();
    refresh(&mut sets, &in_use);

    let view = view_in_use(&sets, &in_use);
    assert!(!view.accounts[0].signed_in);
    assert_eq!(view.accounts[0].characters.len(), 1);
}

#[test]
fn a_known_server_at_a_new_address_gets_no_keys_until_confirmed() {
    let before = stand_in();
    let set = external_id("friend");
    let mut sets = ServerSets::default();
    sign_in(&mut sets, &before.in_use("friend", true), &set, &SCARLET).unwrap();

    let after = stand_in();
    let in_use = after.in_use("friend", true);
    let address = after.address.to_string();

    refresh(&mut sets, &in_use);
    assert!(sign_in(&mut sets, &in_use, &set, &SCARLET).is_err());
    assert!(login_code(&mut sets, &in_use, &set, "Scarlet", Some(1)).is_err());
    assert_eq!(after.times_asked(), 0);

    let view = view_in_use(&sets, &in_use);
    assert_eq!(view.new_address, Some(address.clone()));
    assert_eq!(view.name, before.address.to_string());

    // Only the address the player was shown counts
    assert!(confirm_address(&mut sets, &in_use, &set, &view.name).is_err());
    confirm_address(&mut sets, &in_use, &set, &address).unwrap();

    refresh(&mut sets, &in_use);
    assert_eq!(after.times_asked(), 1);
    assert_eq!(view_in_use(&sets, &in_use).new_address, None);
}

#[test]
fn an_external_server_never_gets_the_local_keys() {
    let home = stand_in();
    let mut sets = ServerSets::default();
    sign_in(&mut sets, &home.in_use("home", false), LOCAL, &SCARLET).unwrap();

    // It claims to be the local server
    let other = stand_in();
    let in_use = other.in_use("home", true);
    refresh(&mut sets, &in_use);

    assert_eq!(other.times_asked(), 0);
    assert!(login_code(&mut sets, &in_use, LOCAL, "Scarlet", Some(1)).is_err());
    assert!(view_in_use(&sets, &in_use).accounts.is_empty());
}

#[test]
fn an_offline_server_shows_what_was_saved() {
    let server = stand_in();
    let mut in_use = server.in_use("friend", true);
    let mut sets = ServerSets::default();
    let set = external_id("friend");
    sign_in(&mut sets, &in_use, &set, &SCARLET).unwrap();

    in_use.server = None;
    refresh(&mut sets, &in_use);

    let view = view_in_use(&sets, &in_use);
    assert!(!view.online);
    assert!(!view.accounts[0].logged_in);
    assert_eq!(view.accounts[0].in_game, None);
    assert_eq!(view.id, set);
    assert_eq!(view.accounts[0].characters.len(), 1);
}

#[test]
fn the_page_never_gets_a_key() {
    let server = stand_in();
    let in_use = server.in_use("home", false);
    let mut sets = ServerSets::default();
    sign_in(&mut sets, &in_use, LOCAL, &SCARLET).unwrap();

    let page = serde_json::to_string(&view::all(&sets, &in_use)).unwrap();
    assert!(page.contains("Scarlet") && !page.contains("the key"));
}
