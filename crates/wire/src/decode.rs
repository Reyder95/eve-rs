//! Decodes EVE's marshal format into a 'PyValue'

use crate::error::DecodeError;
use crate::reader::Reader;
use crate::string_table;
use crate::value::PyValue;
use crate::zero_compression;
use crate::{opcode, packed_row};

/// How many values may be nested inside each other.
const MAX_DEPTH: usize = 100;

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
    if reader.depth > MAX_DEPTH {
        return Err(DecodeError::TooDeep);
    }

    reader.depth += 1;

    let result = decode_by_opcode(reader);

    reader.depth -= 1;

    result
}

fn decode_by_opcode(reader: &mut Reader) -> Result<PyValue, DecodeError> {
    let value = match reader.read_u8()? {
        opcode::PY_NONE => PyValue::PyNone,

        // Booleans
        opcode::PY_TRUE => PyValue::PyBool(true),
        opcode::PY_FALSE => PyValue::PyBool(false),

        // Integers
        opcode::PY_MINUS_ONE => PyValue::PyInteger(-1),
        opcode::PY_ZERO_INTEGER => PyValue::PyInteger(0),
        opcode::PY_ONE_INTEGER => PyValue::PyInteger(1),
        opcode::PY_BYTE => PyValue::PyInteger(i8::from_le_bytes(reader.read_array()?).into()),
        opcode::PY_SIGNED_SHORT => {
            PyValue::PyInteger(i16::from_le_bytes(reader.read_array()?).into())
        }
        opcode::PY_LONG => PyValue::PyInteger(i32::from_le_bytes(reader.read_array()?).into()),
        opcode::PY_LONG_LONG => PyValue::PyInteger(i64::from_le_bytes(reader.read_array()?)),

        // Floats
        opcode::PY_ZERO_REAL => PyValue::PyFloat(0.0),
        opcode::PY_REAL => PyValue::PyFloat(f64::from_le_bytes(reader.read_array()?)),

        // Strings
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
        opcode::PY_STRING_TABLE_ITEM => {
            let index = reader.read_u8()?;
            PyValue::PyString(
                string_table::string_at(index)
                    .ok_or(DecodeError::UnknownString(index))?
                    .to_vec(),
            )
        }
        // Unicode Strings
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
        opcode::PY_TOKEN => {
            let size = read_size(reader)?;

            PyValue::PyToken(decode_utf8(reader.read_bytes(size)?)?)
        }

        // Tuples
        opcode::PY_EMPTY_TUPLE => PyValue::PyTuple(Vec::new()),
        opcode::PY_ONE_TUPLE => PyValue::PyTuple(read_items(reader, 1)?),
        opcode::PY_TWO_TUPLE => PyValue::PyTuple(read_items(reader, 2)?),
        opcode::PY_TUPLE => {
            let size = read_size(reader)?;
            PyValue::PyTuple(read_items(reader, size)?)
        }

        // Lists
        opcode::PY_EMPTY_LIST => PyValue::PyList(Vec::new()),
        opcode::PY_ONE_LIST => PyValue::PyList(read_items(reader, 1)?),
        opcode::PY_LIST => {
            let size = read_size(reader)?;
            PyValue::PyList(read_items(reader, size)?)
        }

        // Dict
        opcode::PY_DICT => {
            let size = read_size(reader)?;
            let mut dict: Vec<(PyValue, PyValue)> = Vec::new();

            for _ in 0..size {
                let value = decode_value(reader)?;
                let key = decode_value(reader)?;

                dict.push((key, value))
            }

            PyValue::PyDict(dict)
        }

        // Object
        opcode::PY_OBJECT => {
            let name = match decode_value(reader)? {
                PyValue::PyString(bytes) => decode_utf8(&bytes)?,
                _ => return Err(DecodeError::InvalidObjectName),
            };

            let args = Box::new(decode_value(reader)?);

            PyValue::PyObject { name, args }
        }
        opcode::PY_OBJECT_EX1 => decode_object_ex(reader, false)?,
        opcode::PY_OBJECT_EX2 => decode_object_ex(reader, true)?,
        opcode::PY_PACKED_ROW => decode_packed_row(reader)?,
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

fn decode_object_ex(reader: &mut Reader, is_ex2: bool) -> Result<PyValue, DecodeError> {
    let header = Box::new(decode_value(reader)?);

    let mut list = Vec::new();

    while reader.peek_u8()? != opcode::PACKED_TERMINATOR {
        list.push(decode_value(reader)?);
    }

    reader.read_u8()?;

    let mut dict: Vec<(PyValue, PyValue)> = Vec::new();

    while reader.peek_u8()? != opcode::PACKED_TERMINATOR {
        let key = decode_value(reader)?;
        let value = decode_value(reader)?;

        dict.push((key, value));
    }

    reader.read_u8()?;

    Ok(PyValue::PyObjectEx {
        is_ex2,
        header,
        list,
        dict,
    })
}

fn decode_packed_row(reader: &mut Reader) -> Result<PyValue, DecodeError> {
    let descriptor = decode_value(reader)?;
    let columns =
        packed_row::columns_from_descriptor(&descriptor).ok_or(DecodeError::BadPackedRow)?;
    let size = read_size(reader)?;
    let packed = reader.read_bytes(size)?;
    let decompressed = zero_compression::decompress(packed, packed_row::expected_length(&columns));
    let mut values = packed_row::unpack(&columns, &decompressed);

    for index in packed_row::layout(&columns) {
        let size = columns[index].db_type.size_bits();

        if size == 0 {
            values[index] = decode_value(reader)?;
        }
    }

    Ok(PyValue::PyPackedRow { columns, values })
}

fn read_size(reader: &mut Reader) -> Result<usize, DecodeError> {
    let byte = reader.read_u8()?;

    if byte == 0xff {
        Ok(u32::from_le_bytes(reader.read_array()?) as usize)
    } else {
        Ok(byte.into())
    }
}

fn read_items(reader: &mut Reader, count: usize) -> Result<Vec<PyValue>, DecodeError> {
    let mut items = Vec::new();
    for _ in 0..count {
        items.push(decode_value(reader)?);
    }

    Ok(items)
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

    #[test]
    fn tuples_and_lists() {
        for count in [0, 1, 2, 3, 300] {
            assert_round_trip(PyValue::PyTuple(vec![PyValue::PyInteger(5); count]));
            assert_round_trip(PyValue::PyList(vec![PyValue::PyInteger(5); count]));
        }
    }

    /// A value that uses every kind of container.
    fn nested_example() -> PyValue {
        use PyValue::*;
        PyObject {
            name: "util.KeyVal".to_string(),
            args: Box::new(PyDict(vec![
                (
                    PyString(b"name".to_vec()),
                    PyUnicodeString("Jita".to_string()),
                ),
                (
                    PyInteger(7),
                    PyTuple(vec![PyList(vec![PyFloat(1.0)]), PyNone]),
                ),
            ])),
        }
    }

    #[test]
    fn dicts_and_objects() {
        assert_round_trip(PyValue::PyDict(vec![]));
        assert_round_trip(nested_example());
    }

    #[test]
    fn a_message_cut_short_is_always_an_error() {
        let bytes = encode(&nested_example());
        for length in 0..bytes.len() {
            assert_eq!(decode(&bytes[..length]), Err(DecodeError::UnexpectedEnd));
        }
    }

    #[test]
    fn object_names_must_be_strings() {
        let bytes = [0x7e, 0, 0, 0, 0, 0x17, 0x01, 0x01];
        assert_eq!(decode(&bytes), Err(DecodeError::InvalidObjectName));
    }

    #[test]
    fn nesting_too_deep_is_an_error() {
        let mut bytes = vec![0x7e, 0, 0, 0, 0];
        bytes.extend_from_slice(&[0x25; 100_000]);
        assert_eq!(decode(&bytes), Err(DecodeError::TooDeep));
    }

    #[test]
    fn sensible_nesting_is_fine() {
        let mut value = PyValue::PyNone;
        for _ in 0..50 {
            value = PyValue::PyTuple(vec![value]);
        }
        assert_round_trip(value);
    }

    #[test]
    fn random_garbage_never_crashes() {
        let mut number: u32 = 1;
        for _ in 0..100_000 {
            let mut bytes = vec![0x7e, 0, 0, 0, 0];
            for _ in 0..40 {
                number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Keep to 0-63 so most bytes are real opcodes.
                bytes.push((number >> 24) as u8 % 64);
            }
            let _ = decode(&bytes);
        }
    }

    #[test]
    fn strings_from_the_table() {
        assert_round_trip(PyValue::PyString(b"charID".to_vec()));
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x11, 250]),
            Err(DecodeError::UnknownString(250))
        );
    }

    #[test]
    fn tokens_and_extended_objects() {
        use PyValue::*;
        assert_round_trip(PyToken("blue.DBRowDescriptor".to_string()));
        for is_ex2 in [false, true] {
            assert_round_trip(PyObjectEx {
                is_ex2,
                header: Box::new(PyTuple(vec![PyToken("foo.Bar".to_string())])),
                list: vec![PyInteger(1), PyNone],
                dict: vec![(PyString(b"ab".to_vec()), PyInteger(7))],
            });
        }
    }

    #[test]
    fn extended_object_without_its_end_marker() {
        // Header (), then one list item, then the message ends.
        let bytes = [0x7e, 0, 0, 0, 0, 0x22, 0x24, 0x09];
        assert_eq!(decode(&bytes), Err(DecodeError::UnexpectedEnd));
    }
}
