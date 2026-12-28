//! Starts the client for this server, once it's sure the client can't reach anywhere else.

use std::env;
use std::net::SocketAddr;
use std::process;
use std::thread;
use std::time::Duration;

use config::{ServerConfig, StartConfig};
use launch::start::Server;
use launch::{client, firewall, server, start};

const USAGE: &str = "Usage: start [--clients <number>] [--wait]
Checks the client, waits for the server, then starts the client and closes.
--clients starts that many clients, one after another. The default is 1.
--wait keeps this window open until every client closes, and shows their exit codes.";

/// How long to wait for the server to be up, so it can be started at the same time.
const SERVER_WAIT: Duration = Duration::from_secs(30);

/// Where each client's output goes, beside the exe.
const LOGS_FOLDER: &str = "logs";

/// The gap between starting one client and the next, so they don't all load at once.
const BETWEEN_CLIENTS: Duration = Duration::from_secs(2);

/// What was asked for when the tool started.
struct Options {
    clients: u32,
    wait: bool,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    let options = match parse_options(&args) {
        Ok(options) => options,
        Err(reason) => {
            println!("{reason}");
            println!("{USAGE}");
            process::exit(1);
        }
    };

    if let Err(reason) = start_clients(&options) {
        println!();
        println!("The client wasn't started: {reason}");
        process::exit(1);
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        clients: 1,
        wait: false,
    };

    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--wait" => options.wait = true,
            "--clients" => {
                index += 1;

                let value = match args.get(index) {
                    Some(value) => value,
                    None => return Err("--clients needs a number after it".to_string()),
                };

                options.clients = match value.parse() {
                    Ok(0) => return Err("--clients needs at least 1".to_string()),
                    Ok(clients) => clients,
                    Err(_) => return Err(format!("--clients {value} isn't a number")),
                };
            }
            other => return Err(format!("{other} isn't an option the start tool knows")),
        }

        index += 1;
    }

    Ok(options)
}

fn start_clients(options: &Options) -> Result<(), String> {
    let config_folder = match config::beside_exe(config::CONFIG_FOLDER) {
        Ok(folder) => folder,
        Err(error) => return Err(format!("couldn't find the config folder: {error}")),
    };

    let start_config: StartConfig = match config::load(&config::start_file(&config_folder)) {
        Ok(config) => config,
        Err(error) => return Err(error.to_string()),
    };

    let server_config: ServerConfig = match config::load(&config::server_file(&config_folder)) {
        Ok(config) => config,
        Err(error) => return Err(error.to_string()),
    };

    if server_config.certificates_folder.as_os_str().is_empty() {
        let reason = "certificatesFolder isn't set in config/server.json, so the server's \
                      feature flags and gateway are off. Set it, then start the server again";

        return Err(reason.to_string());
    }

    let client_folder = start_config.client_folder;
    let address = start_config.server_address;

    println!("Checking the client in {}", client_folder.display());
    client::check(&client_folder, address)?;
    println!("  start.ini names {address} and uses Placebo");

    firewall::check(&client_folder)?;
    println!("  Windows Firewall stops it reaching outside this computer");

    let proxy = SocketAddr::new(address, server_config.proxy_port);
    println!("Waiting for the server at {proxy}");
    server::wait_until_up(proxy, SERVER_WAIT)?;
    println!("  The server is up");

    let server = Server {
        address,
        game_port: server_config.port,
        proxy_port: server_config.proxy_port,
    };

    let logs_folder = match config::beside_exe(LOGS_FOLDER) {
        Ok(folder) => folder,
        Err(error) => return Err(format!("couldn't find the logs folder: {error}")),
    };

    let mut children = Vec::new();

    for number in 1..=options.clients {
        if number > 1 {
            thread::sleep(BETWEEN_CLIENTS);
        }

        let mut command = start::command(&client_folder, &server)?;

        // With --wait the client's console is kept, to watch what it prints
        if !options.wait {
            let log = logs_folder.join(format!("client-{number}.log"));
            start::hide_console(&mut command, &log)?;
        }

        let child = start::start(command)?;
        println!("Client {number} of {} is starting", options.clients);
        children.push((number, child));
    }

    if options.wait {
        println!("Waiting for them to close");

        for (number, child) in children {
            let code = start::wait(child)?;
            println!("Client {number} closed with exit code {code}");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Options, String> {
        let mut strings = Vec::new();

        for arg in args {
            strings.push(arg.to_string());
        }

        parse_options(&strings)
    }

    #[test]
    fn one_client_and_no_waiting_by_default() {
        let options = parsed(&[]).unwrap();
        assert_eq!(options.clients, 1);
        assert!(!options.wait);
    }

    #[test]
    fn the_options_go_in_any_order() {
        let options = parsed(&["--wait", "--clients", "3"]).unwrap();
        assert_eq!(options.clients, 3);
        assert!(options.wait);

        let options = parsed(&["--clients", "2", "--wait"]).unwrap();
        assert_eq!(options.clients, 2);
        assert!(options.wait);
    }

    #[test]
    fn bad_options_say_what_is_wrong() {
        let bad = [
            (vec!["--clients"], "--clients needs a number after it"),
            (vec!["--clients", "lots"], "--clients lots isn't a number"),
            (vec!["--clients", "0"], "--clients needs at least 1"),
            (vec!["-f"], "-f isn't an option the start tool knows"),
        ];

        for (args, expected) in bad {
            match parsed(&args) {
                Ok(_) => panic!("{args:?} was accepted"),
                Err(reason) => assert_eq!(reason, expected),
            }
        }
    }
}
