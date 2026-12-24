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
pub fn read_recording(bytes: &[u8]) -> Option<Vec<Record>> {
    if !bytes.starts_with(MAGIC) {
        return None;
    }

    let mut cursor = Cursor {
        bytes,
        position: MAGIC.len(),
    };
    let mut records = Vec::new();

    while !cursor.is_at_end() {
        let direction = match cursor.read_u8()? {
            0 => Direction::ToServer,
            1 => Direction::ToClient,
            _ => return None,
        };

        let millis = cursor.read_u64()?;
        let length = cursor.read_u32()? as usize;
        let message = cursor.read_bytes(length)?.to_vec();

        records.push(Record {
            direction,
            millis,
            message,
        });
    }

    Some(records)
}

/// Reads through a recording from the front. Each read returns `None` if the file runs out.
struct Cursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn is_at_end(&self) -> bool {
        self.position >= self.bytes.len()
    }

    fn read_bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        if count > self.bytes.len() - self.position {
            return None;
        }

        let start = self.position;
        self.position += count;

        Some(&self.bytes[start..self.position])
    }

    fn read_u8(&mut self) -> Option<u8> {
        let bytes = self.read_bytes(1)?;
        Some(bytes[0])
    }

    fn read_u32(&mut self) -> Option<u32> {
        let bytes = self.read_bytes(4)?;
        let mut array = [0_u8; 4];
        array.copy_from_slice(bytes);

        Some(u32::from_le_bytes(array))
    }

    fn read_u64(&mut self) -> Option<u64> {
        let bytes = self.read_bytes(8)?;
        let mut array = [0_u8; 8];
        array.copy_from_slice(bytes);

        Some(u64::from_le_bytes(array))
    }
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
