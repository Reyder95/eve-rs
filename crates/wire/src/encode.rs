//! Encodes a 'PyValue' into EVE's marshal format.
//!
//! Each value is written as an opcode, followed by its data if it has any.

use crate::opcode;
use crate::packed_row::{self, Column, VirtualColumn};
use crate::shared::{self, SharedDescriptors};
use crate::string_table;
use crate::value::PyValue;
use crate::zero_compression;

/// Encodes a complete message. Marhshal header, then the value
pub fn encode(value: &PyValue) -> Vec<u8> {
    let mut out = Vec::new();
    let mut shared = SharedDescriptors::new();

    out.push(opcode::MARSHAL_HEADER);
    out.extend_from_slice(&0_u32.to_le_bytes());
    encode_value(value, &mut out, &mut shared);

    let count = (shared.count() as u32).to_le_bytes();
    out[1..5].copy_from_slice(&count);
    shared.write_table(&mut out);

    out
}

fn encode_value(value: &PyValue, out: &mut Vec<u8>, shared: &mut SharedDescriptors) {
    if shared::is_row_descriptor(value) {
        if let Some(slot) = shared.slot_of(value, out) {
            out.push(opcode::PY_SAVED_STREAM_ELEMENT);
            encode_size(slot, out);
            return;
        }

        shared.remember(value, out.len());
    }

    match value {
        PyValue::PyNone => out.push(opcode::PY_NONE),
        PyValue::PyBool(flag) => encode_bool(*flag, out),
        PyValue::PyInteger(integer) => encode_integer(*integer, out),
        PyValue::PyFloat(float) => encode_float(float, out),
        PyValue::PyString(string) => encode_string(string, out),
        PyValue::PyUnicodeString(unicode_string) => encode_unicode_string(unicode_string, out),
        PyValue::PyTuple(vec) => encode_tuple(vec, out, shared),
        PyValue::PyList(list) => encode_list(list, out, shared),
        PyValue::PyDict(dict) => encode_dict(dict, out, shared),
        PyValue::PyObject { name, args } => encode_object(name, args, out, shared),
        PyValue::PyToken(string) => encode_token(string, out),
        PyValue::PyObjectEx {
            is_ex2,
            header,
            list,
            dict,
        } => encode_object_ex(*is_ex2, header, list, dict, out, shared),
        PyValue::PyPackedRow {
            columns,
            virtual_columns,
            values,
        } => encode_packed_row(columns, virtual_columns, values, out, shared),
        PyValue::PySubStream(inner) => encode_sub_stream(inner, out),
        PyValue::PyBuffer(bytes) => encode_buffer(bytes, out),
        PyValue::PySubStruct(inner) => {
            out.push(opcode::PY_SUB_STRUCT);
            encode_value(inner, out, shared);
        }
    }
}

// Encoding helpers

// "out" is the output message, which has bytes read as "opcode|data|opcode|data".
// We determine what opcode is required, and push the data, to build an appropriate output that
// can be read back and forth between client and server

fn encode_bool(flag: bool, out: &mut Vec<u8>) {
    if flag {
        out.push(opcode::PY_TRUE)
    } else {
        out.push(opcode::PY_FALSE)
    }
}

fn encode_integer(integer: i64, out: &mut Vec<u8>) {
    if integer == -1 {
        out.push(opcode::PY_MINUS_ONE);
    } else if integer == 0 {
        out.push(opcode::PY_ZERO_INTEGER);
    } else if integer == 1 {
        out.push(opcode::PY_ONE_INTEGER);
    } else if let Ok(small) = i8::try_from(integer) {
        out.push(opcode::PY_BYTE);
        out.extend_from_slice(&small.to_le_bytes());
    } else if let Ok(medium) = i16::try_from(integer) {
        out.push(opcode::PY_SIGNED_SHORT);
        out.extend_from_slice(&medium.to_le_bytes());
    } else if let Ok(large) = i32::try_from(integer) {
        out.push(opcode::PY_LONG);
        out.extend_from_slice(&large.to_le_bytes());
    } else {
        out.push(opcode::PY_LONG_LONG);
        out.extend_from_slice(&integer.to_le_bytes());
    }
}

fn encode_float(float: &f64, out: &mut Vec<u8>) {
    if *float == 0.0 {
        out.push(opcode::PY_ZERO_REAL);
    } else {
        out.push(opcode::PY_REAL);
        out.extend_from_slice(&float.to_le_bytes());
    }
}

fn encode_string(string: &[u8], out: &mut Vec<u8>) {
    if string.is_empty() {
        out.push(opcode::PY_EMPTY_STRING);
    } else if string.len() == 1 {
        out.push(opcode::PY_CHAR_STRING);
        out.push(string[0]);
    } else if let Some(index) = string_table::index_of(string) {
        out.push(opcode::PY_STRING_TABLE_ITEM);
        out.push(index);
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

fn encode_unicode_string(unicode_string: &str, out: &mut Vec<u8>) {
    if unicode_string.is_empty() {
        out.push(opcode::PY_EMPTY_W_STRING);
    } else {
        out.push(opcode::PY_W_STRING_UTF8);
        encode_size(unicode_string.len(), out);
        out.extend_from_slice(unicode_string.as_bytes());
    }
}

fn encode_tuple(vec: &[PyValue], out: &mut Vec<u8>, shared: &mut SharedDescriptors) {
    if vec.is_empty() {
        out.push(opcode::PY_EMPTY_TUPLE);
    } else if vec.len() == 1 {
        out.push(opcode::PY_ONE_TUPLE);
    } else if vec.len() == 2 {
        out.push(opcode::PY_TWO_TUPLE);
    } else {
        out.push(opcode::PY_TUPLE);
        encode_size(vec.len(), out);
    }

    for item in vec {
        encode_value(item, out, shared);
    }
}

fn encode_list(list: &[PyValue], out: &mut Vec<u8>, shared: &mut SharedDescriptors) {
    if list.is_empty() {
        out.push(opcode::PY_EMPTY_LIST);
    } else if list.len() == 1 {
        out.push(opcode::PY_ONE_LIST);
    } else {
        out.push(opcode::PY_LIST);
        encode_size(list.len(), out);
    }

    for item in list {
        encode_value(item, out, shared);
    }
}

fn encode_dict(dict: &[(PyValue, PyValue)], out: &mut Vec<u8>, shared: &mut SharedDescriptors) {
    out.push(opcode::PY_DICT);
    encode_size(dict.len(), out);

    for (key, value) in dict {
        encode_value(value, out, shared);
        encode_value(key, out, shared);
    }
}

fn encode_object(name: &str, args: &PyValue, out: &mut Vec<u8>, shared: &mut SharedDescriptors) {
    out.push(opcode::PY_OBJECT);
    encode_string(name.as_bytes(), out);
    encode_value(args, out, shared);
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

fn encode_token(string: &str, out: &mut Vec<u8>) {
    out.push(opcode::PY_TOKEN);
    encode_size(string.len(), out);
    out.extend_from_slice(string.as_bytes());
}

fn encode_buffer(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(opcode::PY_BUFFER);
    encode_size(bytes.len(), out);
    out.extend_from_slice(bytes);
}

fn encode_object_ex(
    is_ex2: bool,
    header: &PyValue,
    list: &[PyValue],
    dict: &[(PyValue, PyValue)],
    out: &mut Vec<u8>,
    shared: &mut SharedDescriptors,
) {
    if is_ex2 {
        out.push(opcode::PY_OBJECT_EX2);
    } else {
        out.push(opcode::PY_OBJECT_EX1);
    }

    encode_value(header, out, shared);

    for item in list {
        encode_value(item, out, shared);
    }

    out.push(opcode::PACKED_TERMINATOR);

    for (key, value) in dict {
        encode_value(key, out, shared);
        encode_value(value, out, shared);
    }

    out.push(opcode::PACKED_TERMINATOR);
}

fn encode_packed_row(
    columns: &[Column],
    virtual_columns: &[VirtualColumn],
    values: &[PyValue],
    out: &mut Vec<u8>,
    shared: &mut SharedDescriptors,
) {
    let descriptor = if virtual_columns.is_empty() {
        packed_row::descriptor(columns)
    } else {
        packed_row::descriptor_with_virtual_columns(columns, virtual_columns)
    };

    out.push(opcode::PY_PACKED_ROW);
    encode_value(&descriptor, out, shared);

    let fixed = packed_row::pack(columns, values);
    let compressed = zero_compression::compress(&fixed);
    encode_size(compressed.len(), out);
    out.extend_from_slice(&compressed);

    for index in packed_row::layout(columns) {
        let column = &columns[index];
        let value = values.get(index).unwrap_or(&PyValue::PyNone);
        let size = column.db_type.size_bits();

        if size == 0 {
            encode_value(value, out, shared);
        }
    }
}

/// A whole message inside this one, with its own header and its own sharing.
fn encode_sub_stream(inner: &PyValue, out: &mut Vec<u8>) {
    let stream = encode(inner);

    out.push(opcode::PY_SUB_STREAM);
    encode_size(stream.len(), out);
    out.extend_from_slice(&stream);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::packed_row::DbType;

    fn encoded(value: PyValue) -> Vec<u8> {
        let mut out = Vec::new();
        let mut shared = SharedDescriptors::new();
        encode_value(&value, &mut out, &mut shared);
        out
    }

    fn row(name: &str, db_type: DbType, value: PyValue) -> PyValue {
        PyValue::PyPackedRow {
            columns: vec![Column {
                name: name.to_string(),
                db_type,
            }],
            virtual_columns: vec![],
            values: vec![value],
        }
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

    #[test]
    fn objects() {
        use PyValue::*;
        let object = PyObject {
            name: "util.KeyVal".to_string(),
            args: Box::new(PyDict(vec![(PyString(b"a".to_vec()), PyInteger(5))])),
        };

        let mut expected = vec![0x17, 0x10, 11];
        expected.extend_from_slice(b"util.KeyVal");
        expected.extend_from_slice(&[0x16, 1, 0x06, 5, 0x0f, b'a']);
        assert_eq!(encoded(object), expected);
    }

    #[test]
    fn known_strings_are_sent_as_a_number() {
        assert_eq!(encoded(PyValue::PyString(b"charID".to_vec())), [0x11, 15]);
    }

    #[test]
    fn tokens() {
        let mut expected = vec![0x02, 20];
        expected.extend_from_slice(b"blue.DBRowDescriptor");
        assert_eq!(
            encoded(PyValue::PyToken("blue.DBRowDescriptor".to_string())),
            expected
        );
    }

    #[test]
    fn extended_objects() {
        use PyValue::*;
        let object = PyObjectEx {
            is_ex2: false,
            header: Box::new(PyTuple(vec![
                PyToken("foo.Bar".to_string()),
                PyTuple(vec![PyInteger(5)]),
            ])),
            list: vec![PyInteger(1), PyNone],
            dict: vec![(PyString(b"ab".to_vec()), PyInteger(7))],
        };

        let mut expected = vec![0x22, 0x2c, 0x02, 7];
        expected.extend_from_slice(b"foo.Bar");
        expected.extend_from_slice(&[0x25, 0x06, 5]); // header's second item: (5,)
        expected.extend_from_slice(&[0x09, 0x01, 0x2d]); // list: 1, None, end
        expected.extend_from_slice(&[0x10, 2, b'a', b'b', 0x06, 7, 0x2d]); // dict: key, value, end
        assert_eq!(encoded(object), expected);
    }

    #[test]
    fn extended_objects_with_nothing_after_the_header() {
        use PyValue::*;
        let object = PyObjectEx {
            is_ex2: true,
            header: Box::new(PyTuple(vec![PyToken("foo.Bar".to_string())])),
            list: vec![],
            dict: vec![],
        };

        let mut expected = vec![0x23, 0x25, 0x02, 7];
        expected.extend_from_slice(b"foo.Bar");
        expected.extend_from_slice(&[0x2d, 0x2d]);
        assert_eq!(encoded(object), expected);
    }

    #[test]
    fn a_descriptor_written_once_is_not_shared() {
        let bytes = encode(&row("typeID", DbType::I4, PyValue::PyInteger(587)));

        assert_eq!(bytes[..6], [0x7e, 0, 0, 0, 0, 0x2a]);
        assert_eq!(bytes[6], 0x22);
    }

    #[test]
    fn a_rowset_writes_its_descriptor_once() {
        use PyValue::*;

        let descriptor = packed_row::descriptor(&[Column {
            name: "typeID".to_string(),
            db_type: DbType::I4,
        }]);

        let rowset = PyObjectEx {
            is_ex2: true,
            header: Box::new(PyTuple(vec![
                PyTuple(vec![PyToken(
                    "carbon.common.script.sys.crowset.CRowset".to_string(),
                )]),
                PyDict(vec![(PyString(b"header".to_vec()), descriptor)]),
            ])),
            list: vec![
                row("typeID", DbType::I4, PyInteger(587)),
                row("typeID", DbType::I4, PyInteger(588)),
            ],
            dict: vec![],
        };

        // Known-good bytes, the same ones the decoder test reads
        let expected = [
            0x7e, 0x01, 0x00, 0x00, 0x00, 0x23, 0x2c, 0x25, 0x02, 0x28, 0x63, 0x61, 0x72, 0x62,
            0x6f, 0x6e, 0x2e, 0x63, 0x6f, 0x6d, 0x6d, 0x6f, 0x6e, 0x2e, 0x73, 0x63, 0x72, 0x69,
            0x70, 0x74, 0x2e, 0x73, 0x79, 0x73, 0x2e, 0x63, 0x72, 0x6f, 0x77, 0x73, 0x65, 0x74,
            0x2e, 0x43, 0x52, 0x6f, 0x77, 0x73, 0x65, 0x74, 0x16, 0x01, 0x62, 0x2c, 0x02, 0x14,
            0x62, 0x6c, 0x75, 0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63,
            0x72, 0x69, 0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d,
            0x2d, 0x11, 0x24, 0x2a, 0x1b, 0x01, 0x03, 0xa6, 0x4b, 0x02, 0x2a, 0x1b, 0x01, 0x03,
            0xa6, 0x4c, 0x02, 0x2d, 0x2d, 0x01, 0x00, 0x00, 0x00,
        ];

        assert_eq!(encode(&rowset), expected);
        assert_eq!(decode(&expected), Ok(rowset));
    }

    #[test]
    fn slots_go_in_the_order_descriptors_are_met_again() {
        use PyValue::*;

        // Rows A, B, B, A. B is met again first, so it gets slot 1 and A gets slot 2.
        // The table lists them in the order they were first written: A, then B.
        let rows = PyList(vec![
            row("typeID", DbType::I4, PyInteger(5)),
            row("flag", DbType::Bool, PyBool(true)),
            row("flag", DbType::Bool, PyBool(false)),
            row("typeID", DbType::I4, PyInteger(6)),
        ]);

        // Known-good bytes
        let expected = [
            0x7e, 0x02, 0x00, 0x00, 0x00, 0x15, 0x04, 0x2a, 0x62, 0x2c, 0x02, 0x14, 0x62, 0x6c,
            0x75, 0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
            0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d, 0x02,
            0xb7, 0x05, 0x2a, 0x62, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75, 0x65, 0x2e, 0x44, 0x42,
            0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69, 0x70, 0x74, 0x6f, 0x72, 0x25,
            0x25, 0x2c, 0x11, 0x1d, 0x06, 0x0b, 0x2d, 0x2d, 0x02, 0x07, 0x01, 0x2a, 0x1b, 0x01,
            0x00, 0x2a, 0x1b, 0x02, 0x02, 0xb7, 0x06, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
            0x00,
        ];

        assert_eq!(encode(&rows), expected);
        assert_eq!(decode(&expected), Ok(rows));
    }

    #[test]
    fn sub_streams_match_known_good_bytes() {
        use PyValue::*;

        let simple = PySubStream(Box::new(PyTuple(vec![PyInteger(5), PyNone])));
        assert_eq!(
            encode(&simple),
            [
                0x7e, 0x00, 0x00, 0x00, 0x00, 0x2b, 0x09, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x06,
                0x05, 0x01
            ]
        );

        // The sub-stream shares the descriptor with its own rows, not with the row outside it
        let rows = PyTuple(vec![
            row("typeID", DbType::I4, PyInteger(6)),
            row("typeID", DbType::I4, PyInteger(7)),
        ]);
        let value = PyTuple(vec![
            row("typeID", DbType::I4, PyInteger(5)),
            PySubStream(Box::new(rows)),
        ]);

        let expected = [
            0x7e, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
            0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69, 0x70,
            0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d, 0x02, 0xb7,
            0x05, 0x2b, 0x35, 0x7e, 0x01, 0x00, 0x00, 0x00, 0x2c, 0x2a, 0x62, 0x2c, 0x02, 0x14,
            0x62, 0x6c, 0x75, 0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63,
            0x72, 0x69, 0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d,
            0x2d, 0x02, 0xb7, 0x06, 0x2a, 0x1b, 0x01, 0x02, 0xb7, 0x07, 0x01, 0x00, 0x00, 0x00,
        ];

        assert_eq!(encode(&value), expected);
    }

    #[test]
    fn buffers_and_sub_structs_match_known_good_bytes() {
        use PyValue::*;

        assert_eq!(
            encode(&PyBuffer(vec![1, 2, 3])),
            [0x7e, 0, 0, 0, 0, 0x0d, 3, 1, 2, 3]
        );
        assert_eq!(
            encode(&PySubStruct(Box::new(PyTuple(vec![PyInteger(5), PyNone])))),
            [0x7e, 0, 0, 0, 0, 0x19, 0x2c, 0x06, 0x05, 0x01]
        );
    }

    #[test]
    fn only_row_descriptors_are_shared() {
        use PyValue::*;

        let token = PyToken("abc".to_string());
        let bytes = encode(&PyTuple(vec![token.clone(), token]));

        assert_eq!(
            bytes,
            [
                0x7e, 0, 0, 0, 0, 0x2c, 0x02, 3, b'a', b'b', b'c', 0x02, 3, b'a', b'b', b'c'
            ]
        );
    }
}
