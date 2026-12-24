//! Opcodes for EVE's marshal format
//!
//! Each value starts with one of these bytes, which says what follows it

#![allow(dead_code)] // Remove once the decoder uses the rest

pub const PY_NONE: u8 = 0x01;
pub const PY_TOKEN: u8 = 0x02;
pub const PY_LONG_LONG: u8 = 0x03; // int64
pub const PY_LONG: u8 = 0x04; // int32
pub const PY_SIGNED_SHORT: u8 = 0x05; // int16
pub const PY_BYTE: u8 = 0x06; // int8
pub const PY_MINUS_ONE: u8 = 0x07;
pub const PY_ZERO_INTEGER: u8 = 0x08;
pub const PY_ONE_INTEGER: u8 = 0x09;
pub const PY_REAL: u8 = 0x0a; // float64
pub const PY_ZERO_REAL: u8 = 0x0b;
pub const PY_BUFFER: u8 = 0x0d;
pub const PY_EMPTY_STRING: u8 = 0x0e;
pub const PY_CHAR_STRING: u8 = 0x0f;
pub const PY_SHORT_STRING: u8 = 0x10;
pub const PY_STRING_TABLE_ITEM: u8 = 0x11;
pub const PY_W_STRING_UCS2: u8 = 0x12;
pub const PY_LONG_STRING: u8 = 0x13;
pub const PY_TUPLE: u8 = 0x14;
pub const PY_LIST: u8 = 0x15;
pub const PY_DICT: u8 = 0x16;
pub const PY_OBJECT: u8 = 0x17;
pub const PY_SUB_STRUCT: u8 = 0x19;
pub const PY_SAVED_STREAM_ELEMENT: u8 = 0x1b;
pub const PY_CHECKSUMED_STREAM: u8 = 0x1c;
pub const PY_TRUE: u8 = 0x1f;
pub const PY_FALSE: u8 = 0x20;
pub const C_PICKED: u8 = 0x21;
pub const PY_OBJECT_EX1: u8 = 0x22;
pub const PY_OBJECT_EX2: u8 = 0x23;
pub const PY_EMPTY_TUPLE: u8 = 0x24;
pub const PY_ONE_TUPLE: u8 = 0x25;
pub const PY_EMPTY_LIST: u8 = 0x26;
pub const PY_ONE_LIST: u8 = 0x27;
pub const PY_EMPTY_W_STRING: u8 = 0x28;
pub const PY_W_STRING_UCS2_CHAR: u8 = 0x29;
pub const PY_PACKED_ROW: u8 = 0x2a;
pub const PY_SUB_STREAM: u8 = 0x2b;
pub const PY_TWO_TUPLE: u8 = 0x2c;
pub const PACKED_TERMINATOR: u8 = 0x2d;
pub const PY_W_STRING_UTF8: u8 = 0x2e;
pub const PY_VAR_INTEGER: u8 = 0x2f;
pub const MARSHAL_HEADER: u8 = 0x7e;

pub const SAVE_FLAG: u8 = 0x40;
pub const OPCODE_MASK: u8 = 0x3f;
