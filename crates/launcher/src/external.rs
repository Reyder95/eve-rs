//! The external server in `config/launcher.json`, and its status.

use std::net::{IpAddr, SocketAddr};

use config::{ExternalServer, LauncherConfig};
use launch::server::{self, Health};

use crate::client;
use crate::server::{ServerState, ServerStatus};

pub fn settings() -> Result<ExternalServer, String> {
    Ok(load()?.external_server)
}

pub fn enable(enabled: bool) -> Result<ExternalServer, String> {
    let mut config = load()?;
    config.external_server.enabled = enabled;
    store(config)
}

/// Saves the address and port as they were typed.
pub fn set(address: &str, port: &str) -> Result<ExternalServer, String> {
    let address = read_address(address)?;
    let port = read_port(port)?;

    let mut config = load()?;
    config.external_server.address = address;
    config.external_server.port = port;
    store(config)
}

/// Enables the external server at this address.
pub fn use_address(address: SocketAddr) -> Result<ExternalServer, String> {
    let mut config = load()?;
    config.external_server.enabled = true;
    config.external_server.address = Some(address.ip());
    config.external_server.port = address.port();
    store(config)
}

/// Asks the server's proxy, since every connection to the game port is written to its log.
pub fn status(external: &ExternalServer) -> ServerStatus {
    let health = match external.address {
        Some(address) => server::health(SocketAddr::new(address, external.port)),
        None => Health::NoAnswer,
    };

    let state = match health {
        Health::Up => ServerState::Running,
        Health::Starting => ServerState::Starting,
        Health::NoAnswer => ServerState::Off,
    };

    ServerStatus {
        state,
        started_here: false,
        usage: None,
    }
}

/// Gives None if nothing was typed.
fn read_address(text: &str) -> Result<Option<IpAddr>, String> {
    let text = text.trim();

    if text.is_empty() {
        return Ok(None);
    }

    match text.parse() {
        Ok(address) => Ok(Some(address)),
        Err(_) => Err(format!("the IP address isn't valid: {text}")),
    }
}

fn read_port(text: &str) -> Result<u16, String> {
    match text.trim().parse() {
        Ok(0) => Err("the port must be from 1 to 65535".to_string()),
        Ok(port) => Ok(port),
        Err(_) => Err("the port must be from 1 to 65535".to_string()),
    }
}

fn load() -> Result<LauncherConfig, String> {
    match config::load(&config::launcher_file(&client::config_folder()?)) {
        Ok(config) => Ok(config),
        Err(error) => Err(error.to_string()),
    }
}

fn store(config: LauncherConfig) -> Result<ExternalServer, String> {
    match config::store(&config::launcher_file(&client::config_folder()?), &config) {
        Ok(()) => Ok(config.external_server),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn only_ip_addresses_are_accepted() {
        let address = IpAddr::from([192, 168, 1, 20]);

        assert_eq!(read_address(" 192.168.1.20 "), Ok(Some(address)));
        assert_eq!(read_address(""), Ok(None));
        assert!(read_address("192.168.1").is_err());
        assert!(read_address("192.168.1.20:26002").is_err());
    }

    #[test]
    fn only_port_numbers_are_accepted() {
        assert_eq!(read_port("26002"), Ok(26002));

        for text in ["", "0", "65536", "-1", "port"] {
            assert!(read_port(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_server_without_an_address_is_off() {
        let status = status(&ExternalServer::default());
        assert_eq!(status.state, ServerState::Off);
    }

    #[test]
    fn a_server_that_answers_is_running() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 256];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nok");
        });

        let external = ExternalServer {
            enabled: true,
            address: Some(address.ip()),
            port: address.port(),
        };

        let status = status(&external);

        assert_eq!(status.state, ServerState::Running);
        assert!(!status.started_here);
    }
}
