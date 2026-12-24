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
    BadCompression,
    NumberTooBig,
    BadHeader(u8),
    UnknownOpcode(u8),
    UnknownString(u8),
}

/// Why a message could not be framed or unframed
#[derive(Debug, Clone, PartialEq)]
pub enum FrameError {
    BadLength(usize),
}
