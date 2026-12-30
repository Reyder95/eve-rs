//! Downloads the SDE from CCP.
//!
//! Only the exact zip this server was made for is accepted. Anything else is thrown away.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::ADDRESS;

/// The zip at `ADDRESS`.
const EXPECTED: Expected = Expected {
    size: 99_765_068,
    sha256: "67c37d1149df4bb4187edf07dc99ead3623d6daa76338afa346c8f424b892b73",
};

const CONNECT_TIME: Duration = Duration::from_secs(15);
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// How long the download can go without anything arriving. A lost connection doesn't always say so.
const SILENT_TIME: Duration = Duration::from_secs(30);

/// Long enough for a slow connection.
const DOWNLOAD_TIME: Duration = Duration::from_secs(60 * 60);

const CHUNK_SIZE: usize = 64 * 1024;

const MEGABYTE: u64 = 1_000_000;

/// How often the progress is shown.
const PROGRESS_STEP: u64 = 10 * MEGABYTE;

struct Expected {
    size: u64,
    sha256: &'static str,
}

/// Saves the SDE as `zip`, showing how far it is.
pub fn download(zip: &Path) -> Result<(), String> {
    fetch(ADDRESS, zip, &EXPECTED)
}

fn fetch(address: &str, zip: &Path, expected: &Expected) -> Result<(), String> {
    // It only gets its real name once it's complete, so half a zip is never used
    let partial = partial_path(zip);

    if let Err(reason) = save(address, &partial, expected) {
        // It may never have been made, and the first error is the one that matters
        let _ = fs::remove_file(&partial);
        return Err(reason);
    }

    match fs::rename(&partial, zip) {
        Ok(()) => Ok(()),
        Err(error) => Err(format!("couldn't save {}: {error}", zip.display())),
    }
}

fn partial_path(zip: &Path) -> PathBuf {
    let mut name: OsString = zip.as_os_str().to_os_string();
    name.push(".partial");
    PathBuf::from(name)
}

fn save(address: &str, path: &Path, expected: &Expected) -> Result<(), String> {
    let config = Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIME))
        .timeout_recv_response(Some(ANSWER_TIME))
        .timeout_recv_body(Some(DOWNLOAD_TIME))
        .timeout_per_read(Some(SILENT_TIME))
        .build();

    let agent = Agent::new_with_config(config);

    let mut response = match agent.get(address).call() {
        Ok(response) => response,
        Err(error) => return Err(error.to_string()),
    };

    let mut file = match File::create(path) {
        Ok(file) => file,
        Err(error) => return Err(format!("couldn't create {}: {error}", path.display())),
    };

    let mut body = response.body_mut().as_reader();
    let mut chunk = vec![0; CHUNK_SIZE];
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut next_shown = PROGRESS_STEP;

    loop {
        let count = match body.read(&mut chunk) {
            Ok(count) => count,
            Err(error) => return Err(format!("the download stopped: {error}")),
        };

        if count == 0 {
            break;
        }

        received += count as u64;

        if received > expected.size {
            return Err(unexpected());
        }

        if let Err(error) = file.write_all(&chunk[..count]) {
            return Err(format!("couldn't write {}: {error}", path.display()));
        }

        hasher.update(&chunk[..count]);

        if received >= next_shown {
            let done = received / MEGABYTE;
            let total = expected.size.div_ceil(MEGABYTE);
            println!("  {done} of {total} MB");
            next_shown += PROGRESS_STEP;
        }
    }

    if received != expected.size || hex(&hasher.finalize()) != expected.sha256 {
        return Err(unexpected());
    }

    Ok(())
}

fn unexpected() -> String {
    "the downloaded file doesn't match the expected size or checksum".to_string()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();

    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::net::TcpListener;
    use std::process;
    use std::thread;

    /// "hello", as if it were the zip.
    const HELLO: Expected = Expected {
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };

    /// Where to save a zip, in an empty folder of its own.
    fn test_zip(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("eve-rs-download-{}-{name}", process::id()));

        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }

        fs::create_dir_all(&folder).unwrap();
        folder.join("sde.zip")
    }

    /// A website that gives everyone `answer`. Gives its address.
    fn website(answer: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0; 1024];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(answer.as_bytes());
            }
        });

        format!("http://{address}/sde.zip")
    }

    fn assert_nothing_saved(zip: &Path) {
        assert!(!zip.exists());
        assert!(!partial_path(zip).exists());
    }

    #[test]
    fn the_right_file_is_saved() {
        let zip = test_zip("right");
        let address = website("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");

        fetch(&address, &zip, &HELLO).unwrap();

        assert_eq!(fs::read(&zip).unwrap(), b"hello");
        assert!(!partial_path(&zip).exists());
    }

    #[test]
    fn a_file_with_something_else_in_it_is_thrown_away() {
        let zip = test_zip("other");
        let address = website("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nHELLO");

        let error = fetch(&address, &zip, &HELLO).unwrap_err();

        assert_eq!(error, unexpected());
        assert_nothing_saved(&zip);
    }

    #[test]
    fn a_file_that_is_too_big_is_thrown_away() {
        let zip = test_zip("big");
        let address = website("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world");

        let error = fetch(&address, &zip, &HELLO).unwrap_err();

        assert_eq!(error, unexpected());
        assert_nothing_saved(&zip);
    }

    #[test]
    fn a_download_that_is_cut_short_is_thrown_away() {
        let zip = test_zip("short");
        let address = website("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel");

        assert!(fetch(&address, &zip, &HELLO).is_err());
        assert_nothing_saved(&zip);
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let zip = test_zip("missing");
        let address = website("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");

        let error = fetch(&address, &zip, &HELLO).unwrap_err();

        assert!(error.contains("404"), "{error}");
        assert_nothing_saved(&zip);
    }
}
