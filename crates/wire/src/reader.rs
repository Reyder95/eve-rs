use crate::error::DecodeError;
use crate::shared::SharedObjects;

pub struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    pub depth: usize,
    pub shared: SharedObjects,
    pub copied_values: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader {
            bytes,
            position: 0,
            depth: 0,
            shared: SharedObjects::new(),
            copied_values: 0,
        }
    }

    /// Everything that hasn't been read yet.
    pub fn rest(&self) -> &'a [u8] {
        &self.bytes[self.position..]
    }

    /// Takes the next 'count' bytes and moves past them.
    pub fn read_bytes(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        let taken = self.bytes[self.position..]
            .get(..count)
            .ok_or(DecodeError::UnexpectedEnd)?;

        self.position += count;

        Ok(taken)
    }

    /// Takes the next single byte
    pub fn read_u8(&mut self) -> Result<u8, DecodeError> {
        let byte = self.read_bytes(1)?;
        Ok(byte[0])
    }

    /// Takes the next 'N' bytes as an array, for building numbers.
    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut array = [0; N];
        array.copy_from_slice(self.read_bytes(N)?);
        Ok(array)
    }

    /// Looks at the next byte without moving past it.
    pub fn peek_u8(&self) -> Result<u8, DecodeError> {
        let taken = self
            .bytes
            .get(self.position)
            .ok_or(DecodeError::UnexpectedEnd)?;

        Ok(*taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_in_order() {
        let mut reader = Reader::new(&[10, 20, 30]);
        assert_eq!(reader.read_u8(), Ok(10));
        assert_eq!(reader.read_bytes(2), Ok(&[20, 30][..]));
    }

    #[test]
    fn reading_past_the_end_is_an_error() {
        let mut reader = Reader::new(&[10, 20]);
        assert_eq!(reader.read_bytes(3), Err(DecodeError::UnexpectedEnd));
        // A failed read doesn't move the position.
        assert_eq!(reader.read_u8(), Ok(10));
    }

    #[test]
    fn empty_input_is_an_error() {
        assert_eq!(Reader::new(&[]).read_u8(), Err(DecodeError::UnexpectedEnd));
    }
}
