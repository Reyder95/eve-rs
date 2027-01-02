//! Stopping a server on this computer that wasn't started here.
//!
//! The server is found by its port. Something else can hold the port, such as Docker when the
//! server runs in it, so only a program with the server's name is ended.

use std::net::{IpAddr, SocketAddr};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use launch::server::{self, Health};

/// The server's process name, which Windows gives without the .exe.
const SERVER_NAME: &str = "server";

/// A process that's listening on the port.
#[derive(Debug, Clone, PartialEq)]
struct Listener {
    address: IpAddr,
    process_id: u32,
    name: String,
}

pub fn stop(proxy: SocketAddr) -> Result<(), String> {
    if server::health(proxy) == Health::NoAnswer {
        return Err("the server isn't running".to_string());
    }

    let listeners = listeners(proxy.port())?;

    let listener = match find(&listeners, proxy.ip()) {
        Some(listener) => listener,
        None => return Err("couldn't find the server on this computer".to_string()),
    };

    if !listener.name.eq_ignore_ascii_case(SERVER_NAME) {
        return Err(format!(
            "couldn't stop the server: its port is held by {}, which isn't a server program. A \
             server in Docker is stopped with docker compose down",
            listener.name
        ));
    }

    end_process(listener.process_id)
}

/// The process that answers at `address`.
fn find(listeners: &[Listener], address: IpAddr) -> Option<&Listener> {
    for listener in listeners {
        if listener.address == address {
            return Some(listener);
        }
    }

    // Listening on every address includes this computer's own. Any other address could belong to
    // another computer
    if !address.is_loopback() {
        return None;
    }

    listeners
        .iter()
        .find(|listener| listener.address.is_unspecified())
}

fn listeners(port: u16) -> Result<Vec<Listener>, String> {
    let query = format!(
        "Get-NetTCPConnection -State Listen -LocalPort {port} -ErrorAction SilentlyContinue | \
         ForEach-Object {{ '{{0}} {{1}} {{2}}' -f $_.LocalAddress, $_.OwningProcess, \
         (Get-Process -Id $_.OwningProcess).ProcessName }}; exit 0"
    );

    match powershell(&query) {
        Ok(report) => Ok(read_listeners(&report)),
        Err(error) => Err(format!("couldn't look for the server: {error}")),
    }
}

/// One listener on each line: its address, process ID and name.
fn read_listeners(report: &str) -> Vec<Listener> {
    let mut listeners = Vec::new();

    for line in report.lines() {
        // The name comes last, since it can have spaces in it
        let parts: Vec<&str> = line.trim().splitn(3, ' ').collect();

        if parts.len() != 3 {
            continue;
        }

        if let (Ok(address), Ok(process_id)) = (parts[0].parse(), parts[1].parse()) {
            listeners.push(Listener {
                address,
                process_id,
                name: parts[2].to_string(),
            });
        }
    }

    listeners
}

/// Ends the process, and waits up to 5 seconds until it has.
fn end_process(process_id: u32) -> Result<(), String> {
    let script = format!(
        "$ErrorActionPreference = 'Stop'; $server = Get-Process -Id {process_id}; \
         Stop-Process -InputObject $server -Force; \
         if (-not $server.WaitForExit(5000)) {{ throw 'it is still running' }}"
    );

    match powershell(&script) {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("couldn't stop the server: {error}")),
    }
}

fn powershell(script: &str) -> Result<String, String> {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);

    // The launcher has no console, so PowerShell would open a window of its own
    #[cfg(windows)]
    command.creation_flags(launch::start::CREATE_NO_WINDOW);

    let output = match command.output() {
        Ok(output) => output,
        Err(error) => return Err(error.to_string()),
    };

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn listeners_are_read_a_line_at_a_time() {
        let listeners = read_listeners("127.0.0.1 40 server\r\n:: 88 two words\r\nbroken\r\n");

        assert_eq!(listeners.len(), 2);
        assert_eq!(listeners[0].address, HERE);
        assert_eq!(listeners[0].process_id, 40);
        assert_eq!(listeners[0].name, "server");
        assert_eq!(listeners[1].name, "two words");
    }

    #[test]
    fn the_exact_address_comes_first() {
        let listeners = read_listeners("0.0.0.0 40 other\n127.0.0.1 88 server");
        assert_eq!(find(&listeners, HERE).unwrap().process_id, 88);
    }

    #[test]
    fn listening_everywhere_only_counts_for_this_computer() {
        let listeners = read_listeners("0.0.0.0 40 server");
        let elsewhere = IpAddr::from([192, 168, 1, 20]);

        assert_eq!(find(&listeners, HERE).unwrap().process_id, 40);
        assert_eq!(find(&listeners, elsewhere), None);
    }

    #[cfg(windows)]
    #[test]
    fn another_program_on_the_port_is_left_alone() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = listener.local_addr().unwrap();

        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 256];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nok");
            drop(stream);

            // Keeps the port until the test ends
            let _ = listener.accept();
        });

        // The program that holds the port is this test, which would end if it wasn't checked
        let error = stop(proxy).unwrap_err();
        assert!(error.contains("isn't a server program"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn a_process_can_be_ended() {
        let mut command = Command::new("ping");
        command.args(["-n", "60", "127.0.0.1"]);
        command.stdout(std::process::Stdio::null());

        let mut child = command.spawn().unwrap();
        end_process(child.id()).unwrap();

        assert!(child.try_wait().unwrap().is_some());
        assert!(end_process(999_999).is_err());
    }
}
