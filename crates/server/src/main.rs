//! The eve-rs server.

mod config;
mod connection;

use std::env;
use std::io;
use std::net::SocketAddr;
use std::process;

use tokio::net::TcpListener;

use crate::config::ServerConfig;
use crate::connection::Connection;

const USAGE: &str = "Usage: server [--address <ip>] [--port <number>]
Settings given here win over config/server.json.";

/// How much of a decoded message goes in the log.
const LOGGED_CHARACTERS: usize = 300;

#[tokio::main]
async fn main() {
    let mut config: ServerConfig = match config::load(&config::server_file()) {
        Ok(config) => config,
        Err(error) => {
            println!("{error}");
            process::exit(1);
        }
    };

    let args: Vec<String> = env::args().skip(1).collect();

    if let Err(error) = config::apply_arguments(&mut config, &args) {
        println!("{error}");
        println!("{USAGE}");
        process::exit(1);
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

async fn handle_connection(mut connection: Connection, number: usize) {
    loop {
        match connection.next_message().await {
            Ok(Some(message)) => log_message(number, &message),
            Ok(None) => {
                println!("Connection {number} closed");
                return;
            }
            Err(error) => {
                println!("Connection {number} dropped: {error}");
                return;
            }
        }
    }
}

fn log_message(number: usize, message: &[u8]) {
    let text = match wire::decode(message) {
        Ok(value) => value.to_string(),
        Err(error) => format!("can't decode, {error:?}"),
    };

    println!(
        "Connection {number} sent {} bytes: {}",
        message.len(),
        shorten(&text)
    );
}

fn shorten(text: &str) -> String {
    let length = text.chars().count();

    if length <= LOGGED_CHARACTERS {
        return text.to_string();
    }

    let mut start = String::new();

    for character in text.chars().take(LOGGED_CHARACTERS) {
        start.push(character);
    }

    format!(
        "{start}... ({} more characters)",
        length - LOGGED_CHARACTERS
    )
}
