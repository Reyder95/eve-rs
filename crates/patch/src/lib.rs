//! What has to change in a clean client of build 3724492 for it to talk to this server.
//!
//! Six files change: three programs, and three text files. `program` and `text` work out the new
//! contents, and only `files` touches the client. `setup` runs every step of patching a client.

pub mod certificates;
pub mod files;
pub mod program;
pub mod setup;
pub mod text;

use sha2::{Digest, Sha256};

/// A file's SHA-256, the way it's usually written.
pub fn sha256(contents: &[u8]) -> String {
    let mut out = String::new();

    for byte in Sha256::digest(contents) {
        out.push_str(&format!("{byte:02x}"));
    }

    out
}

/// Refuses a file that isn't exactly the one from the clean client.
fn check_clean(contents: &[u8], name: &str, clean_sha256: &str) -> Result<(), String> {
    if sha256(contents) == clean_sha256 {
        Ok(())
    } else {
        Err(format!(
            "{name} doesn't match a clean client of build 3724492"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_written_the_usual_way() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
