//! Passing one client connection through to the server, and recording it.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Instant;

use wire::FrameBuffer;

use crate::recording::{self, Direction, Record};

pub fn handle_connection(client: TcpStream, target: &str, path: &Path) -> io::Result<()> {
    let server = TcpStream::connect(target)?;
    client.set_nodelay(true)?;
    server.set_nodelay(true)?;

    let started = Instant::now();
    let (sender, receiver) = mpsc::channel();

    // Each relay needs its own handle to both sockets, and its own sender
    let client_copy = client.try_clone()?;
    let server_copy = server.try_clone()?;
    let sender_copy = sender.clone();

    let to_server = thread::spawn(move || {
        relay(
            client_copy,
            server_copy,
            Direction::ToServer,
            started,
            sender_copy,
        )
    });

    let to_client =
        thread::spawn(move || relay(server, client, Direction::ToClient, started, sender));

    // Some connections close without a single message, so wait for one before making a file.
    // This gives an error once both relays have finished and dropped their senders.
    let first = match receiver.recv() {
        Ok(record) => record,
        Err(_) => {
            let _ = to_server.join();
            let _ = to_client.join();

            println!("Nothing recorded, so no file for {}", path.display());
            return Ok(());
        }
    };

    let mut file = BufWriter::new(File::create(path)?);
    recording::write_header(&mut file)?;
    recording::write_record(&mut file, &first)?;
    file.flush()?;
    let mut count = 1;

    for record in receiver {
        recording::write_record(&mut file, &record)?;
        file.flush()?;
        count += 1;
    }

    let _ = to_server.join();
    let _ = to_client.join();

    println!("Recorded {count} messages to {}", path.display());
    Ok(())
}

fn relay(
    mut from: TcpStream,
    mut to: TcpStream,
    direction: Direction,
    started: Instant,
    sender: Sender<Record>,
) {
    if let Err(error) = pass_through(&mut from, &mut to, direction, started, &sender) {
        println!("{direction:?} stopped: {error}");
    }

    // One side is gone, so close both. That also wakes the other relay from its read.
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

fn pass_through(
    from: &mut TcpStream,
    to: &mut TcpStream,
    direction: Direction,
    started: Instant,
    sender: &Sender<Record>,
) -> io::Result<()> {
    let mut frames = FrameBuffer::new();
    let mut recording = true;
    let mut chunk = [0_u8; 64 * 1024];

    loop {
        let count = from.read(&mut chunk)?;

        if count == 0 {
            return Ok(());
        }

        to.write_all(&chunk[..count])?;

        if !recording {
            continue;
        }

        frames.push(&chunk[..count]);

        loop {
            match frames.next_message() {
                Ok(Some(message)) => {
                    let record = Record {
                        direction,
                        millis: started.elapsed().as_millis() as u64,
                        message,
                    };
                    let _ = sender.send(record);
                }
                Ok(None) => break,
                Err(error) => {
                    println!(
                        "{direction:?}: {error:?}, still passing bytes but no longer recording"
                    );
                    recording = false;
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::net::TcpListener;
    use wire::frame;

    #[test]
    fn passes_everything_through_and_records_it() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let server_address = server.local_addr().unwrap().to_string();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut hello = [0_u8; 9];
            socket.read_exact(&mut hello).unwrap();
            socket.write_all(&frame(b"world").unwrap()).unwrap();
            hello
        });

        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_address = proxy.local_addr().unwrap();
        let path =
            std::env::temp_dir().join(format!("wiretap-test-{}.wiretap", std::process::id()));

        let wiretap = thread::spawn({
            let path = path.clone();
            move || {
                let (client, _) = proxy.accept().unwrap();
                handle_connection(client, &server_address, &path).unwrap();
            }
        });

        // The client's message arrives in two pieces, and the reply has to come back whole
        let mut client = TcpStream::connect(proxy_address).unwrap();
        let hello = frame(b"hello").unwrap();
        client.write_all(&hello[..3]).unwrap();
        client.write_all(&hello[3..]).unwrap();

        let mut reply = Vec::new();
        client.read_to_end(&mut reply).unwrap();

        assert_eq!(fake_server.join().unwrap(), hello[..]);
        assert_eq!(reply, frame(b"world").unwrap());

        drop(client);
        wiretap.join().unwrap();

        let records = recording::read_recording(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(&path).unwrap();

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].direction, Direction::ToServer);
        assert_eq!(records[0].message, b"hello");
        assert_eq!(records[1].direction, Direction::ToClient);
        assert_eq!(records[1].message, b"world");
    }

    #[test]
    fn a_connection_with_no_messages_makes_no_file() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let server_address = server.local_addr().unwrap().to_string();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut nothing = Vec::new();
            socket.read_to_end(&mut nothing).unwrap();
        });

        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_address = proxy.local_addr().unwrap();
        let path =
            std::env::temp_dir().join(format!("wiretap-test-empty-{}.wiretap", std::process::id()));

        let wiretap = thread::spawn({
            let path = path.clone();
            move || {
                let (client, _) = proxy.accept().unwrap();
                handle_connection(client, &server_address, &path).unwrap();
            }
        });

        let client = TcpStream::connect(proxy_address).unwrap();
        drop(client);

        wiretap.join().unwrap();
        fake_server.join().unwrap();

        assert!(!path.exists());
    }
}
