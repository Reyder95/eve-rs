//! Starting the game: one client, at its normal login screen or logged in with a code.

use std::net::SocketAddr;
use std::process::Child;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use launch::server::{self, Health};
use launch::{start, window};
use patch::setup;
use tauri::WebviewWindow;

use crate::client::{self, ClientState};
use crate::external;

/// How long the client gets to open its window.
const WINDOW_WAIT: Duration = Duration::from_secs(60);

/// The gap between one look for the window and the next.
const BETWEEN_LOOKS: Duration = Duration::from_millis(500);

/// How long a client is taken to be logging in. Its login code doesn't work after this.
const LOGIN_WAIT: Duration = Duration::from_secs(120);

/// The clients started here.
#[derive(Default)]
pub struct Clients(Mutex<Vec<Started>>);

struct Started {
    client: Child,
    at: Instant,
    /// The server set and account it was started for. None for the normal login screen.
    account: Option<(String, String)>,
}

impl Clients {
    pub fn any_running(&self) -> bool {
        !self.running().is_empty()
    }

    /// Whether a client was started for the account so recently that it may still be logging in.
    pub fn starting(&self, set: &str, account: &str) -> bool {
        for started in self.running().iter() {
            let (its_set, its_account) = match &started.account {
                Some(account) => account,
                None => continue,
            };

            if its_set == set && its_account == account && started.at.elapsed() < LOGIN_WAIT {
                return true;
            }
        }

        false
    }

    /// The clients that haven't closed.
    fn running(&self) -> MutexGuard<'_, Vec<Started>> {
        let mut clients = self.lock();
        clients.retain_mut(|started| !matches!(started.client.try_wait(), Ok(Some(_))));
        clients
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Started>> {
        match self.0.lock() {
            Ok(clients) => clients,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Logs the client in as soon as it opens.
pub struct CodeLogin {
    pub code: String,
    /// None opens the account's character selection.
    pub character: Option<i64>,
    /// What the page calls the server set the account is in.
    pub set: String,
    pub account: String,
}

/// Starts a client and waits for its window to open. `log_in` is called right before it starts,
/// since a login code expires quickly. It gives None for the normal login screen.
pub fn launch(
    clients: &Clients,
    log_in: impl FnOnce() -> Result<Option<CodeLogin>, String>,
) -> Result<(), String> {
    // The client is patched to connect only to the server beside the launcher
    if external::settings()?.enabled {
        return Err("joining an external server isn't implemented".to_string());
    }

    let settings = setup::load_settings(client::config_folder()?)?;
    let address = settings.start.server_address;
    let proxy = SocketAddr::new(address, settings.server.general.proxy_port);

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
        game_port: settings.server.general.port,
        proxy_port: settings.server.general.proxy_port,
    };

    let mut command = start::command(&client.folder, &server)?;
    start::hide_console(&mut command);

    let mut account = None;

    if let Some(login) = log_in()? {
        start::log_in(&mut command, &login.code, login.character);
        account = Some((login.set, login.account));
    }

    let at = Instant::now();
    let mut client = start::start(command)?;
    let result = wait_for_window(&mut client);

    clients.lock().push(Started {
        client,
        at,
        account,
    });

    result
}

/// Minimizing a window that's hidden in the tray would put it back on the taskbar.
pub fn minimize_launcher(window: &WebviewWindow) {
    if let Ok(true) = window.is_visible() {
        let _ = window.minimize();
    }
}

fn wait_for_window(client: &mut Child) -> Result<(), String> {
    let started = Instant::now();

    while started.elapsed() < WINDOW_WAIT {
        thread::sleep(BETWEEN_LOOKS);

        if let Some(code) = start::closed(client)? {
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
    use std::process::{Command, Stdio};

    #[test]
    fn a_client_that_closes_first_is_an_error() {
        let mut client = Command::new("cmd").args(["/c", "exit 3"]).spawn().unwrap();
        let error = wait_for_window(&mut client).unwrap_err();

        assert!(error.contains("exit code 3"), "{error}");

        let clients = Clients::default();
        clients.lock().push(started(client, "Scarlet"));
        assert!(!clients.any_running());
        assert!(!clients.starting("local", "Scarlet"));
    }

    #[test]
    fn an_account_is_starting_until_its_client_closes() {
        let clients = Clients::default();

        // Waits for input that never comes
        let mut command = Command::new("cmd");
        command.args(["/c", "set /p wait="]).stdin(Stdio::piped());

        let client = command.stdout(Stdio::null()).spawn().unwrap();
        clients.lock().push(started(client, "Scarlet"));

        assert!(clients.starting("local", "Scarlet"));
        assert!(!clients.starting("local", "Crimson"));
        assert!(!clients.starting("external:1", "Scarlet"));

        {
            let mut running = clients.lock();
            running[0].client.kill().unwrap();
            running[0].client.wait().unwrap();
        }

        assert!(!clients.starting("local", "Scarlet"));
    }

    fn started(client: Child, account: &str) -> Started {
        Started {
            client,
            at: Instant::now(),
            account: Some(("local".to_string(), account.to_string())),
        }
    }
}
