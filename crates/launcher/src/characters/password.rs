//! The hash the client sends in place of a password.
//!
//! The server compares hashes, so the launcher has to make the same one the client does.

use sha1::{Digest, Sha1};

const EXTRA_ROUNDS: usize = 1000;

/// The hash as hex. It depends on the account name too, but not on its upper and lower case.
pub fn hash(account: &str, password: &str) -> String {
    let salt = utf16(&account.trim().to_lowercase());
    let mut hash = sha1(&utf16(password), &salt);

    for _ in 0..EXTRA_ROUNDS {
        hash = sha1(&hash, &salt);
    }

    let mut hex = String::new();

    for byte in hash {
        hex.push_str(&format!("{byte:02x}"));
    }

    hex
}

fn sha1(first: &[u8], salt: &[u8]) -> Vec<u8> {
    let mut hash = Sha1::new();
    hash.update(first);
    hash.update(salt);
    hash.finalize().to_vec()
}

fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();

    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }

    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_hash_the_client_makes() {
        // Worked out separately, in Python
        let expected = "525150ab222e628dfe1861450b6a32950d586467";

        assert_eq!(hash("Crimson", "made up password"), expected);
        assert_eq!(hash(" crimson ", "made up password"), expected);
        assert_ne!(hash("Crimson", "Made up password"), expected);
    }
}
