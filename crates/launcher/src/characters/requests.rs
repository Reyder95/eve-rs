//! The requests the server answers for the launcher, on its proxy port.

use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::characters::server_sets::Character;

const CONNECT_TIME: Duration = Duration::from_millis(500);
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// The most of an answer that's read, in bytes.
const ANSWER_LIMIT: u64 = 1024 * 1024;

/// The server's word for a key that doesn't work.
const NOT_SIGNED_IN: &str = "notSignedIn";

#[derive(Debug, PartialEq)]
pub enum Failed {
    /// Nothing answered, or the server is still starting.
    NoAnswer,
    /// The server doesn't accept the key anymore.
    NotSignedIn,
    /// The server refused for another reason, which it gave.
    Refused(String),
    /// Something answered, but not the way the server does.
    NotUnderstood,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failed::NoAnswer => write!(f, "no answer from the server"),
            Failed::NotSignedIn => write!(f, "the sign-in has ended. Sign in again"),
            Failed::Refused(message) => write!(f, "{message}"),
            Failed::NotUnderstood => {
                write!(f, "the server doesn't support signing in from the launcher")
            }
        }
    }
}

/// What a server says about itself.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    pub id: String,
    pub check_passwords: bool,
    pub auto_create_accounts: bool,
}

#[derive(Debug, Deserialize)]
pub struct SignedIn {
    /// The name as the account was created with, whatever case was typed.
    pub account: String,
    pub key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterList {
    pub characters: Vec<Character>,
    pub logged_in: bool,
    /// The ID of the character being played.
    pub in_game: Option<i64>,
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

/// The parts of a failed request's answer.
#[derive(Deserialize)]
struct Refusal {
    error: String,
    message: String,
}

pub fn describe(server: SocketAddr) -> Result<Description, Failed> {
    ask(server, "server", &json!({}))
}

/// The server creates the account if it doesn't exist and new ones are allowed. An empty
/// `password_hash` is for servers that don't check passwords or allow new accounts.
pub fn sign_in(server: SocketAddr, account: &str, password_hash: &str) -> Result<SignedIn, Failed> {
    let asked = json!({
        "account": account,
        "passwordHash": password_hash,
    });

    ask(server, "sign-in", &asked)
}

pub fn characters(server: SocketAddr, key: &str) -> Result<CharacterList, Failed> {
    ask(server, "characters", &json!({ "key": key }))
}

/// A one-time login code for the account. `character` is None for creating a character.
pub fn code(server: SocketAddr, key: &str, character: Option<i64>) -> Result<String, Failed> {
    let asked = json!({ "key": key, "characterId": character });
    let answer: Code = ask(server, "code", &asked)?;
    Ok(answer.code)
}

pub fn sign_out(server: SocketAddr, key: &str) -> Result<(), Failed> {
    let _: Value = ask(server, "sign-out", &json!({ "key": key }))?;
    Ok(())
}

fn ask<T: DeserializeOwned>(server: SocketAddr, name: &str, asked: &Value) -> Result<T, Failed> {
    let answer = match send(server, name, &asked.to_string()) {
        Ok(answer) => answer,
        Err(_) => return Err(Failed::NoAnswer),
    };

    read_answer(&answer)
}

fn send(server: SocketAddr, name: &str, body: &str) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(&server, CONNECT_TIME)?;
    stream.set_read_timeout(Some(ANSWER_TIME))?;
    stream.set_write_timeout(Some(ANSWER_TIME))?;

    let length = body.len();
    let request = format!(
        "POST /launcher/{name} HTTP/1.1\r\n\
         Host: {server}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {length}\r\n\
         Connection: close\r\n\r\n{body}"
    );

    stream.write_all(request.as_bytes())?;

    let mut answer = Vec::new();
    stream.take(ANSWER_LIMIT).read_to_end(&mut answer)?;
    Ok(answer)
}

fn read_answer<T: DeserializeOwned>(answer: &[u8]) -> Result<T, Failed> {
    let text = String::from_utf8_lossy(answer);

    let (head, body) = match text.split_once("\r\n\r\n") {
        Some(parts) => parts,
        None => return Err(Failed::NotUnderstood),
    };

    if head.starts_with("HTTP/1.1 200") {
        return match serde_json::from_str(body) {
            Ok(answer) => Ok(answer),
            Err(_) => Err(Failed::NotUnderstood),
        };
    }

    if head.starts_with("HTTP/1.1 503") && body == "starting" {
        return Err(Failed::NoAnswer);
    }

    let refusal: Refusal = match serde_json::from_str(body) {
        Ok(refusal) => refusal,
        Err(_) => return Err(Failed::NotUnderstood),
    };

    if refusal.error == NOT_SIGNED_IN {
        return Err(Failed::NotSignedIn);
    }

    Err(Failed::Refused(refusal.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(answer: &str) -> Failed {
        read_answer::<Value>(answer.as_bytes()).unwrap_err()
    }

    #[test]
    fn a_description_is_read() {
        let answer = "HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\n\
                      {\"id\":\"7e\",\"checkPasswords\":true,\"autoCreateAccounts\":false}";

        let expected = Description {
            id: "7e".to_string(),
            check_passwords: true,
            auto_create_accounts: false,
        };

        assert_eq!(read_answer(answer.as_bytes()), Ok(expected));
    }

    #[test]
    fn failures_are_told_apart() {
        let ended = "HTTP/1.1 401 Unauthorized\r\n\r\n\
                     {\"error\":\"notSignedIn\",\"message\":\"not signed in\"}";
        assert_eq!(failure(ended), Failed::NotSignedIn);

        let wrong = "HTTP/1.1 401 Unauthorized\r\n\r\n\
                     {\"error\":\"wrongPassword\",\"message\":\"wrong password\"}";
        assert_eq!(failure(wrong), Failed::Refused("wrong password".into()));

        let starting = "HTTP/1.1 503 Service Unavailable\r\n\r\nstarting";
        assert_eq!(failure(starting), Failed::NoAnswer);
    }

    #[test]
    fn other_programs_are_not_understood() {
        for answer in [
            "",
            "HTTP/1.1 200 OK\r\n\r\n<html>",
            "HTTP/1.1 404 No\r\n\r\nno",
        ] {
            assert_eq!(failure(answer), Failed::NotUnderstood, "{answer}");
        }
    }
}
