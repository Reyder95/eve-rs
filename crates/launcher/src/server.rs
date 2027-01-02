//! The server's state, and starting and stopping it.
//!
//! The state comes from the server's health check, so a server started with Server.bat or in
//! Docker is seen too. This only stops one started here; `force_stop` is for the others.

use std::env::consts::EXE_SUFFIX;
use std::io::{BufRead, BufReader, Read};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use config::ServerConfig;
use launch::server::{self, Health};
use serde::Serialize;

use crate::client;
#[cfg(windows)]
use crate::job;
use crate::usage::{Usage, Watch};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerState {
    Off,
    Starting,
    Running,
    /// Started here, then stopped without being asked to.
    Failed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub state: ServerState,
    pub started_here: bool,
    /// Only known for a server started here.
    pub usage: Option<Usage>,
}

/// The server process started here, if any.
#[derive(Default)]
pub struct Server {
    process: Mutex<Process>,
}

#[derive(Default)]
struct Process {
    child: Option<Child>,
    failed: bool,
    watch: Option<Watch>,
    /// Never read, but the server ends when this is dropped.
    #[cfg(windows)]
    _job: Option<win32job::Job>,
}

impl Server {
    pub fn status(&self) -> Result<ServerStatus, String> {
        let health = server::health(proxy_address()?);
        Ok(self.status_with(health))
    }

    fn status_with(&self, health: Health) -> ServerStatus {
        let mut process = self.lock();
        let started_here = process.is_running();

        let state = match health {
            Health::Up => ServerState::Running,
            Health::Starting => ServerState::Starting,
            // The process runs for a moment before its health check answers
            Health::NoAnswer => {
                if started_here {
                    ServerState::Starting
                } else if process.failed {
                    ServerState::Failed
                } else {
                    ServerState::Off
                }
            }
        };

        ServerStatus {
            state,
            started_here,
            usage: process.usage(),
        }
    }

    /// Starts `command` as the server. `on_line` gets each line it prints.
    pub fn start(
        &self,
        mut command: Command,
        on_line: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let mut process = self.lock();

        if process.is_running() {
            return Err("the server is already running".to_string());
        }

        command.stdin(Stdio::null());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => return Err(format!("couldn't start the server: {error}")),
        };

        #[cfg(windows)]
        match job::end_with_launcher(&child) {
            Ok(job) => process._job = Some(job),
            Err(error) => {
                let _ = child.kill();
                return Err(format!("couldn't tie the server to the launcher: {error}"));
            }
        }

        let on_line = Arc::new(on_line);

        if let Some(output) = child.stdout.take() {
            let on_line = on_line.clone();
            thread::spawn(move || read_lines(output, on_line.as_ref()));
        }

        if let Some(errors) = child.stderr.take() {
            thread::spawn(move || read_lines(errors, on_line.as_ref()));
        }

        process.watch = Some(Watch::start(child.id()));
        process.child = Some(child);
        process.failed = false;
        Ok(())
    }

    /// Stops the server if it was started here.
    pub fn stop(&self) -> Result<(), String> {
        let mut process = self.lock();

        // One that has already stopped can't be killed
        if !process.is_running() {
            return Ok(());
        }

        if let Some(child) = &mut process.child {
            if let Err(error) = child.kill() {
                return Err(format!("couldn't stop the server: {error}"));
            }

            if let Err(error) = child.wait() {
                return Err(format!("couldn't wait for the server to stop: {error}"));
            }
        }

        process.child = None;
        Ok(())
    }

    /// Whether a server started here is running.
    pub fn started_here(&self) -> bool {
        self.lock().is_running()
    }

    fn lock(&self) -> MutexGuard<'_, Process> {
        match self.process.lock() {
            Ok(process) => process,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl Process {
    fn is_running(&mut self) -> bool {
        let child = match &mut self.child {
            Some(child) => child,
            None => return false,
        };

        match child.try_wait() {
            Ok(Some(_)) => {
                self.child = None;
                self.failed = true;
                false
            }
            Ok(None) => true,
            Err(_) => true,
        }
    }

    fn usage(&self) -> Option<Usage> {
        match (&self.child, &self.watch) {
            (Some(_), Some(watch)) => watch.usage(),
            // The last reading can be from just before the server stopped, so it isn't used
            _ => None,
        }
    }
}

/// The command for the server beside the launcher.
pub fn command() -> Result<Command, String> {
    let program = match config::beside_exe(&format!("server{EXE_SUFFIX}")) {
        Ok(program) => program,
        Err(error) => return Err(format!("couldn't find the launcher's folder: {error}")),
    };

    if !program.exists() {
        return Err(format!("couldn't find the server at {}", program.display()));
    }

    let mut command = Command::new(program);

    #[cfg(windows)]
    command.creation_flags(launch::start::CREATE_NO_WINDOW);

    Ok(command)
}

pub fn proxy_address() -> Result<SocketAddr, String> {
    let config_folder = client::config_folder()?;
    let start = client::load_start(&config_folder)?;

    let server: ServerConfig = match config::load(&config::server_file(&config_folder)) {
        Ok(server) => server,
        Err(error) => return Err(error.to_string()),
    };

    let port = server.general.proxy_port;
    Ok(SocketAddr::new(start.server_address, port))
}

/// Reads until the process closes `output`.
fn read_lines(output: impl Read, on_line: &dyn Fn(String)) {
    let mut reader = BufReader::new(output);

    loop {
        let mut line = Vec::new();

        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return,
            Ok(_) => on_line(String::from_utf8_lossy(&line).trim_end().to_string()),
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_server_started_elsewhere_is_seen() {
        let status = Server::default().status_with(Health::Up);

        assert_eq!(status.state, ServerState::Running);
        assert!(!status.started_here);
    }

    #[test]
    fn no_answer_is_off() {
        let status = Server::default().status_with(Health::NoAnswer);
        assert_eq!(status.state, ServerState::Off);
    }

    #[test]
    fn lines_are_read_even_if_they_are_not_all_text() {
        let (sender, receiver) = mpsc::channel();

        read_lines(b"one\r\n\xff two\nthree".as_slice(), &|line| {
            sender.send(line).unwrap();
        });

        drop(sender);
        let lines: Vec<String> = receiver.iter().collect();
        assert_eq!(lines, ["one", "\u{fffd} two", "three"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_server_that_stops_by_itself_has_failed() {
        let server = Server::default();
        let (sender, receiver) = mpsc::channel();

        let mut command = Command::new("cmd");
        command.args(["/c", "echo Couldn't start& exit 1"]);

        server
            .start(command, move |line| sender.send(line).unwrap())
            .unwrap();

        let line = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(line, "Couldn't start");

        // It closes its output just before it exits
        for _ in 0..50 {
            if server.status_with(Health::NoAnswer).state == ServerState::Failed {
                return;
            }

            thread::sleep(Duration::from_millis(100));
        }

        panic!("the server never failed");
    }

    #[cfg(windows)]
    #[test]
    fn a_stopped_server_is_off() {
        let server = Server::default();

        let mut command = Command::new("ping");
        command.args(["-n", "60", "127.0.0.1"]);

        server.start(command, |_| {}).unwrap();

        let status = server.status_with(Health::NoAnswer);
        assert_eq!(status.state, ServerState::Starting);
        assert!(status.started_here);

        server.stop().unwrap();

        let status = server.status_with(Health::NoAnswer);
        assert_eq!(status.state, ServerState::Off);
        assert!(!status.started_here);
        assert_eq!(status.usage, None);
    }
}
