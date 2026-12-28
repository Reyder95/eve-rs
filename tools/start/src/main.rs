//! Starts the client for this server, once it's sure the client can't reach anywhere else.

use std::env;
use std::net::SocketAddr;
use std::process::{self, Child};
use std::thread;
use std::time::{Duration, Instant};

use config::{ServerConfig, StartConfig};
use launch::start::Server;
use launch::{client, firewall, server, start, window};

const USAGE: &str = "Usage: start [--clients <number>] [--wait]
Checks the client, waits for the server, then starts the client and closes once its window is up.
--clients starts that many clients at once. The default is 1.
--wait keeps this window open until every client closes, and shows their exit codes.";

/// How long to wait for the server to be up, so it can be started at the same time.
const SERVER_WAIT: Duration = Duration::from_secs(30);

/// How long the clients get to open their windows.
const WINDOW_WAIT: Duration = Duration::from_secs(60);

/// The gap between one look for windows and the next.
const BETWEEN_LOOKS: Duration = Duration::from_millis(500);

/// A client that was started, and which one it was.
struct Started {
    number: u32,
    child: Child,
}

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

    let clients = match start_clients(&options) {
        Ok(clients) => clients,
        Err(reason) => {
            println!();
            println!("The client wasn't started: {reason}");
            process::exit(1);
        }
    };

    let result = if options.wait {
        wait_until_closed(clients)
    } else {
        wait_for_windows(clients, options.clients)
    };

    if let Err(reason) = result {
        println!();
        println!("{reason}");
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

fn start_clients(options: &Options) -> Result<Vec<Started>, String> {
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

    let certificates = server_config.certificates_in(&config_folder);

    if !certificates.join(config::CERTIFICATE_FILE).exists() {
        return Err(format!(
            "there are no certificates in {}, so the server's feature flags and gateway are off. \
             Set certificatesFolder in config/server.json, then start the server again",
            certificates.display()
        ));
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

    println!("Launching clients...");

    let mut clients = Vec::new();

    for number in 1..=options.clients {
        let mut command = start::command(&client_folder, &server)?;

        // With --wait the client's console is kept, to watch what it prints
        if !options.wait {
            start::hide_console(&mut command);
        }

        let child = start::start(command)?;
        clients.push(Started { number, child });
    }

    Ok(clients)
}

fn wait_until_closed(clients: Vec<Started>) -> Result<(), String> {
    println!("Waiting for them to close");

    for client in clients {
        let code = start::wait(client.child)?;
        println!("Client {} closed with exit code {code}", client.number);
    }

    Ok(())
}

/// Says when each client's window opens. It's an error if any closed first or took too long, but
/// the rest are still waited for.
fn wait_for_windows(clients: Vec<Started>, total: u32) -> Result<(), String> {
    let started = Instant::now();
    let mut loading = clients;
    let mut problems = Vec::new();

    while !loading.is_empty() {
        thread::sleep(BETWEEN_LOOKS);

        let mut process_ids = Vec::new();

        for client in &loading {
            process_ids.push(client.child.id());
        }

        let open = window::with_windows(&process_ids)?;
        let out_of_time = started.elapsed() > WINDOW_WAIT;
        let mut still_loading = Vec::new();

        for mut client in loading {
            let number = client.number;

            if open.contains(&client.child.id()) {
                println!("  Client {number} of {total} is open");
                continue;
            }

            if let Some(code) = start::closed(&mut client.child)? {
                problems.push(format!(
                    "Client {number} closed before its window opened (exit code {code})"
                ));
                continue;
            }

            if out_of_time {
                let seconds = WINDOW_WAIT.as_secs();
                problems.push(format!(
                    "Client {number} has no window after {seconds} seconds. It may still open"
                ));
                continue;
            }

            still_loading.push(client);
        }

        loading = still_loading;
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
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

    #[cfg(windows)]
    #[test]
    fn a_client_that_closes_early_is_reported() {
        let child = process::Command::new("cmd")
            .args(["/c", "exit 3"])
            .spawn()
            .unwrap();

        let clients = vec![Started { number: 2, child }];

        let expected = "Client 2 closed before its window opened (exit code 3)";
        assert_eq!(wait_for_windows(clients, 3), Err(expected.to_string()));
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
