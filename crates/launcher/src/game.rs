//! Starting the game: one client, at its normal login screen.

use std::net::SocketAddr;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use launch::server::{self, Health};
use launch::{start, window};
use patch::setup;

use crate::client::{self, ClientState};
use crate::external;

/// How long the client gets to open its window.
const WINDOW_WAIT: Duration = Duration::from_secs(60);

/// The gap between one look for the window and the next.
const BETWEEN_LOOKS: Duration = Duration::from_millis(500);

/// Starts a client and waits for its window to open.
pub fn launch() -> Result<(), String> {
    // The client is patched to connect only to the server beside the launcher
    if external::settings()?.enabled {
        return Err("joining an external server isn't implemented".to_string());
    }

    let settings = setup::load_settings(client::config_folder()?)?;
    let address = settings.start.server_address;
    let proxy = SocketAddr::new(address, settings.server.proxy_port);

    match server::health(proxy) {
        Health::Up => {}
        Health::Starting => return Err("the server is still starting".to_string()),
        Health::NoAnswer => return Err("the server isn't running".to_string()),
    }

    // Checked again right before starting, since a client without its firewall rules could
    // connect to CCP's servers
    let client = client::status()?;

    if client.state != ClientState::Patched {
        return Err(client.message);
    }

    let server = start::Server {
        address,
        game_port: settings.server.port,
        proxy_port: settings.server.proxy_port,
    };

    let mut command = start::command(&client.folder, &server)?;
    start::hide_console(&mut command);
    wait_for_window(start::start(command)?)
}

fn wait_for_window(mut client: Child) -> Result<(), String> {
    let started = Instant::now();

    while started.elapsed() < WINDOW_WAIT {
        thread::sleep(BETWEEN_LOOKS);

        if let Some(code) = start::closed(&mut client)? {
            return Err(format!(
                "the client closed before its window opened (exit code {code})"
            ));
        }

        if !window::with_windows(&[client.id()])?.is_empty() {
            return Ok(());
        }
    }

    let seconds = WINDOW_WAIT.as_secs();
    Err(format!(
        "the client didn't open a window within {seconds} seconds. It may still be loading"
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn a_client_that_closes_first_is_an_error() {
        let client = Command::new("cmd").args(["/c", "exit 3"]).spawn().unwrap();
        let error = wait_for_window(client).unwrap_err();

        assert!(error.contains("exit code 3"), "{error}");
    }
}
