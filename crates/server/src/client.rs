//! One client, from the moment it connects until it leaves: the handshake, then its calls.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use config::ServerConfig;
use static_data::StaticData;
use wire::PyValue;

use crate::accounts::{self, LoggedIn, Refused};
use crate::calls::{Client, Event};
use crate::chat::Chat;
use crate::clock;
use crate::connection::Connection;
use crate::guests::Guests;
use crate::handshake::{self, Handshake, Outcome, Session};
use crate::launcher::codes::{self, LoginCodes};
use crate::players::{Login, Players};
use crate::presence::Presence;
use crate::services::Caller;
use crate::text;

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

/// Shown on the login screen. Stays 0 until players can log in.
const PLAYERS_ONLINE: i64 = 0;

/// CCP's client IDs count connections in steps of this, plus the node ID.
const CLIENT_ID_STEP: i64 = 10_000_000_000;

/// The client's code for a connection the server closed. It has no code for an account that
/// logged in again.
const DISCONNECTED: &str = "CLIENTDISCONNECTED";

/// What every connection shares.
pub struct Server {
    pub config: ServerConfig,
    pub database: Mutex<rusqlite::Connection>,
    pub game_data: StaticData,
    /// Connection N gets session ID this + N. It comes from the time the server started, so a
    /// restarted server doesn't hand out the same IDs again.
    pub first_session_id: i64,
    /// What launchers recognise this server by.
    pub id: String,
    pub login_codes: LoginCodes,
    pub players: Players,
    pub guests: Guests,
    pub presence: Presence,
    pub chat: Chat,
}

impl Server {
    /// Only one connection can use the database at a time, and the others wait for it. So it's
    /// only held for quick things.
    pub fn lock_database(&self) -> MutexGuard<'_, rusqlite::Connection> {
        // A poisoned lock means a connection panicked while using the database. SQLite rolls
        // back whatever it was doing, so the database itself is still fine to use
        match self.database.lock() {
            Ok(database) => database,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// What a logged-in client's connection wakes up for.
enum Received {
    Message(PyValue),
    TrainingEnded,
    Event(Event),
}

/// Returning from here drops the connection, which closes it.
pub async fn run(mut connection: Connection, number: usize, peer: SocketAddr, server: Arc<Server>) {
    let (session, caller) = match run_handshake(&mut connection, number, peer, &server).await {
        Some(logged_in) => logged_in,
        None => return,
    };

    println!(
        "Connection {number} is logged in as {}",
        caller.account_name
    );

    let login = server.players.log_in(caller.account_id, number);
    let mut client = Client::new(number, session, caller);

    play(connection, number, &mut client, &login, &server).await;
    client.leave_game(&server);
}

/// Answers the client until it leaves or its account logs in again.
async fn play(
    mut connection: Connection,
    number: usize,
    client: &mut Client,
    login: &Login<'_>,
    server: &Server,
) {
    loop {
        let received = tokio::select! {
            biased;

            () = login.replaced() => {
                println!("Connection {number} disconnected: its account logged in again");

                let closed = handshake::transport_closed(DISCONNECTED);
                send(&mut connection, number, &closed, server).await;
                return;
            }
            () = wait_until(client.training_ends()) => Received::TrainingEnded,
            event = client.next_event() => Received::Event(event),
            received = receive(&mut connection, number) => match received {
                Some(value) => Received::Message(value),
                None => return,
            },
        };

        let messages = match received {
            Received::Message(value) => client.answer(&value, server),
            Received::TrainingEnded => client.finish_training(server),
            Received::Event(event) => client.tell_event(&event),
        };

        login.set_character(client.character_id());

        for message in &messages {
            if !send(&mut connection, number, message, server).await {
                return;
            }
        }
    }
}

/// Waits for a time in seconds since 1970, or forever without one.
async fn wait_until(time: Option<i64>) {
    let time = match time {
        Some(time) => time,
        None => return std::future::pending().await,
    };

    let left = (time - clock::unix_seconds()).max(0);
    tokio::time::sleep(Duration::from_secs(left as u64)).await;
}

/// Runs the handshake, and says who the account is once the client is logged in.
async fn run_handshake(
    connection: &mut Connection,
    number: usize,
    peer: SocketAddr,
    server: &Server,
) -> Option<(Session, Caller)> {
    let mut handshake = Handshake::new();
    let mut accepted = None;

    // The server speaks first
    let version = handshake::version(PLAYERS_ONLINE);

    if !send(connection, number, &version, server).await {
        return None;
    }

    loop {
        let value = match receive(connection, number).await {
            Some(value) => value,
            None => return None,
        };

        let outcome = handshake.handle(&value, PLAYERS_ONLINE);

        // The login holds the password hash or a login code, so it stays out of the log
        match &outcome {
            Outcome::LogIn { name, .. } => {
                if codes::is_code(name) {
                    println!("Connection {number} received a login code");
                } else {
                    println!("Connection {number} received a login for {name}");
                }
            }
            _ => println!("Connection {number} received: {}", shown(&value)),
        }

        let replies = match outcome {
            Outcome::Reply(replies) => replies,
            Outcome::Reject(reason) => {
                println!("Connection {number} rejected: {reason}");
                return None;
            }
            Outcome::LoggedIn(replies) => {
                for reply in &replies {
                    if !send(connection, number, reply, server).await {
                        return None;
                    }
                }

                return accepted;
            }
            Outcome::LogIn {
                name,
                password_hash,
            } => match log_in(server, &name, &password_hash) {
                Ok(logged_in) => {
                    let account = logged_in.account;

                    if logged_in.created {
                        println!(
                            "Connection {number} is {} (new account {})",
                            account.name, account.id
                        );
                    } else {
                        println!(
                            "Connection {number} is {} (account {})",
                            account.name, account.id
                        );
                    }

                    let session = Session {
                        user_id: account.id,
                        client_id: (number as i64 + 1) * CLIENT_ID_STEP + handshake::NODE_ID,
                        session_id: server.first_session_id + number as i64,
                        address: peer.ip().to_string(),
                        gm: account.gm,
                    };

                    let caller = Caller {
                        account_id: account.id,
                        account_name: account.name,
                        created: clock::from_unix_seconds(account.created_at),
                        omega: account.omega,
                        gm: account.gm,
                        character: None,
                    };

                    accepted = Some((session.clone(), caller));

                    handshake.accept(session, PLAYERS_ONLINE, server.config.general.image_port)
                }
                Err(refused) => {
                    println!("Connection {number} rejected: {refused}");

                    if let Some(code) = refused.code() {
                        for reply in &handshake::refuse(code) {
                            if !send(connection, number, reply, server).await {
                                return None;
                            }
                        }
                    }

                    return None;
                }
            },
        };

        for reply in &replies {
            if !send(connection, number, reply, server).await {
                return None;
            }
        }
    }
}

/// Checks the login against the database, or against the login codes if the name is one.
fn log_in(server: &Server, name: &str, password_hash: &[u8]) -> Result<LoggedIn, Refused> {
    if codes::is_code(name) {
        return log_in_with_code(server, name);
    }

    let database = server.lock_database();
    accounts::log_in(&database, name, password_hash, &server.config)
}

/// A launcher got the code for an account it's signed in to, so there's no password to check.
fn log_in_with_code(server: &Server, code: &str) -> Result<LoggedIn, Refused> {
    let account_id = match server.login_codes.use_up(code, Instant::now()) {
        Some(account_id) => account_id,
        None => return Err(Refused::BadCode),
    };

    match accounts::find_by_id(&server.lock_database(), account_id) {
        Ok(Some(account)) => Ok(LoggedIn {
            account,
            created: false,
        }),
        Ok(None) => Err(Refused::BadCode),
        Err(error) => Err(Refused::Database(error)),
    }
}

/// Waits for the next message and decodes it. None means the connection is over, and why has
/// been logged.
async fn receive(connection: &mut Connection, number: usize) -> Option<PyValue> {
    let message = match connection.next_message().await {
        Ok(Some(message)) => message,
        Ok(None) => {
            println!("Connection {number} closed");
            return None;
        }
        Err(error) => {
            println!("Connection {number} dropped: {error}");
            return None;
        }
    };

    match wire::decode(&message) {
        Ok(value) => Some(value),
        Err(error) => {
            println!(
                "Connection {number} rejected: its message couldn't be decoded ({error:?}), \
                 {} bytes starting {}",
                message.len(),
                text::hex_start(&message)
            );

            None
        }
    }
}

/// Sends one value, and says whether the connection is still there.
async fn send(
    connection: &mut Connection,
    number: usize,
    value: &PyValue,
    server: &Server,
) -> bool {
    match connection.send(value).await {
        Ok(()) => {
            if server.config.general.log_replies {
                println!("Connection {number} replied: {}", shown(value));
            }

            true
        }
        Err(error) => {
            println!("Connection {number} dropped: {error}");
            false
        }
    }
}

/// The value for the log, cut short if it's long.
pub fn shown(value: &PyValue) -> String {
    text::shorten(&value.to_string(), LOGGED_CHARACTERS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use crate::packet::tests::call_to_service;
    use crate::services::tests::{ACCOUNT_ID, caller, create_character, server};
    use crate::session::tests::session;

    #[tokio::test]
    async fn logging_in_again_disconnects_the_client_that_was_playing() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut socket = TcpStream::connect(address).await.unwrap();
        let (accepted, _) = listener.accept().await.unwrap();
        let connection = Connection::new(accepted).unwrap();

        let login = server.players.log_in(ACCOUNT_ID, 1);
        let mut client = Client::new(1, session(), caller());
        let playing = play(connection, 1, &mut client, &login, &server);

        let log_in_again = async {
            let args = vec![
                PyValue::PyInteger(bob),
                PyValue::PyNone,
                PyValue::PyBool(false),
            ];

            let select = call_to_service("charUnboundMgr", "SelectCharacterID", args);
            let message = wire::frame(&wire::encode(&select)).unwrap();
            socket.write_all(&message).await.unwrap();

            // The replies arrive once the character is in the game
            socket.readable().await.unwrap();
            let online = server.players.find(ACCOUNT_ID).unwrap();
            assert_eq!(online.character_id, Some(bob));

            server.players.log_in(ACCOUNT_ID, 2)
        };

        let ((), second) = tokio::join!(playing, log_in_again);

        let mut received = Vec::new();
        socket.read_to_end(&mut received).await.unwrap();

        let closed = handshake::transport_closed(DISCONNECTED);
        assert!(received.ends_with(&wire::frame(&wire::encode(&closed)).unwrap()));

        // The new login stays after the old one ends
        drop(login);
        assert!(server.players.find(ACCOUNT_ID).is_some());

        drop(second);
        assert!(server.players.find(ACCOUNT_ID).is_none());
    }

    #[test]
    fn a_login_code_logs_in_without_the_password() {
        let mut server = server();
        server.config.account.check_passwords = true;

        let code = server.login_codes.create(ACCOUNT_ID, Instant::now());
        let code = code.unwrap();

        // The client can log in twice in a row
        for _ in 0..2 {
            let logged_in = log_in(&server, &code, b"anything").unwrap();
            assert_eq!(logged_in.account.name, "Scarlet");
        }

        let unknown = format!("{code}0");

        match log_in(&server, &unknown, b"anything") {
            Err(Refused::BadCode) => {}
            other => panic!("expected an unknown code to be refused, got {other:?}"),
        }

        // It isn't taken for the name of a new account
        let database = server.lock_database();
        assert_eq!(accounts::find(&database, &unknown).unwrap(), None);
    }
}
