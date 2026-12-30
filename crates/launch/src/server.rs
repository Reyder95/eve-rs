//! Whether the server is up, asked of its proxy.
//!
//! The proxy says "starting" until every port is open, so one question covers them all, and
//! nothing shows up in the server's log.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

const HEALTH_REQUEST: &str = "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";

/// How long one try can take, and how long to wait between tries.
const TRY_TIME: Duration = Duration::from_millis(500);

/// The most of an answer that's read. The server's own are much shorter.
const ANSWER_LIMIT: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Health {
    Up,
    Starting,
    NoAnswer,
}

/// Waits for the server whose proxy is at `proxy` to say it's up. It can be starting for as long
/// as it needs, but it's an error if there's no answer for `time_allowed`.
pub fn wait_until_up(proxy: SocketAddr, time_allowed: Duration) -> Result<(), String> {
    let mut last_heard = Instant::now();
    let mut said_starting = false;

    loop {
        match health(proxy) {
            Health::Up => return Ok(()),
            Health::Starting => {
                if !said_starting {
                    println!(
                        "  The server is loading the game data. The first start takes longer..."
                    );

                    said_starting = true;
                }

                last_heard = Instant::now();
            }
            Health::NoAnswer => {
                if last_heard.elapsed() >= time_allowed {
                    return Err(no_answer(proxy, said_starting));
                }
            }
        }

        thread::sleep(TRY_TIME);
    }
}

fn no_answer(proxy: SocketAddr, was_starting: bool) -> String {
    if was_starting {
        return "the server stopped while starting. Check the server window for the error"
            .to_string();
    }

    format!(
        "couldn't reach the server at {proxy}. Make sure it's running and proxyPort in \
         config/server.json is correct"
    )
}

/// Asks once. Takes up to about a second if there's no answer.
pub fn health(proxy: SocketAddr) -> Health {
    let mut stream = match TcpStream::connect_timeout(&proxy, TRY_TIME) {
        Ok(stream) => stream,
        Err(_) => return Health::NoAnswer,
    };

    if stream.set_read_timeout(Some(TRY_TIME)).is_err() {
        return Health::NoAnswer;
    }

    if stream.write_all(HEALTH_REQUEST.as_bytes()).is_err() {
        return Health::NoAnswer;
    }

    let mut answer = Vec::new();

    if stream.take(ANSWER_LIMIT).read_to_end(&mut answer).is_err() {
        return Health::NoAnswer;
    }

    if answer.starts_with(b"HTTP/1.1 200") {
        return Health::Up;
    }

    // Other programs answer 503 too, so the text has to be there as well
    if answer.starts_with(b"HTTP/1.1 503") && answer.ends_with(b"\r\n\r\nstarting") {
        return Health::Starting;
    }

    Health::NoAnswer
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
        assert!(error.contains("couldn't reach the server"), "{error}");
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

    /// A stand-in proxy that says "starting" to the first `times` tries. After that it says it's
    /// up if `then_up`, or else stops.
    fn starting(times: usize, then_up: bool) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        thread::spawn(move || {
            let not_yet = "HTTP/1.1 503 Service Unavailable\r\n\r\nstarting";
            let mut answers = vec![not_yet; times];

            if then_up {
                answers.push("HTTP/1.1 200 OK\r\n\r\nok");
            }

            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 256];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(answer.as_bytes());
            }
        });

        address
    }

    #[test]
    fn a_starting_server_can_take_longer_than_the_time_allowed() {
        // Four tries, half a second apart, are well over the time allowed
        let proxy = starting(4, true);
        assert_eq!(wait_until_up(proxy, Duration::from_millis(600)), Ok(()));
    }

    #[test]
    fn a_server_that_stops_while_starting_is_an_error() {
        let proxy = starting(1, false);
        let error = wait_until_up(proxy, Duration::from_millis(600)).unwrap_err();
        assert!(error.contains("stopped while starting"), "{error}");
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
