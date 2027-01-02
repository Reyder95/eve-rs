//! One-time login codes.
//!
//! The launcher starts the client with one of these in place of the account name. Other programs
//! can read what a client was started with, so a code expires quickly, and even sooner once it's
//! used.
//!
//! It still has to work a second time. After its automatic login, the client can log in again
//! with the same code before it knows the first login worked.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::random;

/// What every code starts with. An account can't be created with a name like this.
const PREFIX: &str = "eve-rs-code-";

const CODE_BYTES: usize = 16;

/// Long enough for a client to start on a slow computer.
const VALID_FOR: Duration = Duration::from_secs(120);

/// How long a code keeps working after it's first used. The second login comes within a second.
const VALID_AFTER_USE: Duration = Duration::from_secs(10);

/// The codes that haven't expired yet. They're only in memory, so a restart cancels them.
#[derive(Default)]
pub struct LoginCodes(Mutex<HashMap<String, Code>>);

struct Code {
    account_id: i64,
    expires: Instant,
    used: bool,
}

impl LoginCodes {
    pub fn create(&self, account_id: i64, now: Instant) -> Result<String, String> {
        let random = random::hex(CODE_BYTES)?;
        let name = format!("{PREFIX}{random}");

        let code = Code {
            account_id,
            expires: now + VALID_FOR,
            used: false,
        };

        let mut codes = self.lock();
        codes.retain(|_, code| now < code.expires);
        codes.insert(name.clone(), code);

        Ok(name)
    }

    /// The account the code logs in to. `None` if the code has expired or never existed.
    pub fn use_up(&self, name: &str, now: Instant) -> Option<i64> {
        let mut codes = self.lock();
        let code = codes.get_mut(name)?;

        if now >= code.expires {
            codes.remove(name);
            return None;
        }

        // Only the first use sets this, so using a code again can't keep it working
        if !code.used {
            code.used = true;
            code.expires = code.expires.min(now + VALID_AFTER_USE);
        }

        Some(code.account_id)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Code>> {
        // Nothing here can stop halfway through a change, so the codes are fine to use even if
        // a connection panicked with the lock
        match self.0.lock() {
            Ok(codes) => codes,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Whether an account name is a login code, working or not.
pub fn is_code(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with(PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_code_works_a_little_longer() {
        let codes = LoginCodes::default();
        let now = Instant::now();
        let code = codes.create(7, now).unwrap();
        let second = Duration::from_secs(1);

        assert!(is_code(&code));
        assert_eq!(codes.use_up(&code, now), Some(7));

        // Using it again doesn't give it more time
        let almost = now + VALID_AFTER_USE - second;
        assert_eq!(codes.use_up(&code, almost), Some(7));
        assert_eq!(codes.use_up(&code, now + VALID_AFTER_USE), None);
    }

    #[test]
    fn using_a_code_late_does_not_extend_it() {
        let codes = LoginCodes::default();
        let now = Instant::now();
        let code = codes.create(7, now).unwrap();
        let almost = now + VALID_FOR - Duration::from_secs(1);

        assert_eq!(codes.use_up(&code, almost), Some(7));
        assert_eq!(codes.use_up(&code, now + VALID_FOR), None);
    }

    #[test]
    fn a_code_expires() {
        let codes = LoginCodes::default();
        let now = Instant::now();
        let code = codes.create(7, now).unwrap();

        assert_eq!(codes.use_up(&code, now + VALID_FOR), None);
    }

    #[test]
    fn expired_codes_are_removed_when_a_new_one_is_made() {
        let codes = LoginCodes::default();
        let now = Instant::now();
        codes.create(7, now).unwrap();
        codes.create(7, now + VALID_FOR).unwrap();

        assert_eq!(codes.lock().len(), 1);
    }

    #[test]
    fn the_startup_option_can_hold_a_code() {
        // The client splits "/login:<user>:<password>" at each colon
        let code = LoginCodes::default().create(7, Instant::now()).unwrap();

        assert!(!code.contains(':') && !code.contains(' '));
    }

    #[test]
    fn ordinary_names_are_not_codes() {
        assert!(is_code("EVE-RS-CODE-1"));
        assert!(!is_code("Scarlet"));
        assert!(!is_code("eve-rs"));
    }
}
