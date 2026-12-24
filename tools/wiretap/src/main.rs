//! Sits between the EVE client and a server, records what they say, and reads it back.

mod inspect;
mod recording;
mod relay;

use std::env;
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "Usage:
  wiretap record [listen address] [server address] [recordings folder]
  wiretap check <recording>
  wiretap show <recording> [--full]";

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();

    let command = match args.get(1) {
        Some(command) => command.as_str(),
        None => "",
    };

    match command {
        "record" => {
            let listen = argument(&args, 2, "127.0.0.1:26000");
            let target = argument(&args, 3, "127.0.0.1:26100");
            let folder = argument(&args, 4, "recordings");
            record(&listen, &target, Path::new(&folder))
        }
        "check" => {
            let path = argument(&args, 2, "");
            inspect::check(Path::new(&path))
        }
        "show" => {
            let path = argument(&args, 2, "");
            let full = argument(&args, 3, "") == "--full";
            inspect::show(Path::new(&path), full)
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}

fn argument(args: &[String], index: usize, default: &str) -> String {
    match args.get(index) {
        Some(value) => value.clone(),
        None => default.to_string(),
    }
}

fn record(listen: &str, target: &str, folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let listener = TcpListener::bind(listen)?;
    println!(
        "Listening on {listen}, passing to {target}, recording in {}",
        folder.display()
    );

    let session = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_secs(),
        Err(_) => 0,
    };

    for (number, connection) in listener.incoming().enumerate() {
        let client = match connection {
            Ok(client) => client,
            Err(error) => {
                println!("Couldn't accept a connection: {error}");
                continue;
            }
        };

        let path: PathBuf = folder.join(format!("{session}-{number}.wiretap"));
        let target = target.to_string();
        println!("Connection {number} from {:?}", client.peer_addr());

        thread::spawn(move || {
            if let Err(error) = relay::handle_connection(client, &target, &path) {
                println!("Connection {number} failed: {error}");
            }
        });
    }

    Ok(())
}
