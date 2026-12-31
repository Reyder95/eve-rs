//! The hash the client sends in place of a password.
//!
//! The server only stores and compares hashes. The launcher and a password reset have to make the
//! same one the client does.

use sha1::{Digest, Sha1};

const EXTRA_ROUNDS: usize = 1000;

/// It depends on the account name too, but not on its upper and lower case.
pub fn hash(account: &str, password: &str) -> Vec<u8> {
    let salt = utf16(&account.trim().to_lowercase());
    let mut hash = sha1(&utf16(password), &salt);

    for _ in 0..EXTRA_ROUNDS {
        hash = sha1(&hash, &salt);
    }

    hash
}

/// The hash as text, for sending in JSON.
pub fn hash_as_hex(account: &str, password: &str) -> String {
    let mut hex = String::new();

    for byte in hash(account, password) {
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

        assert_eq!(hash_as_hex("Crimson", "made up password"), expected);
        assert_eq!(hash_as_hex(" crimson ", "made up password"), expected);
        assert_ne!(hash_as_hex("Crimson", "Made up password"), expected);
    }
}
