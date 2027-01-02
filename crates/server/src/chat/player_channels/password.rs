//! The password of a channel, which is saved as a salted hash.

use std::num::NonZeroU32;

use aws_lc_rs::digest;
use aws_lc_rs::pbkdf2::{self, PBKDF2_HMAC_SHA256};

use crate::{random, text};

const SALT_BYTES: usize = 16;
const HASH_BYTES: usize = 32;

/// The client's field takes 20 characters.
const LONGEST: usize = 20;
const SHORTEST: usize = 3;

/// Low for a password, because it's checked each time someone joins.
const ITERATIONS: NonZeroU32 = NonZeroU32::new(10_000).expect("it isn't 0");

pub fn is_valid(password: &str) -> bool {
    (SHORTEST..=LONGEST).contains(&password.chars().count())
}

/// The salt, and then the hash.
pub fn hash(password: &str) -> Result<Vec<u8>, String> {
    let mut saved = random::bytes(SALT_BYTES)?;
    let mut hash = [0; HASH_BYTES];
    let secret = password.as_bytes();

    pbkdf2::derive(PBKDF2_HMAC_SHA256, ITERATIONS, &saved, secret, &mut hash);
    saved.extend(hash);
    Ok(saved)
}

pub fn matches(saved: &[u8], password: &str) -> bool {
    let Some((salt, hash)) = saved.split_at_checked(SALT_BYTES) else {
        return false;
    };

    let secret = password.as_bytes();
    pbkdf2::verify(PBKDF2_HMAC_SHA256, ITERATIONS, salt, secret, hash).is_ok()
}

/// What an invited player joins with instead of the password. It only works for that character, and
/// until the password changes.
pub fn invite_key(saved: &[u8], character_id: i64) -> String {
    let source = [saved, &character_id.to_be_bytes()].concat();
    text::hex(digest::digest(&digest::SHA256, &source).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invite_key_is_for_one_character_and_password() {
        let saved = hash("dinghy").unwrap();
        let key = invite_key(&saved, 1);

        assert_eq!(key, invite_key(&saved, 1));
        assert_ne!(key, invite_key(&saved, 2));
        assert_ne!(key, invite_key(&hash("dinghy").unwrap(), 1));
    }

    #[test]
    fn only_the_right_password_matches() {
        let saved = hash("dinghy").unwrap();

        assert!(matches(&saved, "dinghy"));
        assert!(!matches(&saved, "Dinghy"));
        assert!(!matches(&saved, ""));
        assert!(!matches(&[], "dinghy"));
        assert_ne!(saved, hash("dinghy").unwrap());
    }

    #[test]
    fn short_and_long_passwords_are_refused() {
        assert!(is_valid("abc"));
        assert!(!is_valid("ab"));
        assert!(!is_valid(&"z".repeat(21)));
    }
}
