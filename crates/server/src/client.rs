//! One client, from the moment it connects until it leaves: the handshake, then its calls.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};

use config::ServerConfig;
use static_data::StaticData;
use wire::PyValue;

use crate::accounts::{self, LoggedIn, Refused};
use crate::clock;
use crate::connection::Connection;
use crate::handshake::{self, Handshake, Outcome, Session};
use crate::packet::{self, Packet};
use crate::services::{self, Answer, Caller};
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
    let caller = match run_handshake(&mut connection, number, peer, &server).await {
        Some(caller) => caller,
        None => return,
    };

    println!(
        "Connection {number} is logged in as {}",
        caller.account_name
    );

    loop {
        let value = match receive(&mut connection, number).await {
            Some(value) => value,
            None => return,
        };

        let reply = match dispatch(&value, number, &caller, &server) {
            Some(reply) => reply,
            None => continue,
        };

        if !send(&mut connection, number, &reply).await {
            return;
        }
    }
}

/// Runs the handshake, and says who the account is once the client is logged in.
async fn run_handshake(
    connection: &mut Connection,
    number: usize,
    peer: SocketAddr,
    server: &Server,
) -> Option<Caller> {
    let mut handshake = Handshake::new();
    let mut caller = None;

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

        // The login holds the password hash, so it stays out of the log
        match &outcome {
            Outcome::LogIn { name, .. } => {
                println!("Connection {number} received a login for {name}")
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

                return caller;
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

                    caller = Some(Caller {
                        account_id: account.id,
                        account_name: account.name,
                        created: clock::from_unix_seconds(account.created_at),
                        omega: account.omega,
                    });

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

/// Checks the login against the database.
fn log_in(server: &Server, name: &str, password_hash: &[u8]) -> Result<LoggedIn, Refused> {
    let database = server.lock_database();
    accounts::log_in(&database, name, password_hash, &server.config)
}

/// The reply to a packet from a logged-in client. Some packets don't get one.
fn dispatch(message: &PyValue, number: usize, caller: &Caller, server: &Server) -> Option<PyValue> {
    let packet = match packet::read(message) {
        Ok(packet) => packet,
        Err(reason) => {
            println!("Connection {number} UNHANDLED message: {reason}");
            return None;
        }
    };

    match packet.kind {
        packet::CALL_REQUEST => Some(answer_call(&packet, number, caller, server)),
        packet::PING_REQUEST => Some(packet::ping_response(&packet)),
        _ => {
            println!(
                "Connection {number} UNHANDLED {} packet: {}",
                packet.short_name(),
                shown(message)
            );

            None
        }
    }
}

/// Every call gets a response. Answering None to the ones the server can't do yet keeps the
/// client going: an error would stop whatever it was loading.
fn answer_call(packet: &Packet, number: usize, caller: &Caller, server: &Server) -> PyValue {
    let call = match packet::read_call(packet) {
        Ok(call) => call,
        Err(reason) => {
            println!("Connection {number} UNHANDLED call, answered None: {reason}");
            return packet::call_response(packet, PyValue::PyNone);
        }
    };

    match services::call(&call, caller, server) {
        Answer::Result(result) => {
            println!(
                "Connection {number} called {}.{}",
                call.service, call.method
            );

            packet::call_response(packet, result)
        }
        Answer::Refused(reason) => {
            println!(
                "Connection {number} called {}.{}, refused: {reason}",
                call.service, call.method
            );

            packet::error_response(packet, services::user_error(&reason))
        }
        Answer::Unhandled => {
            println!(
                "Connection {number} UNHANDLED {}.{}{}, answered None",
                call.service,
                call.method,
                shown(&call.args)
            );

            packet::call_response(packet, PyValue::PyNone)
        }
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

fn shown(value: &PyValue) -> String {
    text::shorten(&value.to_string(), LOGGED_CHARACTERS)
}
