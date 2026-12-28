//! Whether the server is up, asked of its proxy.
//!
//! The server opens every port before its proxy answers anything, so one question covers them
//! all, and nothing shows up in the server's log.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

const HEALTH_REQUEST: &str = "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";

/// How long one try can take, and how long to wait between tries.
const TRY_TIME: Duration = Duration::from_millis(500);

/// Waits for the server whose proxy is at `proxy` to say it's up, for up to `time_allowed`.
pub fn wait_until_up(proxy: SocketAddr, time_allowed: Duration) -> Result<(), String> {
    let started = Instant::now();

    loop {
        if is_up(proxy) {
            return Ok(());
        }

        if started.elapsed() >= time_allowed {
            let reason = format!(
                "the server isn't answering at {proxy}. Start the server first, and check \
                 proxyPort in config/server.json"
            );

            return Err(reason);
        }

        thread::sleep(TRY_TIME);
    }
}

fn is_up(proxy: SocketAddr) -> bool {
    let mut stream = match TcpStream::connect_timeout(&proxy, TRY_TIME) {
        Ok(stream) => stream,
        Err(_) => return false,
    };

    if stream.set_read_timeout(Some(TRY_TIME)).is_err() {
        return false;
    }

    if stream.write_all(HEALTH_REQUEST.as_bytes()).is_err() {
        return false;
    }

    let mut answer = [0_u8; 256];

    let count = match stream.read(&mut answer) {
        Ok(count) => count,
        Err(_) => return false,
    };

    answer[..count].starts_with(b"HTTP/1.1 200")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A stand-in proxy that answers every connection with `answer`.
    fn stand_in(answer: &'static str) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0_u8; 256];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(answer.as_bytes());
            }
        });

        address
    }

    #[test]
    fn a_server_that_says_it_is_up_is_up() {
        let proxy = stand_in("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok");
        assert_eq!(wait_until_up(proxy, Duration::from_secs(1)), Ok(()));
    }

    #[test]
    fn something_else_on_the_port_is_not_the_server() {
        let proxy = stand_in("HTTP/1.1 404 Not Found\r\n\r\n");
        let error = wait_until_up(proxy, Duration::from_millis(600)).unwrap_err();
        assert!(error.contains("isn't answering"), "{error}");
    }

    #[test]
    fn nothing_on_the_port_times_out_and_says_what_to_check() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let nowhere = listener.local_addr().unwrap();
        drop(listener);

        let error = wait_until_up(nowhere, Duration::from_millis(600)).unwrap_err();
        assert!(error.contains(&nowhere.to_string()), "{error}");
        assert!(error.contains("proxyPort"), "{error}");
    }

    #[test]
    fn a_server_that_starts_late_is_waited_for() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);

        thread::spawn(move || {
            thread::sleep(Duration::from_millis(700));
            let listener = TcpListener::bind(address).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 256];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nok");
        });

        assert_eq!(wait_until_up(address, Duration::from_secs(5)), Ok(()));
    }
}
