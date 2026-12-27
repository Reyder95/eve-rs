//! Pretends to be an EVE client, so the server can be tried without starting the real one.

use std::env;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::process;
use std::time::Duration;

use wire::{FrameBuffer, PyValue};

const USAGE: &str = "Usage:
  probe hello [server address]    connect, send one message, and print what comes back";

const DEFAULT_ADDRESS: &str = "127.0.0.1:26000";

/// How long the server can stay quiet before the probe stops waiting for it.
const QUIET_TIME: Duration = Duration::from_secs(2);

/// Everything the server sent, and whether it closed the connection itself.
struct Replies {
    messages: Vec<Vec<u8>>,
    server_hung_up: bool,
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let scenario = match args.get(1) {
        Some(scenario) => scenario.as_str(),
        None => "",
    };

    let address = match args.get(2) {
        Some(address) => address.clone(),
        None => DEFAULT_ADDRESS.to_string(),
    };

    let result = match scenario {
        "hello" => hello(&address),
        _ => {
            println!("{USAGE}");
            return;
        }
    };

    if let Err(error) = result {
        println!("Probe failed: {error}");
        process::exit(1);
    }
}

fn hello(address: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    let message = PyValue::PyTuple(vec![
        PyValue::PyString(b"hello from the probe".to_vec()),
        PyValue::PyInteger(1),
    ]);

    send(&mut stream, &message)?;
    println!("probe -> server  {message}");

    let replies = read_replies(&mut stream, QUIET_TIME)?;

    for message in &replies.messages {
        println!("server -> probe  {}", describe(message));
    }

    if replies.server_hung_up {
        println!("The server closed the connection");
    } else {
        println!("Nothing more from the server, hanging up");
    }

    Ok(())
}

fn send(stream: &mut TcpStream, value: &PyValue) -> io::Result<()> {
    let framed = match wire::frame(&wire::encode(value)) {
        Ok(framed) => framed,
        Err(error) => {
            let message = format!("couldn't frame the message: {error:?}");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        }
    };

    stream.write_all(&framed)
}

/// Reads messages until the server hangs up, or says nothing for `quiet_time`.
fn read_replies(stream: &mut TcpStream, quiet_time: Duration) -> io::Result<Replies> {
    stream.set_read_timeout(Some(quiet_time))?;

    let mut frames = FrameBuffer::new();
    let mut messages = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];

    loop {
        let count = match stream.read(&mut chunk) {
            Ok(count) => count,
            Err(error) => {
                // Windows calls running out of time TimedOut, Linux calls it WouldBlock
                let kind = error.kind();

                if kind == io::ErrorKind::TimedOut || kind == io::ErrorKind::WouldBlock {
                    return Ok(Replies {
                        messages,
                        server_hung_up: false,
                    });
                }

                return Err(error);
            }
        };

        if count == 0 {
            return Ok(Replies {
                messages,
                server_hung_up: true,
            });
        }

        frames.push(&chunk[..count]);

        loop {
            match frames.next_message() {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => break,
                Err(error) => {
                    let message = format!("the server sent a bad frame: {error:?}");
                    return Err(io::Error::new(io::ErrorKind::InvalidData, message));
                }
            }
        }
    }
}

fn describe(message: &[u8]) -> String {
    match wire::decode(message) {
        Ok(value) => value.to_string(),
        Err(error) => format!("can't decode, {error:?}: {} bytes", message.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn send_writes_one_framed_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            socket.read_to_end(&mut received).unwrap();
            received
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let value = PyValue::PyInteger(5);
        send(&mut stream, &value).unwrap();
        drop(stream);

        let received = fake_server.join().unwrap();
        assert_eq!(received, wire::frame(&wire::encode(&value)).unwrap());
    }

    #[test]
    fn reads_every_reply_until_the_server_hangs_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.write_all(&wire::frame(b"one").unwrap()).unwrap();
            socket.write_all(&wire::frame(b"two").unwrap()).unwrap();
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let replies = read_replies(&mut stream, Duration::from_secs(5)).unwrap();
        fake_server.join().unwrap();

        assert_eq!(replies.messages, vec![b"one".to_vec(), b"two".to_vec()]);
        assert!(replies.server_hung_up);
    }

    #[test]
    fn stops_waiting_when_the_server_goes_quiet() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (done, wait_until_done) = mpsc::channel::<()>();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.write_all(&wire::frame(b"one").unwrap()).unwrap();

            // Keeps the connection open until the probe has given up
            let _ = wait_until_done.recv();
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let replies = read_replies(&mut stream, Duration::from_millis(100)).unwrap();
        done.send(()).unwrap();
        fake_server.join().unwrap();

        assert_eq!(replies.messages, vec![b"one".to_vec()]);
        assert!(!replies.server_hung_up);
    }

    #[test]
    fn describes_what_it_cannot_decode() {
        assert_eq!(describe(&wire::encode(&PyValue::PyInteger(5))), "5");
        assert_eq!(describe(&[0x01]), "can't decode, BadHeader(1): 1 bytes");
    }
}
