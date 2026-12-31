//! What the launcher asks the server for: signing in to accounts, their characters, and codes
//! that log the client in.
//!
//! The requests come in through the proxy, under `/launcher/`. Each one is a POST with JSON in
//! it, and gets JSON back. A request that fails gets an `error`, which is a fixed word for the
//! launcher to check, and a `message` to show.

pub mod codes;
pub mod server_id;
pub mod sign_ins;

use std::time::Instant;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue, ORIGIN};
use hyper::{Method, Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::accounts::{self, Account, Refused};
use crate::characters::saved::{self, Character};
use crate::client::Server;
use crate::text;

/// Where the launcher's requests go on the proxy.
pub const PATH: &str = "/launcher/";

/// The most a request can hold, in bytes.
const LONGEST_REQUEST: usize = 4096;

/// The size of the client's password hash, a SHA-1.
const PASSWORD_HASH_BYTES: usize = 20;

/// Everything a request can have in it. What a request leaves out is empty.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Asked {
    account: String,
    /// The hash the client would send for the password, as hex.
    password_hash: String,
    key: String,
    character_id: Option<i64>,
}

/// Why a request failed.
#[derive(Debug, PartialEq)]
struct Failed {
    status: StatusCode,
    error: &'static str,
    message: String,
}

fn failed(status: StatusCode, error: &'static str, message: &str) -> Failed {
    Failed {
        status,
        error,
        message: message.to_string(),
    }
}

/// The reason is for the server's log. The launcher is only told to look there.
fn server_error(reason: &str) -> Failed {
    println!("Launcher: request failed: {reason}");

    let status = StatusCode::INTERNAL_SERVER_ERROR;
    failed(status, "serverError", "server error. See the server log")
}

pub async fn answer(request: Request<Incoming>, server: &Server) -> Response<Full<Bytes>> {
    // Browsers say which site a request comes from, and the launcher doesn't. This stops web
    // pages from using the server
    let from_a_web_page = request.headers().contains_key(ORIGIN);

    let method = request.method().clone();
    let path = request.uri().path().to_string();

    let result = if from_a_web_page {
        let message = "requests from web pages aren't accepted";
        Err(failed(StatusCode::FORBIDDEN, "webPage", message))
    } else if method != Method::POST {
        let message = "the request must be a POST";
        Err(failed(StatusCode::METHOD_NOT_ALLOWED, "notPost", message))
    } else {
        match read(request.into_body()).await {
            Ok(asked) => handle(&path, &asked, server),
            Err(failed) => Err(failed),
        }
    };

    let (status, answer) = match result {
        Ok(answer) => (StatusCode::OK, answer),
        Err(failed) => {
            let answer = json!({ "error": failed.error, "message": failed.message });
            (failed.status, answer)
        }
    };

    let mut response = Response::new(Full::new(Bytes::from(answer.to_string())));
    *response.status_mut() = status;

    let json = HeaderValue::from_static("application/json");
    response.headers_mut().insert(CONTENT_TYPE, json);

    response
}

async fn read(body: Incoming) -> Result<Asked, Failed> {
    let body = match Limited::new(body, LONGEST_REQUEST).collect().await {
        Ok(body) => body.to_bytes(),
        Err(_) => {
            let message = "the request is too long or was cut off";
            return Err(failed(StatusCode::BAD_REQUEST, "badRequest", message));
        }
    };

    match serde_json::from_slice(&body) {
        Ok(asked) => Ok(asked),
        Err(error) => {
            let message = format!("the request isn't valid: {error}");
            Err(failed(StatusCode::BAD_REQUEST, "badRequest", &message))
        }
    }
}

fn handle(path: &str, asked: &Asked, server: &Server) -> Result<Value, Failed> {
    match path {
        "/launcher/server" => Ok(describe(server)),
        "/launcher/sign-in" => sign_in(asked, server),
        "/launcher/characters" => characters(asked, server),
        "/launcher/code" => code(asked, server),
        "/launcher/sign-out" => sign_out(asked, server),
        _ => {
            let message = "this server doesn't have that request";
            Err(failed(StatusCode::NOT_FOUND, "unknownRequest", message))
        }
    }
}

/// What a launcher needs to know before it signs in.
fn describe(server: &Server) -> Value {
    json!({
        "id": server.id,
        "checkPasswords": server.config.account.check_passwords,
        "autoCreateAccounts": server.config.account.auto_create_accounts,
    })
}

/// Signs in to the account. If it doesn't exist, it's created when the config allows that.
fn sign_in(asked: &Asked, server: &Server) -> Result<Value, Failed> {
    let name = asked.account.trim();

    if name.is_empty() || codes::is_code(name) {
        let message = "that isn't a valid account name";
        return Err(failed(StatusCode::BAD_REQUEST, "badName", message));
    }

    let password_hash = match text::from_hex(&asked.password_hash) {
        Some(hash) => hash,
        None => return Err(bad_password_hash()),
    };

    if !password_hash.is_empty() && password_hash.len() != PASSWORD_HASH_BYTES {
        return Err(bad_password_hash());
    }

    let database = server.lock_database();

    let found = match accounts::find(&database, name) {
        Ok(found) => found.is_some(),
        Err(error) => return Err(server_error(&error.to_string())),
    };

    // Without one, nobody could log in to the account once checkPasswords is on
    if !found && server.config.account.auto_create_accounts && password_hash.is_empty() {
        let message = "a new account needs a password";
        return Err(failed(StatusCode::BAD_REQUEST, "noPassword", message));
    }

    let logged_in = match accounts::log_in(&database, name, &password_hash, &server.config) {
        Ok(logged_in) => logged_in,
        Err(refused) => return Err(sign_in_refused(refused)),
    };

    let account = logged_in.account;

    let key = match sign_ins::create(&database, account.id) {
        Ok(key) => key,
        Err(reason) => return Err(server_error(&reason)),
    };

    if logged_in.created {
        println!("Launcher: created the account {}", account.name);
    } else {
        println!("Launcher: signed in to {}", account.name);
    }

    Ok(json!({ "account": account.name, "key": key }))
}

fn bad_password_hash() -> Failed {
    let message = "the password hash isn't valid";
    failed(StatusCode::BAD_REQUEST, "badPasswordHash", message)
}

fn sign_in_refused(refused: Refused) -> Failed {
    match refused {
        Refused::WrongPassword(name) => {
            println!("Launcher: wrong password for {name}");

            let message = "wrong password";
            failed(StatusCode::UNAUTHORIZED, "wrongPassword", message)
        }
        Refused::UnknownAccount(name) => {
            let message = format!(
                "the account {name} doesn't exist, and this server doesn't allow new accounts"
            );

            failed(StatusCode::FORBIDDEN, "noNewAccounts", &message)
        }
        Refused::BadCode => server_error("a login code was used to sign in"),
        Refused::Database(error) => server_error(&error.to_string()),
    }
}

/// The account's characters, with what the launcher shows about each. `inGame` is the ID of the
/// one being played.
fn characters(asked: &Asked, server: &Server) -> Result<Value, Failed> {
    let (account, characters) = signed_in(asked, server)?;
    let mut list = Vec::new();

    for character in &characters {
        list.push(json!({
            "id": character.id,
            "name": character.name,
            "ship": ship_name(character, server),
            "station": station_name(character, server),
        }));
    }

    let online = server.players.find(account.id);
    let logged_in = online.is_some();

    let in_game = match online {
        Some(online) => online.character_id,
        None => None,
    };

    Ok(json!({
        "account": account.name,
        "characters": list,
        "loggedIn": logged_in,
        "inGame": in_game,
    }))
}

/// A code that logs the client in to the account. The client is told which character to select
/// when it's started, so the character is only checked here. Creating one needs a code too, and
/// that request has no character.
fn code(asked: &Asked, server: &Server) -> Result<Value, Failed> {
    let (account, characters) = signed_in(asked, server)?;

    let name = match asked.character_id {
        Some(id) => character_name(&characters, id)?,
        None => &account.name,
    };

    let code = match server.login_codes.create(account.id, Instant::now()) {
        Ok(code) => code,
        Err(reason) => return Err(server_error(&reason)),
    };

    println!("Launcher: gave a login code for {name}");

    Ok(json!({ "code": code }))
}

fn character_name(characters: &[Character], id: i64) -> Result<&str, Failed> {
    for character in characters {
        if character.id == id {
            return Ok(&character.name);
        }
    }

    let message = "the account doesn't have that character";
    Err(failed(StatusCode::NOT_FOUND, "unknownCharacter", message))
}

fn sign_out(asked: &Asked, server: &Server) -> Result<Value, Failed> {
    match sign_ins::remove(&server.lock_database(), &asked.key) {
        Ok(()) => Ok(json!({})),
        Err(error) => Err(server_error(&error.to_string())),
    }
}

/// The account the request's key is for, and its characters.
fn signed_in(asked: &Asked, server: &Server) -> Result<(Account, Vec<Character>), Failed> {
    let database = server.lock_database();

    let account = match sign_ins::account(&database, &asked.key) {
        Ok(Some(account)) => account,
        Ok(None) => {
            let message = "not signed in";
            return Err(failed(StatusCode::UNAUTHORIZED, "notSignedIn", message));
        }
        Err(error) => return Err(server_error(&error.to_string())),
    };

    match saved::for_account(&database, account.id) {
        Ok(characters) => Ok((account, characters)),
        Err(error) => Err(server_error(&error.to_string())),
    }
}

fn ship_name<'a>(character: &Character, server: &'a Server) -> Option<&'a str> {
    let type_id = character.ship_type_id?;
    let ship = server.game_data.types.get(&type_id)?;
    Some(&ship.name)
}

fn station_name<'a>(character: &Character, server: &'a Server) -> Option<&'a str> {
    let station = server.game_data.stations.get(&character.station_id)?;
    Some(&station.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, server};

    /// The hash of a made-up password, as hex.
    const HASH: &str = "0101010101010101010101010101010101010101";

    fn ask(server: &Server, path: &str, asked: Value) -> Result<Value, Failed> {
        let asked: Asked = serde_json::from_value(asked).unwrap();
        handle(path, &asked, server)
    }

    /// The `error` of a request that has to fail.
    fn error(server: &Server, path: &str, asked: Value) -> &'static str {
        match ask(server, path, asked) {
            Ok(answer) => panic!("expected a failure, got {answer}"),
            Err(failed) => failed.error,
        }
    }

    /// Signs in to Scarlet, which every test server has, and gives the key.
    fn scarlets_key(server: &Server) -> String {
        let answer = ask(server, "/launcher/sign-in", json!({ "account": "scarlet" })).unwrap();

        assert_eq!(answer["account"], "Scarlet");
        answer["key"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_launcher_signs_in_and_gets_a_code_for_a_character() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let key = scarlets_key(&server);

        let list = ask(&server, "/launcher/characters", json!({ "key": key })).unwrap();

        let expected = json!([{
            "id": bob,
            "name": "Bob",
            "ship": "Dinghy",
            "station": "Little Bay II - Boat Club",
        }]);

        assert_eq!(list["characters"], expected);

        let asked = json!({ "key": key, "characterId": bob });
        let answer = ask(&server, "/launcher/code", asked).unwrap();
        let code = answer["code"].as_str().unwrap();

        let account = server.login_codes.use_up(code, Instant::now());
        assert_eq!(account, Some(ACCOUNT_ID));
    }

    #[test]
    fn a_launcher_is_told_which_character_is_in_the_game() {
        let server = server();
        let key = scarlets_key(&server);

        let logins = || {
            let list = ask(&server, "/launcher/characters", json!({ "key": key })).unwrap();
            (list["loggedIn"].clone(), list["inGame"].clone())
        };

        assert_eq!(logins(), (json!(false), json!(null)));

        let login = server.players.log_in(ACCOUNT_ID, 1);
        assert_eq!(logins(), (json!(true), json!(null)));

        login.set_character(Some(5));
        assert_eq!(logins(), (json!(true), json!(5)));
    }

    #[test]
    fn an_account_without_characters_gets_a_code_to_create_one() {
        let server = server();
        let key = scarlets_key(&server);

        let answer = ask(&server, "/launcher/code", json!({ "key": key })).unwrap();
        let code = answer["code"].as_str().unwrap();

        let account = server.login_codes.use_up(code, Instant::now());
        assert_eq!(account, Some(ACCOUNT_ID));
    }

    #[test]
    fn a_code_is_only_for_the_accounts_own_characters() {
        let server = server();
        let crimson = accounts::create(&server.lock_database(), "Crimson", b"hash", true).unwrap();
        let ann = create_character(&server.lock_database(), crimson.id, "Ann");

        let asked = json!({ "key": scarlets_key(&server), "characterId": ann });
        assert_eq!(error(&server, "/launcher/code", asked), "unknownCharacter");
    }

    #[test]
    fn nothing_is_given_without_a_key_that_works() {
        let server = server();
        let key = scarlets_key(&server);
        ask(&server, "/launcher/sign-out", json!({ "key": key })).unwrap();

        for key in [key.as_str(), "", "made up"] {
            let asked = json!({ "key": key, "characterId": 1 });

            let list = error(&server, "/launcher/characters", asked.clone());
            assert_eq!(list, "notSignedIn");
            assert_eq!(error(&server, "/launcher/code", asked), "notSignedIn");
        }
    }

    #[test]
    fn the_password_counts_when_the_server_checks_it() {
        let mut server = server();
        server.config.account.check_passwords = true;

        // The first time creates the account
        let right = json!({ "account": "Crimson", "passwordHash": HASH });

        for _ in 0..2 {
            assert!(ask(&server, "/launcher/sign-in", right.clone()).is_ok());
        }

        let wrong = json!({ "account": "Crimson", "passwordHash": HASH.replace('1', "2") });
        assert_eq!(error(&server, "/launcher/sign-in", wrong), "wrongPassword");

        let none = json!({ "account": "Crimson" });
        assert_eq!(error(&server, "/launcher/sign-in", none), "wrongPassword");
    }

    #[test]
    fn a_new_account_is_created_if_the_server_allows_it() {
        let mut server = server();
        let path = "/launcher/sign-in";
        let exists = |server: &Server, name| {
            let found = accounts::find(&server.lock_database(), name).unwrap();
            found.is_some()
        };

        let no_password = json!({ "account": "Crimson" });
        assert_eq!(error(&server, path, no_password), "noPassword");
        assert!(!exists(&server, "Crimson"));

        let crimson = json!({ "account": "Crimson", "passwordHash": HASH });
        ask(&server, path, crimson.clone()).unwrap();
        assert!(exists(&server, "Crimson"));

        server.config.account.auto_create_accounts = false;

        // An account that exists can still be signed in to
        assert!(ask(&server, path, crimson).is_ok());

        for asked in [
            json!({ "account": "Violet", "passwordHash": HASH }),
            json!({ "account": "Violet" }),
        ] {
            assert_eq!(error(&server, path, asked), "noNewAccounts");
        }

        assert!(!exists(&server, "Violet"));
    }

    #[test]
    fn names_and_hashes_have_to_be_valid() {
        let server = server();
        let path = "/launcher/sign-in";

        for name in ["", "  ", "eve-rs-code-1"] {
            assert_eq!(error(&server, path, json!({ "account": name })), "badName");
        }

        for hash in ["zz", "0101"] {
            let asked = json!({ "account": "Scarlet", "passwordHash": hash });
            assert_eq!(error(&server, path, asked), "badPasswordHash");
        }
    }

    #[test]
    fn a_server_says_what_it_is() {
        let server = server();
        let answer = ask(&server, "/launcher/server", json!({})).unwrap();

        let expected = json!({
            "id": "test server",
            "checkPasswords": false,
            "autoCreateAccounts": true,
        });

        assert_eq!(answer, expected);
        assert_eq!(
            error(&server, "/launcher/more", json!({})),
            "unknownRequest"
        );
    }
}
