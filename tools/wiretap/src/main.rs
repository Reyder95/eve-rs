//! Sits between the EVE client and a server, passing everything through and recording it.
//!
//! Usage: wiretap [listen address] [server address] [recordings folder]

mod recording;
mod relay;

use std::env;
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    let listen = args
        .get(1)
        .cloned()
        .unwrap_or("127.0.0.1:26000".to_string());
    let target = args
        .get(2)
        .cloned()
        .unwrap_or("127.0.0.1:26100".to_string());
    let folder = PathBuf::from(args.get(3).cloned().unwrap_or("recordings".to_string()));

    fs::create_dir_all(&folder)?;
    let listener = TcpListener::bind(&listen)?;
    println!(
        "Listening on {listen}, passing to {target}, recording in {}",
        folder.display()
    );

    let session = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .unwrap_or(0);

    for (number, connection) in listener.incoming().enumerate() {
        let client = match connection {
            Ok(client) => client,
            Err(error) => {
                println!("Couldn't accept a connection: {error}");
                continue;
            }
        };

        let path = folder.join(format!("{session}-{number}.wiretap"));
        let target = target.clone();
        println!("Connection {number} from {:?}", client.peer_addr());

        thread::spawn(move || {
            if let Err(error) = relay::handle_connection(client, &target, &path) {
                println!("Connection {number} failed: {error}");
            }
        });
    }

    Ok(())
}
