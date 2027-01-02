//! EVE time, which is UTC, as the client counts it: tenths of a microsecond since 1601, like
//! Windows' file times.

use std::time::{SystemTime, UNIX_EPOCH};

/// 1970 on EVE's clock.
const UNIX_START: i64 = 116_444_736_000_000_000;

pub fn now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => UNIX_START + (time.as_nanos() / 100) as i64,
        Err(_) => UNIX_START,
    }
}

/// Seconds since 1970, which is how the database keeps times.
pub fn unix_seconds() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_secs() as i64,
        Err(_) => 0,
    }
}

/// A time the database keeps, in seconds since 1970, on EVE's clock.
pub fn from_unix_seconds(seconds: i64) -> i64 {
    UNIX_START + seconds * 10_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_seconds_turn_into_eve_time() {
        assert_eq!(from_unix_seconds(0), UNIX_START);

        // 2100-01-01, the subscription end in the recording
        assert_eq!(from_unix_seconds(4_102_444_800), 157_469_184_000_000_000);
    }

    #[test]
    fn the_clock_is_past_the_recording() {
        // GetTime's answer in the recording, a few days before this was written
        let recorded = 134425666296450000;

        assert!(now() > recorded);
    }
}
