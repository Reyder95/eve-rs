//! Encodes a 'PyValue' into EVE's marshal format.
//!
//! Each value is written as an opcode, followed by its data if it has any.

use crate::opcode;
use crate::value::PyValue;

/// Encodes a complete message. Marhshal header, then the value
pub fn encode(value: &PyValue) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(opcode::MARSHAL_HEADER);
    out.extend_from_slice(&0_u32.to_le_bytes());
    encode_value(value, &mut out);
    out
}

fn encode_value(value: &PyValue, out: &mut Vec<u8>) {
    match value {
        PyValue::PyNone => out.push(opcode::PY_NONE),
        PyValue::PyBool(flag) => {
            if *flag {
                out.push(opcode::PY_TRUE)
            } else {
                out.push(opcode::PY_FALSE)
            }
        }
        PyValue::PyInteger(integer) => {
            if *integer == -1 {
                out.push(opcode::PY_MINUS_ONE);
            } else if *integer == 0 {
                out.push(opcode::PY_ZERO_INTEGER);
            } else if *integer == 1 {
                out.push(opcode::PY_ONE_INTEGER);
            } else if let Ok(small) = i8::try_from(*integer) {
                out.push(opcode::PY_BYTE);
                out.extend_from_slice(&small.to_le_bytes());
            } else if let Ok(medium) = i16::try_from(*integer) {
                out.push(opcode::PY_SIGNED_SHORT);
                out.extend_from_slice(&medium.to_le_bytes());
            } else if let Ok(large) = i32::try_from(*integer) {
                out.push(opcode::PY_LONG);
                out.extend_from_slice(&large.to_le_bytes());
            } else {
                out.push(opcode::PY_LONG_LONG);
                out.extend_from_slice(&integer.to_le_bytes());
            }
        }
        PyValue::PyFloat(float) => {
            if *float == 0.0 {
                out.push(opcode::PY_ZERO_REAL);
            } else {
                out.push(opcode::PY_REAL);
                out.extend_from_slice(&float.to_le_bytes());
            }
        }
        PyValue::PyString(string) => {
            if string.is_empty() {
                out.push(opcode::PY_EMPTY_STRING);
            } else if string.len() == 1 {
                out.push(opcode::PY_CHAR_STRING);
                out.push(string[0]);
            } else if string.len() < 256 {
                out.push(opcode::PY_SHORT_STRING);
                out.push(string.len() as u8);
                out.extend_from_slice(string);
            } else {
                out.push(opcode::PY_LONG_STRING);
                encode_size(string.len(), out);
                out.extend_from_slice(string);
            }
        }
        PyValue::PyUnicodeString(unicode_string) => {
            if unicode_string.is_empty() {
                out.push(opcode::PY_EMPTY_W_STRING);
            } else {
                out.push(opcode::PY_W_STRING_UTF8);
                encode_size(unicode_string.len(), out);
                out.extend_from_slice(unicode_string.as_bytes());
            }
        }
        PyValue::PyTuple(vec) => {
            if vec.is_empty() {
                out.push(opcode::PY_EMPTY_TUPLE);
            } else if vec.len() == 1 {
                out.push(opcode::PY_ONE_TUPLE);
                encode_value(&vec[0], out);
            } else if vec.len() == 2 {
                out.push(opcode::PY_TWO_TUPLE);
                for item in vec {
                    encode_value(item, out);
                }
            } else {
                out.push(opcode::PY_TUPLE);
                encode_size(vec.len(), out);
                for item in vec {
                    encode_value(item, out);
                }
            }
        }
        PyValue::PyList(list) => {
            if list.is_empty() {
                out.push(opcode::PY_EMPTY_LIST);
            } else if list.len() == 1 {
                out.push(opcode::PY_ONE_LIST);
                encode_value(&list[0], out);
            } else {
                out.push(opcode::PY_LIST);
                encode_size(list.len(), out);
                for item in list {
                    encode_value(item, out);
                }
            }
        }
        PyValue::PyDict(dict) => {
            out.push(opcode::PY_DICT);
            encode_size(dict.len(), out);
            for item in dict {
                encode_value(&item.1, out);
                encode_value(&item.0, out);
            }
        }
    }
}

/// Writes a length: one byte if it's under 255, otherwise "0xff" and then a 4-byte length.
fn encode_size(size: usize, out: &mut Vec<u8>) {
    if size < 255 {
        out.push(size as u8);
    } else {
        out.push(0xff);
        out.extend_from_slice(&(size as u32).to_le_bytes()); // We convert size to a u32 which is a size of 4 bytes. Which forcibly attaches 4 bytes to this output.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(value: PyValue) -> Vec<u8> {
        let mut out = Vec::new();
        encode_value(&value, &mut out);
        out
    }

    #[test]
    fn none_and_booleans() {
        assert_eq!(encoded(PyValue::PyNone), [0x01]);
        assert_eq!(encoded(PyValue::PyBool(true)), [0x1f]);
        assert_eq!(encoded(PyValue::PyBool(false)), [0x20]);
    }

    #[test]
    fn integers_use_the_smallest_form() {
        let cases: [(i64, &[u8]); 11] = [
            (-1, &[0x07]),
            (0, &[0x08]),
            (1, &[0x09]),
            (5, &[0x06, 0x05]),
            (127, &[0x06, 0x7f]),
            (-128, &[0x06, 0x80]),
            (128, &[0x05, 0x80, 0x00]),
            (300, &[0x05, 0x2c, 0x01]),
            (32_768, &[0x04, 0x00, 0x80, 0x00, 0x00]),
            (2_147_483_647, &[0x04, 0xff, 0xff, 0xff, 0x7f]),
            (2_147_483_648, &[0x03, 0, 0, 0, 0x80, 0, 0, 0, 0]),
        ];

        for (number, expected) in cases {
            assert_eq!(
                encoded(PyValue::PyInteger(number)),
                expected,
                "encoding {number}"
            )
        }
    }

    #[test]
    fn floats_stay_floats() {
        assert_eq!(encoded(PyValue::PyFloat(0.0)), [0x0b]);
        assert_eq!(
            encoded(PyValue::PyFloat(1.0)),
            [0x0a, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f]
        );
        assert_eq!(
            encoded(PyValue::PyFloat(1.5)),
            [0x0a, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f]
        );
    }

    #[test]
    fn byte_strings() {
        assert_eq!(encoded(PyValue::PyString(b"".to_vec())), [0x0e]);
        assert_eq!(encoded(PyValue::PyString(b"a".to_vec())), [0x0f, b'a']);
        assert_eq!(
            encoded(PyValue::PyString(b"abc".to_vec())),
            [0x10, 3, b'a', b'b', b'c']
        );

        let long = encoded(PyValue::PyString(vec![b'x'; 300]));
        assert_eq!(long[..6], [0x13, 0xff, 0x2c, 0x01, 0, 0]);
        assert_eq!(long.len(), 306);
    }

    #[test]
    fn unicode_strings() {
        assert_eq!(encoded(PyValue::PyUnicodeString(String::new())), [0x28]);
        assert_eq!(
            encoded(PyValue::PyUnicodeString("é".to_string())),
            [0x2e, 2, 0xc3, 0xa9]
        );
    }

    #[test]
    fn message_starts_with_the_header() {
        assert_eq!(encode(&PyValue::PyNone), [0x7e, 0, 0, 0, 0, 0x01]);
    }

    #[test]
    fn tuples() {
        use PyValue::*;
        assert_eq!(encoded(PyTuple(vec![])), [0x24]);
        assert_eq!(encoded(PyTuple(vec![PyInteger(5)])), [0x25, 0x06, 5]);
        assert_eq!(
            encoded(PyTuple(vec![PyInteger(5), PyNone])),
            [0x2c, 0x06, 5, 0x01]
        );
        assert_eq!(
            encoded(PyTuple(vec![
                PyInteger(5),
                PyString(b"abc".to_vec()),
                PyNone
            ])),
            [0x14, 3, 0x06, 5, 0x10, 3, b'a', b'b', b'c', 0x01]
        );
    }

    #[test]
    fn lists() {
        use PyValue::*;
        assert_eq!(encoded(PyList(vec![])), [0x26]);
        assert_eq!(encoded(PyList(vec![PyInteger(5)])), [0x27, 0x06, 5]);
        assert_eq!(
            encoded(PyList(vec![PyInteger(1), PyInteger(0)])),
            [0x15, 2, 0x09, 0x08]
        );
    }

    #[test]
    fn dicts_write_the_value_before_the_key() {
        use PyValue::*;
        assert_eq!(encoded(PyDict(vec![])), [0x16, 0]);
        assert_eq!(
            encoded(PyDict(vec![(PyString(b"a".to_vec()), PyInteger(5))])),
            [0x16, 1, 0x06, 5, 0x0f, b'a']
        );
    }

    #[test]
    fn values_can_be_nested() {
        use PyValue::*;
        assert_eq!(
            encoded(PyTuple(vec![PyList(vec![PyInteger(1)])])),
            [0x25, 0x27, 0x09]
        );
    }
}
