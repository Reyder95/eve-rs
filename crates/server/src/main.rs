//! The eve-rs server.

mod accounts;
mod clock;
mod connection;
mod database;
mod flags;
mod gateway;
mod handshake;
mod images;
mod packet;
mod proxy;
mod services;
mod text;
mod tls;

use std::env;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use config::ServerConfig;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use wire::PyValue;

use crate::accounts::{LoggedIn, Refused};
use crate::connection::Connection;
use crate::handshake::{Handshake, Outcome, Session};
use crate::packet::Packet;
use crate::services::{Answer, Caller};

const USAGE: &str = "Usage: server [--config <folder>] [--data <folder>] [--certificates <folder>]
              [--address <ip>] [--port <number>]
Settings given here win over config/server.json. The config and data folders are beside the
server unless --config or --data say otherwise.";

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

/// Shown on the login screen. Stays 0 until players can log in.
const PLAYERS_ONLINE: i64 = 0;

/// CCP's client IDs count connections in steps of this, plus the node ID.
const CLIENT_ID_STEP: i64 = 10_000_000_000;

/// What every connection shares.
struct Server {
    config: ServerConfig,
    database: Mutex<rusqlite::Connection>,
    /// Connection N gets session ID this + N. It comes from the time the server started, so a
    /// restarted server doesn't hand out the same IDs again.
    first_session_id: i64,
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    let arguments = match config::parse_arguments(&args) {
        Ok(arguments) => arguments,
        Err(error) => {
            println!("{error}");
            println!("{USAGE}");
            process::exit(1);
        }
    };

    let config_folder = choose_folder(&arguments.config_folder, config::CONFIG_FOLDER, "--config");

    let mut config: ServerConfig = match config::load(&config::server_file(&config_folder)) {
        Ok(config) => config,
        Err(error) => {
            println!("{error}");
            process::exit(1);
        }
    };

    arguments.apply(&mut config);

    let data_folder = choose_folder(&arguments.data_folder, config::DATA_FOLDER, "--data");
    let database_file = database::file(&data_folder);

    let mut database = match database::open(&data_folder) {
        Ok(database) => database,
        Err(error) => {
            println!(
                "Couldn't open the database at {}: {error}",
                database_file.display()
            );
            process::exit(1);
        }
    };

    let versions = match database::migrate(&mut database, database::MIGRATIONS) {
        Ok(versions) => versions,
        Err(error) => {
            println!(
                "Couldn't update the database at {}: {error}",
                database_file.display()
            );
            process::exit(1);
        }
    };

    if versions.before == 0 {
        println!("Created the database at {}", database_file.display());
    } else if versions.before < versions.after {
        println!(
            "Updated the database at {} from version {} to {}",
            database_file.display(),
            versions.before,
            versions.after
        );
    }

    let address = SocketAddr::new(config.address, config.port);
    let setting = "port in config/server.json or with --port";
    let listener = listen(address, "the game", setting).await;

    let proxy_address = SocketAddr::new(config.address, config.proxy_port);
    let proxy_setting = "proxyPort in config/server.json";
    let proxy_listener = listen(proxy_address, "the proxy", proxy_setting).await;

    let image_address = SocketAddr::new(config.address, config.image_port);
    let image_setting = "imagePort in config/server.json";
    let image_listener = listen(image_address, "pictures", image_setting).await;

    let gateway_address = SocketAddr::new(config.address, config.gateway_port);

    // Listening on every address includes this computer's own, which the proxy can reach
    let gateway_target = if config.address.is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], config.gateway_port))
    } else {
        gateway_address
    };

    tokio::spawn(images::run(image_listener));

    // Without the certificates the client's HTTPS requests fail on this computer, so it's
    // still kept in, just with more errors in its own log
    match https_certificates(&config) {
        Some(acceptor) => {
            let flags_address = SocketAddr::new(config.address, config.feature_flags_port);
            let flags_setting = "featureFlagsPort in config/server.json";
            let flags_listener = listen(flags_address, "feature flags", flags_setting).await;

            let gateway_setting = "gatewayPort in config/server.json";
            let gateway_listener = listen(gateway_address, "the gateway", gateway_setting).await;

            // gRPC only runs over HTTP/2
            let gateway_acceptor = tls::speaking(&acceptor, &["h2"]);

            tokio::spawn(flags::run(flags_listener, acceptor));
            tokio::spawn(gateway::run(gateway_listener, gateway_acceptor));
        }
        None => println!("The feature flags server and the gateway are off"),
    }

    // Started last: its health check says the server is up, so every port has to be open first
    let proxy_server = proxy::run(proxy_listener, config.image_port, gateway_target);
    tokio::spawn(proxy_server);

    let server = Arc::new(Server {
        config,
        database: Mutex::new(database),
        first_session_id: first_session_id(),
    });

    let mut number = 0;

    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Couldn't accept a connection: {error}");
                continue;
            }
        };

        let connection = match Connection::new(socket) {
            Ok(connection) => connection,
            Err(error) => {
                println!("Couldn't set up the connection from {peer}: {error}");
                continue;
            }
        };

        println!("Connection {number} from {peer}");
        tokio::spawn(handle_connection(connection, number, peer, server.clone()));
        number += 1;
    }
}

/// The certificate for the HTTPS side servers, or None after saying why there isn't one.
fn https_certificates(config: &ServerConfig) -> Option<TlsAcceptor> {
    if config.certificates_folder.as_os_str().is_empty() {
        println!("certificatesFolder isn't set in config/server.json.");

        println!(
            "Set it to the folder of certificates the client was set up to trust, holding \
             gateway-dns-cert.pem and gateway-dns-key.pem"
        );

        return None;
    }

    match tls::acceptor(&config.certificates_folder, &["http/1.1"]) {
        Ok(acceptor) => Some(acceptor),
        Err(error) => {
            println!("Couldn't use the certificates: {error}");
            None
        }
    }
}

/// Stops the server if the port can't be used. `setting` says where to pick another port.
async fn listen(address: SocketAddr, what: &str, setting: &str) -> TcpListener {
    match TcpListener::bind(address).await {
        Ok(listener) => {
            println!("Listening for {what} on {address}");
            listener
        }
        Err(error) => {
            if error.kind() == io::ErrorKind::AddrInUse {
                println!(
                    "Couldn't listen for {what} on {address}: something else is already using it."
                );

                println!("Stop the other server, or pick another {setting}.");
            } else {
                println!("Couldn't listen for {what} on {address}: {error}");
            }

            process::exit(1);
        }
    }
}

/// The folder given when the server started, or the one with that name beside the exe.
fn choose_folder(given: &Option<PathBuf>, name: &str, argument: &str) -> PathBuf {
    match given {
        Some(folder) => folder.clone(),
        None => match config::beside_exe(name) {
            Ok(folder) => folder,
            Err(error) => {
                println!("Couldn't work out where the server is installed: {error}");
                println!("Use {argument} to say where the {name} folder is.");
                process::exit(1);
            }
        },
    }
}

/// Returning from here drops the connection, which closes it.
async fn handle_connection(
    mut connection: Connection,
    number: usize,
    peer: SocketAddr,
    server: Arc<Server>,
) {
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

        let reply = match dispatch(&value, number, &caller) {
            Some(reply) => reply,
            None => continue,
        };

        if !send(&mut connection, number, &reply).await {
            return;
        }
    }
}

/// The reply to a packet from a logged-in client. Some packets don't get one.
fn dispatch(message: &PyValue, number: usize, caller: &Caller) -> Option<PyValue> {
    let packet = match packet::read(message) {
        Ok(packet) => packet,
        Err(reason) => {
            println!("Connection {number} UNHANDLED message: {reason}");
            return None;
        }
    };

    match packet.kind {
        packet::CALL_REQUEST => Some(answer_call(&packet, number, caller)),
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
fn answer_call(packet: &Packet, number: usize, caller: &Caller) -> PyValue {
    let call = match packet::read_call(packet) {
        Ok(call) => call,
        Err(reason) => {
            println!("Connection {number} UNHANDLED call, answered None: {reason}");
            return packet::call_response(packet, PyValue::PyNone);
        }
    };

    match services::call(&call, caller) {
        Answer::Result(result) => {
            println!(
                "Connection {number} called {}.{}",
                call.service, call.method
            );

            packet::call_response(packet, result)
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
                        account_name: account.name,
                        created: clock::from_unix_seconds(account.created_at),
                        omega: !server.config.alpha_clones,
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

/// Checks the login against the database. Only one connection can use the database at a time,
/// and this is quick, so the others wait for it.
fn log_in(server: &Server, name: &str, password_hash: &[u8]) -> Result<LoggedIn, Refused> {
    // A poisoned lock means a connection panicked while using the database. SQLite rolls back
    // whatever it was doing, so the database itself is still fine to use
    let database = match server.database.lock() {
        Ok(database) => database,
        Err(poisoned) => poisoned.into_inner(),
    };

    accounts::log_in(&database, name, password_hash, &server.config)
}

/// Milliseconds since 1970, times 100,000, so 100,000 connections fit before the next
/// millisecond's IDs.
fn first_session_id() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_millis() as i64 * 100_000,
        Err(_) => 0,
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
