//! The eve-rs server.

mod accounts;
mod config;
mod connection;
mod database;
mod handshake;
mod text;

use std::env;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::{Arc, Mutex};

use tokio::net::TcpListener;
use wire::PyValue;

use crate::accounts::LoggedIn;
use crate::config::ServerConfig;
use crate::connection::Connection;
use crate::handshake::{Handshake, Outcome};

const USAGE: &str =
    "Usage: server [--config <folder>] [--data <folder>] [--address <ip>] [--port <number>]
Settings given here win over config/server.json. The config and data folders are beside the
server unless --config or --data say otherwise.";

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

/// Shown on the login screen. Stays 0 until players can log in.
const PLAYERS_ONLINE: i64 = 0;

/// What every connection shares.
struct Server {
    config: ServerConfig,
    database: Mutex<rusqlite::Connection>,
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

    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) => {
            if error.kind() == io::ErrorKind::AddrInUse {
                println!("Couldn't listen on {address}: something else is already using it.");

                println!(
                    "Stop the other server, or pick another port in config/server.json or with --port."
                );
            } else {
                println!("Couldn't listen on {address}: {error}");
            }

            process::exit(1);
        }
    };

    println!("Listening on {address}");

    let server = Arc::new(Server {
        config,
        database: Mutex::new(database),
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
        tokio::spawn(handle_connection(connection, number, server.clone()));
        number += 1;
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
async fn handle_connection(mut connection: Connection, number: usize, server: Arc<Server>) {
    let mut handshake = Handshake::new();

    // The server speaks first
    if !send(&mut connection, number, &handshake::version(PLAYERS_ONLINE)).await {
        return;
    }

    loop {
        let message = match connection.next_message().await {
            Ok(Some(message)) => message,
            Ok(None) => {
                println!("Connection {number} closed");
                return;
            }
            Err(error) => {
                println!("Connection {number} dropped: {error}");
                return;
            }
        };

        let value = match wire::decode(&message) {
            Ok(value) => value,
            Err(error) => {
                println!(
                    "Connection {number} rejected: its message couldn't be decoded ({error:?}), \
                     {} bytes starting {}",
                    message.len(),
                    text::hex_start(&message)
                );

                return;
            }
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
                return;
            }
            Outcome::LogIn {
                name,
                password_hash,
            } => {
                match log_in(&server, &name, &password_hash) {
                    Ok(logged_in) => {
                        let id = logged_in.account.id;
                        let name = logged_in.account.name;

                        if logged_in.created {
                            println!("Connection {number} logged in as {name} (new account {id})");
                        } else {
                            println!("Connection {number} logged in as {name} (account {id})");
                        }
                    }
                    Err(reason) => println!("Connection {number} rejected: {reason}"),
                }

                println!(
                    "Connection {number} closed by the server: the rest of the login comes in step 1.4"
                );

                return;
            }
        };

        for reply in &replies {
            if !send(&mut connection, number, reply).await {
                return;
            }
        }
    }
}

/// Checks the login against the database. Only one connection can use the database at a time,
/// and this is quick, so the others wait for it.
fn log_in(server: &Server, name: &str, password_hash: &[u8]) -> Result<LoggedIn, String> {
    let database = match server.database.lock() {
        Ok(database) => database,
        Err(_) => return Err("the database is unusable after an earlier failure".to_string()),
    };

    match accounts::log_in(&database, name, password_hash, &server.config) {
        Ok(logged_in) => Ok(logged_in),
        Err(refused) => Err(refused.to_string()),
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
