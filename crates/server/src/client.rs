//! One client, from the moment it connects until it leaves: the handshake, then its calls.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use config::ServerConfig;
use static_data::StaticData;
use wire::PyValue;

use crate::accounts::{self, LoggedIn, Refused};
use crate::calls::Client;
use crate::clock;
use crate::connection::Connection;
use crate::handshake::{self, Handshake, Outcome, Session};
use crate::launcher::codes::{self, LoginCodes};
use crate::services::Caller;
use crate::text;

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

/// Shown on the login screen. Stays 0 until players can log in.
const PLAYERS_ONLINE: i64 = 0;

/// CCP's client IDs count connections in steps of this, plus the node ID.
const CLIENT_ID_STEP: i64 = 10_000_000_000;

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

    let mut client = Client::new(number, session, caller);

    loop {
        let value = match receive(&mut connection, number).await {
            Some(value) => value,
            None => return,
        };

        for message in &client.answer(&value, &server) {
            if !send(&mut connection, number, message).await {
                return;
            }
        }
    }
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
    if !send(connection, number, &handshake::version(PLAYERS_ONLINE)).await {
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
                    if !send(connection, number, reply).await {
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
                    };

                    let caller = Caller {
                        account_id: account.id,
                        account_name: account.name,
                        created: clock::from_unix_seconds(account.created_at),
                        omega: account.omega,
                        character: None,
                    };

                    accepted = Some((session.clone(), caller));

                    handshake.accept(session, PLAYERS_ONLINE, server.config.image_port)
                }
                Err(refused) => {
                    println!("Connection {number} rejected: {refused}");

                    if let Some(code) = refused.code() {
                        for reply in &handshake::refuse(code) {
                            if !send(connection, number, reply).await {
                                return None;
                            }
                        }
                    }

                    return None;
                }
            },
        };

        for reply in &replies {
            if !send(connection, number, reply).await {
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
async fn send(connection: &mut Connection, number: usize, value: &PyValue) -> bool {
    match connection.send(value).await {
        Ok(()) => {
            println!("Connection {number} replied: {}", shown(value));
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
    use crate::services::tests::{ACCOUNT_ID, server};

    #[test]
    fn a_login_code_logs_in_without_the_password() {
        let mut server = server();
        server.config.check_passwords = true;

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
