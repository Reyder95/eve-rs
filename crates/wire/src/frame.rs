//! Cutting a TCP stream into messages.
//!
//! TCP doesn't keep messages apart. One read can return half a message, or several at once.
//! So each message is sent with its length in front of it, as a 4-byte little-endian number.

use crate::error::FrameError;

/// The client's own limit is 10 MiB, and that counts the 4 length bytes.
pub const MAX_MESSAGE_SIZE: usize = 10 * 1024 * 1024 - 4;

/// Puts the length in front of a message, ready to be sent.
pub fn frame(message: &[u8]) -> Result<Vec<u8>, FrameError> {
    if message.is_empty() || message.len() > MAX_MESSAGE_SIZE {
        return Err(FrameError::BadLength(message.len()));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&(message.len() as u32).to_le_bytes());
    out.extend_from_slice(message);

    Ok(out)
}

/// Holds bytes as they arrive from the socket, and hands back whole messages.
#[derive(Default)]
pub struct FrameBuffer {
    buffer: Vec<u8>,
}

impl FrameBuffer {
    pub fn new() -> Self {
        FrameBuffer { buffer: Vec::new() }
    }

    /// Adds bytes that just arrived.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole message, or `None` if it hasn't fully arrived yet.
    pub fn next_message(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.buffer.len() < 4 {
            return Ok(None);
        }

        let length_bytes = [
            self.buffer[0],
            self.buffer[1],
            self.buffer[2],
            self.buffer[3],
        ];
        
        let length = u32::from_le_bytes(length_bytes) as usize;

        if length == 0 || length > MAX_MESSAGE_SIZE {
            return Err(FrameError::BadLength(length));
        }

        let end = 4 + length;

        if self.buffer.len() < end {
            return Ok(None);
        }

        let message = self.buffer[4..end].to_vec();
        self.buffer.drain(..end);

        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_puts_the_length_first() {
        assert_eq!(frame(&[0x7e, 0x01]), Ok(vec![2, 0, 0, 0, 0x7e, 0x01]));
    }

    #[test]
    fn frame_refuses_bad_lengths() {
        assert_eq!(frame(&[]), Err(FrameError::BadLength(0)));

        let too_big = vec![0; MAX_MESSAGE_SIZE + 1];
        assert_eq!(
            frame(&too_big),
            Err(FrameError::BadLength(MAX_MESSAGE_SIZE + 1))
        );
    }

    #[test]
    fn a_whole_message() {
        let mut frames = FrameBuffer::new();
        frames.push(&[3, 0, 0, 0, b'a', b'b', b'c']);

        assert_eq!(frames.next_message(), Ok(Some(b"abc".to_vec())));
        assert_eq!(frames.next_message(), Ok(None));
    }

    #[test]
    fn a_message_that_arrives_one_byte_at_a_time() {
        let mut frames = FrameBuffer::new();
        let bytes = [3, 0, 0, 0, b'a', b'b', b'c'];

        for byte in &bytes[..6] {
            frames.push(&[*byte]);
            assert_eq!(frames.next_message(), Ok(None));
        }

        frames.push(&bytes[6..]);
        assert_eq!(frames.next_message(), Ok(Some(b"abc".to_vec())));
    }

    #[test]
    fn several_messages_in_one_read() {
        let mut frames = FrameBuffer::new();
        frames.push(&[1, 0, 0, 0, b'a', 2, 0, 0, 0, b'b', b'c', 3, 0]);

        assert_eq!(frames.next_message(), Ok(Some(b"a".to_vec())));
        assert_eq!(frames.next_message(), Ok(Some(b"bc".to_vec())));
        assert_eq!(frames.next_message(), Ok(None));

        frames.push(&[0, 0, b'd', b'e', b'f']);
        assert_eq!(frames.next_message(), Ok(Some(b"def".to_vec())));
    }

    #[test]
    fn bad_lengths_are_errors() {
        let mut frames = FrameBuffer::new();
        frames.push(&[0, 0, 0, 0]);
        assert_eq!(frames.next_message(), Err(FrameError::BadLength(0)));

        let mut frames = FrameBuffer::new();
        frames.push(&[0xff, 0xff, 0xff, 0xff]);
        assert_eq!(
            frames.next_message(),
            Err(FrameError::BadLength(0xffff_ffff))
        );
    }

    #[test]
    fn framed_messages_come_back_out() {
        let mut frames = FrameBuffer::new();
        frames.push(&frame(b"hello").unwrap());
        frames.push(&frame(b"world").unwrap());

        assert_eq!(frames.next_message(), Ok(Some(b"hello".to_vec())));
        assert_eq!(frames.next_message(), Ok(Some(b"world".to_vec())));
    }
}
