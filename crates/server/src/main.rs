//! The eve-rs server.

mod accounts;
mod bound;
mod calls;
mod characters;
mod client;
mod clock;
mod connection;
mod database;
mod game_data;
mod game_masters;
mod giving;
mod guests;
mod handshake;
mod items;
mod launcher;
mod packet;
mod password_reset;
mod players;
mod random;
mod services;
mod session;
mod side_servers;
mod signed_function;
mod text;

use std::env;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use config::ServerConfig;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::characters::training::recalculate;
use crate::characters::{ships, skills};
use crate::client::Server;
use crate::connection::Connection;
use crate::guests::Guests;
use crate::launcher::codes::LoginCodes;
use crate::launcher::server_id;
use crate::players::Players;
use crate::side_servers::{flags, gateway, images, proxy, tls};

const USAGE: &str = "Usage: server [--config <folder>] [--data <folder>] [--certificates <folder>]
              [--address <ip>] [--port <number>] [--reset-password <account>]
              [--give-item <character> <item> <quantity>]
              [--make-gm <account>] [--remove-gm <account>]
Settings given here win over config/server.json. The config and data folders are beside the
server unless --config or --data say otherwise. --reset-password asks for a new password and
doesn't start the server. --give-item puts items in the character's hangar and doesn't start the
server either. The item is a name or a type ID, and names with spaces need quotes. --make-gm lets
an account use GM commands, --remove-gm stops it, and neither one starts the server.";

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

    // Opening the database would create it
    let needs_database = arguments.reset_password.is_some()
        || arguments.give_item.is_some()
        || arguments.make_gm.is_some()
        || arguments.remove_gm.is_some();

    if needs_database && !database_file.exists() {
        println!("Couldn't find a database at {}", database_file.display());
        process::exit(1);
    }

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

    if let Some(name) = &arguments.reset_password {
        if let Err(reason) = password_reset::run(&mut database, name) {
            println!("Couldn't reset the password: {reason}");
            process::exit(1);
        }

        if !config.account.check_passwords {
            println!("checkPasswords is off in config/server.json, so any password works");
        }

        return;
    }

    if let Some(gift) = &arguments.give_item {
        let result = match game_data::load(&data_folder) {
            Ok(game_data) => giving::run(&database, &game_data, gift),
            Err(error) => Err(error),
        };

        if let Err(reason) = result {
            println!("Couldn't give the item: {reason}");
            process::exit(1);
        }

        return;
    }

    if let Some(name) = &arguments.make_gm {
        if let Err(reason) = game_masters::add(&database, name) {
            println!("Couldn't make the account a GM: {reason}");
            process::exit(1);
        }

        return;
    }

    if let Some(name) = &arguments.remove_gm {
        if let Err(reason) = game_masters::remove(&database, name) {
            println!("Couldn't remove the GM: {reason}");
            process::exit(1);
        }

        return;
    }

    let id = match server_id::load(&database) {
        Ok(id) => id,
        Err(reason) => {
            println!("Couldn't get the server's ID: {reason}");
            process::exit(1);
        }
    };

    let general = &config.general;
    let gateway_address = SocketAddr::new(general.address, general.gateway_port);

    // Listening on every address includes this computer's own, which the proxy can reach
    let gateway_target = if general.address.is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], general.gateway_port))
    } else {
        gateway_address
    };

    // The proxy starts first, so it can tell the start tool that the server is still starting.
    // Getting the game data can take minutes the first time
    let proxy_address = SocketAddr::new(general.address, general.proxy_port);
    let proxy_setting = "proxyPort in config/server.json";
    let proxy_listener = listen(proxy_address, "the proxy", proxy_setting).await;

    let started = Arc::new(OnceLock::new());
    let proxy_server = proxy::run(
        proxy_listener,
        general.image_port,
        gateway_target,
        started.clone(),
    );

    tokio::spawn(proxy_server);

    let game_data = match game_data::load(&data_folder) {
        Ok(game_data) => game_data,
        Err(error) => {
            println!("Couldn't start: {error}");
            process::exit(1);
        }
    };

    println!(
        "Loaded the game data: {} types, {} solar systems, {} stations",
        game_data.types.len(),
        game_data.solar_systems.len(),
        game_data.stations.len()
    );

    match ships::give_missing(&database, &game_data) {
        Ok(0) => {}
        Ok(count) => println!("Gave a ship to {count} characters that didn't have one"),
        Err(error) => {
            println!("Couldn't give ships to the characters without one: {error}");
            process::exit(1);
        }
    }

    match skills::give_missing(&database, &game_data) {
        Ok(0) => {}
        Ok(count) => println!("Gave starting skills to {count} characters that didn't have any"),
        Err(error) => {
            println!("Couldn't give starting skills to the characters without any: {error}");
            process::exit(1);
        }
    }

    match recalculate::all(&database, &config, clock::unix_seconds(), &game_data) {
        Ok(0) => {}
        Ok(count) => println!("Recalculated {count} skill queues for the new training speed"),
        Err(error) => {
            println!("Couldn't recalculate the skill queues: {error}");
            process::exit(1);
        }
    }

    let server = Arc::new(Server {
        config,
        database: Mutex::new(database),
        game_data,
        first_session_id: first_session_id(),
        id,
        login_codes: LoginCodes::default(),
        players: Players::default(),
        guests: Guests::default(),
    });

    let general = &server.config.general;
    let address = SocketAddr::new(general.address, general.port);
    let setting = "port in config/server.json or with --port";
    let listener = listen(address, "the game", setting).await;

    let image_address = SocketAddr::new(general.address, general.image_port);
    let image_setting = "imagePort in config/server.json";
    let image_listener = listen(image_address, "pictures", image_setting).await;

    tokio::spawn(images::run(image_listener, server.clone()));

    // Without the certificates the client's HTTPS requests fail on this computer, so it's
    // still kept in, just with more errors in its own log
    match https_certificates(&server.config.certificates_in(&config_folder)) {
        Some(acceptor) => {
            let flags_address = SocketAddr::new(general.address, general.feature_flags_port);
            let flags_setting = "featureFlagsPort in config/server.json";
            let flags_listener = listen(flags_address, "feature flags", flags_setting).await;

            let gateway_setting = "gatewayPort in config/server.json";
            let gateway_listener = listen(gateway_address, "the gateway", gateway_setting).await;

            // gRPC only runs over HTTP/2
            let gateway_acceptor = tls::speaking(&acceptor, &["h2"]);

            tokio::spawn(flags::run(flags_listener, acceptor));
            tokio::spawn(gateway::run(
                gateway_listener,
                gateway_acceptor,
                server.clone(),
            ));
        }
        None => println!("The feature flags and gateway servers are off"),
    }

    // Every port is open now. This is the only place it's set, so it can't fail
    let _ = started.set(server.clone());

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
        tokio::spawn(client::run(connection, number, peer, server.clone()));
        number += 1;
    }
}

/// The certificate for the HTTPS side servers, or None after saying why there isn't one.
fn https_certificates(folder: &Path) -> Option<TlsAcceptor> {
    if !folder.join(config::CERTIFICATE_FILE).exists() {
        println!("Couldn't find any certificates in {}.", folder.display());

        println!("Did you set up the client? Patch the client before starting the server.");

        return None;
    }

    match tls::acceptor(folder, &["http/1.1"]) {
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
                println!("Couldn't find where the server is installed: {error}");
                println!("Use {argument} to say where the {name} folder is.");
                process::exit(1);
            }
        },
    }
}

/// Milliseconds since 1970, times 100,000, so 100,000 connections fit before the next
/// millisecond's IDs.
fn first_session_id() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_millis() as i64 * 100_000,
        Err(_) => 0,
    }
}
