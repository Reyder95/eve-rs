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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_past_the_recording() {
        // What EveJS's GetTime gave in the recording, a few days before this was written
        let recorded = 134425666296450000;

        assert!(now() > recorded);
    }
}
