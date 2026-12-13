//! Decodes EVE's marshal format into a 'PyValue'

use crate::error::DecodeError;
use crate::opcode;
use crate::reader::Reader;
use crate::value::PyValue;

/// Decodes a complete message. Marshal header, then the value
pub fn decode(bytes: &[u8]) -> Result<PyValue, DecodeError> {
    let mut reader = Reader::new(bytes);

    // Checks if it is EVE Marshal before proceeding
    let header = reader.read_u8()?;

    if header != opcode::MARSHAL_HEADER {
        return Err(DecodeError::BadHeader(header));
    }

    reader.read_bytes(4)?; // Shared object count, not supported yet

    decode_value(&mut reader)
}

fn decode_value(reader: &mut Reader) -> Result<PyValue, DecodeError> {
    let value = match reader.read_u8()? {
        opcode::PY_NONE => PyValue::PyNone,
        opcode::PY_SIGNED_SHORT => {
            PyValue::PyInteger(i16::from_le_bytes(reader.read_array()?).into())
        }
        opcode::PY_TRUE => PyValue::PyBool(true),
        opcode::PY_FALSE => PyValue::PyBool(false),
        opcode::PY_MINUS_ONE => PyValue::PyInteger(-1),
        opcode::PY_ZERO_INTEGER => PyValue::PyInteger(0),
        opcode::PY_ONE_INTEGER => PyValue::PyInteger(1),
        opcode::PY_BYTE => PyValue::PyInteger(i8::from_le_bytes(reader.read_array()?).into()),
        opcode::PY_LONG => PyValue::PyInteger(i32::from_le_bytes(reader.read_array()?).into()),
        opcode::PY_LONG_LONG => PyValue::PyInteger(i64::from_le_bytes(reader.read_array()?)),
        opcode::PY_ZERO_REAL => PyValue::PyFloat(0.0),
        opcode::PY_REAL => PyValue::PyFloat(f64::from_le_bytes(reader.read_array()?)),
        opcode::PY_EMPTY_STRING => PyValue::PyString(Vec::new()),
        opcode::PY_CHAR_STRING => PyValue::PyString(reader.read_bytes(1)?.to_vec()),
        opcode::PY_SHORT_STRING => {
            let length = reader.read_u8()?;
            PyValue::PyString(reader.read_bytes(length.into())?.to_vec())
        }
        opcode::PY_LONG_STRING => {
            let size = read_size(reader)?;
            PyValue::PyString(reader.read_bytes(size)?.to_vec())
        }
        opcode::PY_EMPTY_W_STRING => PyValue::PyUnicodeString("".to_string()),
        opcode::PY_W_STRING_UTF8 => {
            let size = read_size(reader)?;
            PyValue::PyUnicodeString(decode_utf8(reader.read_bytes(size)?)?)
        }
        opcode::PY_W_STRING_UCS2_CHAR => {
            PyValue::PyUnicodeString(decode_ucs2(reader.read_bytes(2)?)?)
        }
        opcode::PY_W_STRING_UCS2 => {
            let size = read_size(reader)?;
            PyValue::PyUnicodeString(decode_ucs2(reader.read_bytes(size * 2)?)?) // Twice as many bytes because it counts characters
        }
        unknown => return Err(DecodeError::UnknownOpcode(unknown)),
    };

    Ok(value)
}

fn decode_utf8(bytes: &[u8]) -> Result<String, DecodeError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError::InvalidText)
}

fn decode_ucs2(bytes: &[u8]) -> Result<String, DecodeError> {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16(&units).map_err(|_| DecodeError::InvalidText)
}

fn read_size(reader: &mut Reader) -> Result<usize, DecodeError> {
    let byte = reader.read_u8()?;

    if byte == 0xff {
        Ok(u32::from_le_bytes(reader.read_array()?) as usize)
    } else {
        Ok(byte.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::encode;

    fn assert_round_trip(value: PyValue) {
        assert_eq!(decode(&encode(&value)), Ok(value));
    }

    #[test]
    fn none_and_booleans() {
        assert_round_trip(PyValue::PyNone);
        assert_round_trip(PyValue::PyBool(true));
        assert_round_trip(PyValue::PyBool(false));
    }

    #[test]
    fn integers() {
        for number in [
            -1,
            0,
            1,
            5,
            127,
            -128,
            128,
            -300,
            32_768,
            -40_000,
            i64::MAX,
            i64::MIN,
        ] {
            assert_round_trip(PyValue::PyInteger(number));
        }
    }

    #[test]
    fn floats() {
        for number in [0.0, 1.0, -1.5, 1e300] {
            assert_round_trip(PyValue::PyFloat(number));
        }
    }

    #[test]
    fn bad_input_is_an_error() {
        assert_eq!(decode(&[]), Err(DecodeError::UnexpectedEnd));
        assert_eq!(decode(&[0x00]), Err(DecodeError::BadHeader(0x00)));
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x3f]),
            Err(DecodeError::UnknownOpcode(0x3f))
        );
        // Says a 4-byte number follows, but only 2 bytes do.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x04, 1, 2]),
            Err(DecodeError::UnexpectedEnd)
        );
    }

    #[test]
    fn byte_strings() {
        for length in [0, 1, 2, 254, 255, 256, 300] {
            assert_round_trip(PyValue::PyString(vec![b'x'; length]));
        }
    }

    #[test]
    fn unicode_strings() {
        for text in ["", "a", "é", "Jita IV - Moon 4", "日本語"] {
            assert_round_trip(PyValue::PyUnicodeString(text.to_string()));
        }
        assert_round_trip(PyValue::PyUnicodeString("é".repeat(200)));
    }

    #[test]
    fn older_unicode_forms() {
        let hi = PyValue::PyUnicodeString("hi".to_string());
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x12, 2, b'h', 0, b'i', 0]),
            Ok(hi)
        );

        let e_acute = PyValue::PyUnicodeString("é".to_string());
        assert_eq!(decode(&[0x7e, 0, 0, 0, 0, 0x29, 0xe9, 0]), Ok(e_acute));
    }

    #[test]
    fn bad_strings_are_errors() {
        // Says 5 bytes follow, but only 2 do.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x10, 5, b'a', b'b']),
            Err(DecodeError::UnexpectedEnd)
        );
        // 0xff is never valid in UTF-8.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x2e, 1, 0xff]),
            Err(DecodeError::InvalidText)
        );
    }
}
