/// Why some bytes could not be decoded
#[derive(Debug, Clone, PartialEq)]
pub enum DecodeError {
    UnexpectedEnd,
    BadHeader(u8),
    UnknownOpcode(u8),
}
