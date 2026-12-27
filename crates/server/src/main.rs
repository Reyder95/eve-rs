//! The eve-rs server.

mod config;
mod connection;
mod handshake;
mod text;

use std::env;
use std::io;
use std::net::SocketAddr;
use std::process;

use tokio::net::TcpListener;
use wire::PyValue;

use crate::config::ServerConfig;
use crate::connection::Connection;
use crate::handshake::{Handshake, Outcome};

const USAGE: &str = "Usage: server [--config <folder>] [--address <ip>] [--port <number>]
Settings given here win over config/server.json. The config folder is beside the server
unless --config says otherwise.";

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

/// Shown on the login screen. Stays 0 until players can log in.
const PLAYERS_ONLINE: i64 = 0;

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

    let folder = match &arguments.config_folder {
        Some(folder) => folder.clone(),
        None => match config::default_folder() {
            Ok(folder) => folder,
            Err(error) => {
                println!("Couldn't work out where the server is installed: {error}");
                println!("Use --config to say where the config folder is.");
                process::exit(1);
            }
        },
    };

    let mut config: ServerConfig = match config::load(&config::server_file(&folder)) {
        Ok(config) => config,
        Err(error) => {
            println!("{error}");
            process::exit(1);
        }
    };

    arguments.apply(&mut config);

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
        tokio::spawn(handle_connection(connection, number));
        number += 1;
    }
}

/// Returning from here drops the connection, which closes it.
async fn handle_connection(mut connection: Connection, number: usize) {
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

        println!("Connection {number} received: {}", shown(&value));

        let replies = match handshake.handle(&value, PLAYERS_ONLINE) {
            Outcome::Reply(replies) => replies,
            Outcome::Reject(reason) => {
                println!("Connection {number} rejected: {reason}");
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
