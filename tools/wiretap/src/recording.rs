//! The recording file: "WTAP", then one record per message.
//!
//! A record is the direction (1 byte), milliseconds since the connection opened (8 bytes),
//! the message length (4 bytes) and the message itself. Numbers are little-endian.

use std::io::{self, Write};

const MAGIC: &[u8; 4] = b"WTAP";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    ToServer,
    ToClient,
}

#[derive(Debug, PartialEq)]
pub struct Record {
    pub direction: Direction,
    pub millis: u64,
    pub message: Vec<u8>,
}

pub fn write_header(out: &mut impl Write) -> io::Result<()> {
    out.write_all(MAGIC)
}

pub fn write_record(out: &mut impl Write, record: &Record) -> io::Result<()> {
    let direction = match record.direction {
        Direction::ToServer => 0_u8,
        Direction::ToClient => 1_u8,
    };

    out.write_all(&[direction])?;
    out.write_all(&record.millis.to_le_bytes())?;
    out.write_all(&(record.message.len() as u32).to_le_bytes())?;
    out.write_all(&record.message)
}

/// Reads a whole recording, or `None` if the file isn't one or is cut short.
#[allow(dead_code)] // Remove once the check reads recordings
pub fn read_recording(bytes: &[u8]) -> Option<Vec<Record>> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let mut records = Vec::new();
    let mut position = 0;

    while position < rest.len() {
        let direction = match rest[position] {
            0 => Direction::ToServer,
            1 => Direction::ToClient,
            _ => return None,
        };
        position += 1;

        let millis = u64::from_le_bytes(rest.get(position..position + 8)?.try_into().ok()?);
        position += 8;

        let length = u32::from_le_bytes(rest.get(position..position + 4)?.try_into().ok()?);
        position += 4;

        let end = position + length as usize;
        let message = rest.get(position..end)?.to_vec();
        position = end;

        records.push(Record {
            direction,
            millis,
            message,
        });
    }

    Some(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_laid_out_like_this() {
        let mut out = Vec::new();
        write_header(&mut out).unwrap();

        let record = Record {
            direction: Direction::ToClient,
            millis: 258,
            message: vec![0x7e, 0x01],
        };
        write_record(&mut out, &record).unwrap();

        assert_eq!(
            out,
            [
                b'W', b'T', b'A', b'P', 1, 2, 1, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0x7e, 0x01
            ]
        );
    }

    #[test]
    fn records_come_back_out() {
        let records = vec![
            Record {
                direction: Direction::ToServer,
                millis: 0,
                message: b"hello".to_vec(),
            },
            Record {
                direction: Direction::ToClient,
                millis: 1500,
                message: b"world".to_vec(),
            },
        ];

        let mut out = Vec::new();
        write_header(&mut out).unwrap();

        for record in &records {
            write_record(&mut out, record).unwrap();
        }

        assert_eq!(read_recording(&out), Some(records));
    }

    #[test]
    fn bad_recordings() {
        assert_eq!(read_recording(b"nope"), None);
        assert_eq!(read_recording(b"WTAP"), Some(vec![]));
        assert_eq!(read_recording(b"WTAP\x02"), None);
        assert_eq!(read_recording(b"WTAP\x00\x00\x00"), None);
        assert_eq!(
            read_recording(b"WTAP\x00\x00\x00\x00\x00\x00\x00\x00\x00\x05\x00\x00\x00abc"),
            None
        );
    }
}
