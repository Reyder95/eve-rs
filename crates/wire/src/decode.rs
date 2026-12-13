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
        unknown => return Err(DecodeError::UnknownOpcode(unknown)),
    };

    Ok(value)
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
}
