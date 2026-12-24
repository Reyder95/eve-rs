//! Reading recordings back: checking they decode, and showing what was said.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use wire::DecodeError;

use crate::recording::{self, Direction, Record};

/// Longest line `show` prints for one message, unless asked for everything.
const SHOWN_CHARACTERS: usize = 1000;

/// One kind of error, how many messages hit it, and the first one that did.
struct Failure {
    error: DecodeError,
    count: usize,
    first: usize,
}

/// Decodes every message, and sums up the ones that fail by what went wrong.
pub fn check(path: &Path) -> io::Result<()> {
    let records = load(path)?;
    let mut failures: Vec<Failure> = Vec::new();
    let mut failed = 0;

    for (index, record) in records.iter().enumerate() {
        let error = match wire::decode(&record.message) {
            Ok(_) => continue,
            Err(error) => error,
        };

        failed += 1;
        let mut seen_before = false;

        for failure in &mut failures {
            if failure.error == error {
                failure.count += 1;
                seen_before = true;
                break;
            }
        }

        if !seen_before {
            failures.push(Failure {
                error,
                count: 1,
                first: index,
            });
        }
    }

    let decoded = records.len() - failed;
    println!(
        "{} messages: {decoded} decoded, {failed} failed",
        records.len()
    );

    for failure in &failures {
        println!(
            "  {:?}: {} messages, first is #{}",
            failure.error, failure.count, failure.first
        );
    }

    Ok(())
}

/// Prints every message in order, decoded where possible.
pub fn show(path: &Path, full: bool) -> io::Result<()> {
    let records = load(path)?;
    let mut out = io::stdout().lock();

    for (index, record) in records.iter().enumerate() {
        let line = describe(index, record, full);

        // Whatever we're printing to stopped reading, like `Select-Object -First 20` does
        match writeln!(out, "{line}") {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            Err(error) => return Err(error),
        }
    }

    Ok(())
}

fn describe(index: usize, record: &Record, full: bool) -> String {
    let direction = match record.direction {
        Direction::ToServer => "client -> server",
        Direction::ToClient => "server -> client",
    };

    let mut text = match wire::decode(&record.message) {
        Ok(value) => value.to_string(),
        Err(error) => format!(
            "can't decode, {error:?}: {} bytes, starts {}",
            record.message.len(),
            hex_start(&record.message)
        ),
    };

    if !full {
        text = shorten(&text);
    }

    format!("#{index:<5} {:>8} ms  {direction}  {text}", record.millis)
}

fn shorten(text: &str) -> String {
    let length = text.chars().count();

    if length <= SHOWN_CHARACTERS {
        return text.to_string();
    }

    let mut start = String::new();

    for character in text.chars().take(SHOWN_CHARACTERS) {
        start.push(character);
    }

    format!("{start}... ({} more characters)", length - SHOWN_CHARACTERS)
}

/// The first 16 bytes as hex, so a failing message can be recognised.
fn hex_start(bytes: &[u8]) -> String {
    let mut out = String::new();

    for byte in bytes.iter().take(16) {
        out.push_str(&format!("{byte:02x} "));
    }

    out.trim_end().to_string()
}

fn load(path: &Path) -> io::Result<Vec<Record>> {
    let bytes = fs::read(path)?;

    match recording::read_recording(&bytes) {
        Some(records) => Ok(records),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a wiretap recording, or cut short",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(direction: Direction, message: &[u8]) -> Record {
        Record {
            direction,
            millis: 12,
            message: message.to_vec(),
        }
    }

    #[test]
    fn describes_a_message_that_decodes() {
        let message = wire::encode(&wire::PyValue::PyInteger(5));
        let line = describe(3, &record(Direction::ToClient, &message), false);

        assert_eq!(line, "#3           12 ms  server -> client  5");
    }

    #[test]
    fn describes_a_message_that_does_not() {
        let message = [0x7e, 0, 0, 0, 0, 0x2b];
        let line = describe(0, &record(Direction::ToServer, &message), false);

        assert_eq!(
            line,
            "#0           12 ms  client -> server  can't decode, UnknownOpcode(43): 6 bytes, starts 7e 00 00 00 00 2b"
        );
    }

    #[test]
    fn long_text_is_shortened() {
        let text = "x".repeat(SHOWN_CHARACTERS + 5);
        let shortened = shorten(&text);

        assert!(shortened.starts_with(&"x".repeat(SHOWN_CHARACTERS)));
        assert!(shortened.ends_with("... (5 more characters)"));
        assert_eq!(shorten("short"), "short");
    }
}
