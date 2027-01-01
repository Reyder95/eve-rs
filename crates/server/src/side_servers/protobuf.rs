//! Protocol Buffers, the format of the messages on the public gateway.
//!
//! A message is a list of numbered fields. Each field starts with a key, which holds the field's
//! number and the kind of value that follows. The names of the fields aren't sent.

/// The kinds of value, from the last 3 bits of the key.
const NUMBER: u64 = 0;
const EIGHT_BYTES: u64 = 1;
const BYTES: u64 = 2;
const FOUR_BYTES: u64 = 5;

/// A field's value. Text and nested messages are both sent as bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Number(u64),
    Bytes(Vec<u8>),
}

/// The fields of a message that was received.
#[derive(Debug, PartialEq)]
pub struct Fields(Vec<(u64, Value)>);

impl Fields {
    /// `None` if the message is damaged.
    pub fn read(message: &[u8]) -> Option<Fields> {
        let mut rest = message;
        let mut fields = Vec::new();

        while !rest.is_empty() {
            let key = take_number(&mut rest)?;
            let field = key >> 3;

            match key & 0b111 {
                NUMBER => {
                    let number = take_number(&mut rest)?;
                    fields.push((field, Value::Number(number)));
                }
                BYTES => {
                    let length = take_number(&mut rest)?;
                    let bytes = take_bytes(&mut rest, length)?;
                    fields.push((field, Value::Bytes(bytes.to_vec())));
                }
                // No message read here uses these two, so their values are skipped
                EIGHT_BYTES => {
                    take_bytes(&mut rest, 8)?;
                }
                FOUR_BYTES => {
                    take_bytes(&mut rest, 4)?;
                }
                _ => return None,
            }
        }

        Some(Fields(fields))
    }

    /// The number in `field`. A field that wasn't sent counts as 0, as the format defines.
    pub fn number(&self, field: u64) -> u64 {
        match self.find(field) {
            Some(Value::Number(number)) => *number,
            Some(Value::Bytes(_)) => 0,
            None => 0,
        }
    }

    /// The bytes in `field`. A field that wasn't sent counts as empty, as the format defines.
    pub fn bytes(&self, field: u64) -> &[u8] {
        match self.find(field) {
            Some(Value::Bytes(bytes)) => bytes,
            Some(Value::Number(_)) => &[],
            None => &[],
        }
    }

    /// The message nested in `field`.
    pub fn message(&self, field: u64) -> Option<Fields> {
        Fields::read(self.bytes(field))
    }

    /// The text in `field`.
    pub fn text(&self, field: u64) -> String {
        String::from_utf8_lossy(self.bytes(field)).into_owned()
    }

    /// Every message nested in `field`, for a field that holds a list.
    pub fn messages(&self, field: u64) -> Option<Vec<Fields>> {
        let mut messages = Vec::new();

        for (number, value) in &self.0 {
            if *number != field {
                continue;
            }

            if let Value::Bytes(bytes) = value {
                let message = Fields::read(bytes)?;
                messages.push(message);
            }
        }

        Some(messages)
    }

    /// If a field was sent more than once, the last one counts.
    fn find(&self, field: u64) -> Option<&Value> {
        let mut found = None;

        for (number, value) in &self.0 {
            if *number == field {
                found = Some(value);
            }
        }

        found
    }
}

/// Numbers are sent 7 bits to a byte, smallest first. The top bit says whether more follow.
fn take_number(rest: &mut &[u8]) -> Option<u64> {
    let mut number = 0;

    for position in 0..10 {
        let byte = take_bytes(rest, 1)?[0];
        number |= u64::from(byte & 0x7f) << (position * 7);

        if byte & 0x80 == 0 {
            return Some(number);
        }
    }

    None
}

fn take_bytes<'a>(rest: &mut &'a [u8], length: u64) -> Option<&'a [u8]> {
    let length = usize::try_from(length).ok()?;

    if rest.len() < length {
        return None;
    }

    let (taken, left) = rest.split_at(length);
    *rest = left;

    Some(taken)
}

/// A message being written.
#[derive(Default)]
pub struct Message(Vec<u8>);

impl Message {
    pub fn new() -> Message {
        Message::default()
    }

    pub fn number(mut self, field: u64, value: u64) -> Message {
        self.put_number(field << 3 | NUMBER);
        self.put_number(value);
        self
    }

    /// Bytes, text or a nested message.
    pub fn bytes(mut self, field: u64, value: &[u8]) -> Message {
        self.put_number(field << 3 | BYTES);
        self.put_number(value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }

    fn put_number(&mut self, value: u64) {
        let mut left = value;

        while left >= 0x80 {
            self.0.push(left as u8 | 0x80);
            left >>= 7;
        }

        self.0.push(left as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_written_as_the_format_defines() {
        // The two examples in the format's own documentation
        assert_eq!(Message::new().number(1, 150).finish(), [0x08, 0x96, 0x01]);

        let text = Message::new().bytes(2, b"testing").finish();
        assert_eq!(text, b"\x12\x07testing");
    }

    #[test]
    fn a_written_message_reads_back() {
        let inner = Message::new().number(1, 1_000_000_000_001).finish();
        let message = Message::new().bytes(1, &inner).number(3, u64::MAX).finish();

        let fields = Fields::read(&message).unwrap();

        assert_eq!(fields.message(1).unwrap().number(1), 1_000_000_000_001);
        assert_eq!(fields.number(3), u64::MAX);
    }

    #[test]
    fn a_list_has_every_message_in_its_field() {
        let first = Message::new().number(1, 10).finish();
        let second = Message::new().number(1, 20).finish();

        let message = Message::new()
            .bytes(2, &first)
            .bytes(1, b"between")
            .bytes(2, &second)
            .finish();

        let messages = Fields::read(&message).unwrap().messages(2).unwrap();

        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].number(1), 10);
        assert_eq!(messages[1].number(1), 20);
    }

    #[test]
    fn a_field_that_was_not_sent_is_empty() {
        let fields = Fields::read(&[]).unwrap();

        assert_eq!(fields.number(1), 0);
        assert!(fields.bytes(2).is_empty());
        assert_eq!(fields.messages(3).unwrap(), []);
    }

    #[test]
    fn fixed_size_values_are_skipped() {
        let message = [0x09, 1, 2, 3, 4, 5, 6, 7, 8, 0x15, 1, 2, 3, 4, 0x18, 7];

        assert_eq!(Fields::read(&message).unwrap().number(3), 7);
    }

    #[test]
    fn a_damaged_message_is_refused() {
        // Bytes shorter than their length, a number that never ends, and an unknown kind
        assert_eq!(Fields::read(&[0x12, 0x07, b't']), None);
        assert_eq!(Fields::read(&[0xff; 11]), None);
        assert_eq!(Fields::read(&[0x0f]), None);
    }
}
