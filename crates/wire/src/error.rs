/// Why some bytes could not be decoded
#[derive(Debug, Clone, PartialEq)]
pub enum DecodeError {
    UnexpectedEnd,
    InvalidText,
    InvalidObjectName,
    TooDeep,
    BadPackedRow,
    BadSharedTable,
    BadReference,
    TooBig,
    BadHeader(u8),
    UnknownOpcode(u8),
    UnknownString(u8),
}
