//! Decodes EVE's marshal format into a 'PyValue'

use crate::error::DecodeError;
use crate::reader::Reader;
use crate::shared::SharedObjects;
use crate::string_table;
use crate::value::PyValue;
use crate::zero_compression;
use crate::zlib;
use crate::{opcode, packed_row};

/// How many values may be nested inside each other.
pub const MAX_DEPTH: usize = 100;

/// Decodes a complete message, decompressing it first if it was compressed.
pub fn decode(bytes: &[u8]) -> Result<PyValue, DecodeError> {
    if bytes.first() == Some(&zlib::ZLIB_HEADER) {
        let decompressed = zlib::decompress(bytes)?;
        return decode_marshal(&decompressed);
    }

    decode_marshal(bytes)
}

fn decode_marshal(bytes: &[u8]) -> Result<PyValue, DecodeError> {
    let mut reader = stream_reader(bytes)?;
    decode_value(&mut reader)
}

/// A stream is the marshal header, then the value, then the shared object table.
/// This reads the header and the table, and returns a reader for the value.
fn stream_reader(bytes: &[u8]) -> Result<Reader<'_>, DecodeError> {
    let mut header_reader = Reader::new(bytes);

    // Checks if it is EVE Marshal before proceeding
    let header = header_reader.read_u8()?;

    if header != opcode::MARSHAL_HEADER {
        return Err(DecodeError::BadHeader(header));
    }

    let shared_count = u32::from_le_bytes(header_reader.read_array()?) as usize;
    let rest = header_reader.rest();

    // The table is 4 bytes per shared value, so it can't be bigger than what's left
    if shared_count > rest.len() / 4 {
        return Err(DecodeError::BadSharedTable);
    }

    let table_size = shared_count * 4;
    let value_size = rest.len() - table_size;

    let mut reader = Reader::new(&rest[..value_size]);
    reader.shared = SharedObjects::from_table(shared_count, &rest[value_size..])?;

    Ok(reader)
}

/// A whole stream inside the message. It has its own shared objects, but it carries on with
/// the outer depth and copy count, so nesting streams can't get around either limit.
fn decode_sub_stream(reader: &mut Reader) -> Result<PyValue, DecodeError> {
    let size = read_size(reader)?;
    let bytes = reader.read_bytes(size)?;

    let mut inner = stream_reader(bytes)?;
    inner.depth = reader.depth;
    inner.copied_values = reader.copied_values;

    let value = decode_value(&mut inner)?;
    reader.copied_values = inner.copied_values;

    Ok(PyValue::PySubStream(Box::new(value)))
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

#[expect(clippy::too_many_lines, reason = "one match with a case per opcode")]
fn decode_by_opcode(reader: &mut Reader) -> Result<PyValue, DecodeError> {
    let raw = reader.read_u8()?;
    let code = raw & opcode::OPCODE_MASK;
    let is_saved = raw & opcode::SAVE_FLAG != 0;

    let mut slot = None;

    if is_saved && takes_slot_before_reading(code) {
        slot = Some(reader.shared.take_slot()?);
    }

    let value = match code {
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
        opcode::PY_VAR_INTEGER => PyValue::PyInteger(read_var_integer(reader)?),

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
        opcode::PY_BUFFER => {
            let size = read_size(reader)?;
            PyValue::PyBuffer(reader.read_bytes(size)?.to_vec())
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

        // Shared objects
        opcode::PY_SAVED_STREAM_ELEMENT => {
            let saved_slot = read_size(reader)?;
            reader
                .shared
                .copy(saved_slot, reader.depth, &mut reader.copied_values)?
        }

        opcode::PY_SUB_STREAM => decode_sub_stream(reader)?,
        opcode::PY_SUB_STRUCT => PyValue::PySubStruct(Box::new(decode_value(reader)?)),

        _ => return Err(DecodeError::UnknownOpcode(raw)),
    };

    if is_saved && takes_slot_after_reading(code) {
        slot = Some(reader.shared.take_slot()?);
    }

    if let Some(slot) = slot {
        reader.shared.save(slot, value.clone());
    }

    Ok(value)
}

// The client's marshal code takes a container's slot before reading what's inside it, but a
// token's, long string's, buffer's or var-int's after. Inner values can be flagged too, so this order decides which
// table entry belongs to which value. Flags on any other opcode are ignored, as the client does.
fn takes_slot_before_reading(code: u8) -> bool {
    matches!(
        code,
        opcode::PY_ONE_TUPLE
            | opcode::PY_TWO_TUPLE
            | opcode::PY_TUPLE
            | opcode::PY_ONE_LIST
            | opcode::PY_LIST
            | opcode::PY_DICT
            | opcode::PY_OBJECT
            | opcode::PY_OBJECT_EX1
            | opcode::PY_OBJECT_EX2
    )
}

fn takes_slot_after_reading(code: u8) -> bool {
    matches!(
        code,
        opcode::PY_TOKEN | opcode::PY_LONG_STRING | opcode::PY_BUFFER | opcode::PY_VAR_INTEGER
    )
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

    let virtual_columns = match packed_row::virtual_columns_from_descriptor(&descriptor) {
        Some(virtual_columns) => virtual_columns,
        None => return Err(DecodeError::BadPackedRow),
    };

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

    Ok(PyValue::PyPackedRow {
        columns,
        virtual_columns,
        values,
    })
}

fn read_size(reader: &mut Reader) -> Result<usize, DecodeError> {
    let byte = reader.read_u8()?;

    if byte == 0xff {
        Ok(u32::from_le_bytes(reader.read_array()?) as usize)
    } else {
        Ok(byte.into())
    }
}

/// A whole number of any length, little-endian. The top bit of the last byte is the sign.
fn read_var_integer(reader: &mut Reader) -> Result<i64, DecodeError> {
    let size = read_size(reader)?;

    if size > 8 {
        return Err(DecodeError::NumberTooBig);
    }

    let bytes = reader.read_bytes(size)?;

    if size == 0 {
        return Ok(0);
    }

    // Fill the rest with 0xff for a negative number, so it stays negative at 8 bytes
    let mut full = [0_u8; 8];

    if bytes[size - 1] & 0x80 != 0 {
        full = [0xff; 8];
    }

    full[..size].copy_from_slice(bytes);

    Ok(i64::from_le_bytes(full))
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
    use crate::packed_row::{Column, DbType};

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

    fn type_id_row(type_id: i64) -> PyValue {
        PyValue::PyPackedRow {
            columns: vec![Column {
                name: "typeID".to_string(),
                db_type: DbType::I4,
            }],
            virtual_columns: vec![],
            values: vec![PyValue::PyInteger(type_id)],
        }
    }

    #[test]
    fn decodes_a_rowset_that_shares_its_descriptor() {
        use PyValue::*;

        // Known-good bytes: a CRowset of two rows. The descriptor is written once with the save
        // flag (0x62), and each row refers back to it with 1b 01.
        let bytes = [
            0x7e, 0x01, 0x00, 0x00, 0x00, 0x23, 0x2c, 0x25, 0x02, 0x28, 0x63, 0x61, 0x72, 0x62,
            0x6f, 0x6e, 0x2e, 0x63, 0x6f, 0x6d, 0x6d, 0x6f, 0x6e, 0x2e, 0x73, 0x63, 0x72, 0x69,
            0x70, 0x74, 0x2e, 0x73, 0x79, 0x73, 0x2e, 0x63, 0x72, 0x6f, 0x77, 0x73, 0x65, 0x74,
            0x2e, 0x43, 0x52, 0x6f, 0x77, 0x73, 0x65, 0x74, 0x16, 0x01, 0x62, 0x2c, 0x02, 0x14,
            0x62, 0x6c, 0x75, 0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63,
            0x72, 0x69, 0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d,
            0x2d, 0x11, 0x24, 0x2a, 0x1b, 0x01, 0x03, 0xa6, 0x4b, 0x02, 0x2a, 0x1b, 0x01, 0x03,
            0xa6, 0x4c, 0x02, 0x2d, 0x2d, 0x01, 0x00, 0x00, 0x00,
        ];

        let descriptor = packed_row::descriptor(&[Column {
            name: "typeID".to_string(),
            db_type: DbType::I4,
        }]);

        let expected = PyObjectEx {
            is_ex2: true,
            header: Box::new(PyTuple(vec![
                PyTuple(vec![PyToken(
                    "carbon.common.script.sys.crowset.CRowset".to_string(),
                )]),
                PyDict(vec![(PyString(b"header".to_vec()), descriptor)]),
            ])),
            list: vec![type_id_row(587), type_id_row(588)],
            dict: vec![],
        };

        assert_eq!(decode(&bytes), Ok(expected));
    }

    #[test]
    fn a_flagged_token_takes_its_slot_after_reading() {
        use PyValue::*;

        // (token "abc" saved, reference to it)
        let bytes = [
            0x7e, 1, 0, 0, 0, 0x2c, 0x42, 3, b'a', b'b', b'c', 0x1b, 1, 1, 0, 0, 0,
        ];
        let abc = PyToken("abc".to_string());

        assert_eq!(decode(&bytes), Ok(PyTuple(vec![abc.clone(), abc])));
    }

    #[test]
    fn containers_take_their_slot_before_what_is_inside() {
        use PyValue::*;

        // A saved tuple holding a saved token, then a reference to each. The tuple is met first
        // and takes the first table entry (slot 2), then the token takes the second (slot 1).
        let bytes = [
            0x7e, 2, 0, 0, 0, 0x14, 3, 0x6c, 0x42, 2, b'a', b'b', 0x08, 0x1b, 1, 0x1b, 2, 2, 0, 0,
            0, 1, 0, 0, 0,
        ];
        let ab = PyToken("ab".to_string());
        let pair = PyTuple(vec![ab.clone(), PyInteger(0)]);

        assert_eq!(decode(&bytes), Ok(PyTuple(vec![pair.clone(), ab, pair])));
    }

    #[test]
    fn flags_on_other_opcodes_are_ignored() {
        // A byte (0x06) with the save flag, and no table.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x46, 5]),
            Ok(PyValue::PyInteger(5))
        );
    }

    #[test]
    fn bad_shared_tables() {
        // Says there's one shared object, but there's no room for the table.
        assert_eq!(
            decode(&[0x7e, 1, 0, 0, 0, 0x01]),
            Err(DecodeError::BadSharedTable)
        );
        // Slots are numbered from 1 up to the count.
        assert_eq!(
            decode(&[0x7e, 1, 0, 0, 0, 0x01, 0, 0, 0, 0]),
            Err(DecodeError::BadSharedTable)
        );
        assert_eq!(
            decode(&[0x7e, 1, 0, 0, 0, 0x01, 2, 0, 0, 0]),
            Err(DecodeError::BadSharedTable)
        );
        // A flagged tuple, but no table entry for it.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x65, 0x01]),
            Err(DecodeError::BadSharedTable)
        );
    }

    #[test]
    fn bad_references() {
        // Nothing has been saved.
        assert_eq!(
            decode(&[0x7e, 0, 0, 0, 0, 0x1b, 1]),
            Err(DecodeError::BadReference)
        );
        assert_eq!(
            decode(&[0x7e, 1, 0, 0, 0, 0x2c, 0x42, 1, b'a', 0x1b, 0, 1, 0, 0, 0]),
            Err(DecodeError::BadReference)
        );
        // A list that holds itself. Python allows it, but a PyValue can't contain itself.
        assert_eq!(
            decode(&[0x7e, 1, 0, 0, 0, 0x67, 0x1b, 1, 1, 0, 0, 0]),
            Err(DecodeError::BadReference)
        );
    }

    #[test]
    fn references_cannot_copy_without_limit() {
        // Slot 1: 200 zeros. Slot 2: 200 copies of slot 1. Slot 3: 200 copies of slot 2,
        // which would be 8 million values from about 800 bytes.
        let mut bytes = vec![0x7e, 3, 0, 0, 0, 0x14, 3];

        bytes.push(0x55);
        bytes.push(200);
        bytes.extend_from_slice(&[0x08; 200]);

        for slot in [1, 2] {
            bytes.push(0x55);
            bytes.push(200);
            for _ in 0..200 {
                bytes.push(0x1b);
                bytes.push(slot);
            }
        }

        bytes.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0]);

        assert_eq!(decode(&bytes), Err(DecodeError::TooBig));
    }

    #[test]
    fn references_cannot_nest_too_deep() {
        // A saved value 90 deep, then a copy of it placed 21 deep.
        let mut bytes = vec![0x7e, 1, 0, 0, 0, 0x2c, 0x65];
        bytes.extend_from_slice(&[0x25; 88]);
        bytes.push(0x01);

        bytes.extend_from_slice(&[0x25; 20]);
        bytes.push(0x1b);
        bytes.push(1);

        bytes.extend_from_slice(&[1, 0, 0, 0]);

        assert_eq!(decode(&bytes), Err(DecodeError::TooDeep));
    }

    #[test]
    fn decodes_a_compressed_message() {
        use PyValue::*;

        // (5, "abc"), compressed by Node's zlib
        let bytes = [
            0x78, 0x01, 0xab, 0x63, 0x60, 0x60, 0x60, 0xd0, 0x61, 0x63, 0x15, 0x60, 0x4e, 0x4c,
            0x4a, 0x06, 0x00, 0x0a, 0xc1, 0x01, 0xef,
        ];

        assert_eq!(
            decode(&bytes),
            Ok(PyTuple(vec![PyInteger(5), PyString(b"abc".to_vec())]))
        );
    }

    #[test]
    fn a_message_is_only_decompressed_once() {
        use flate2::Compression;
        use flate2::write::ZlibEncoder;
        use std::io::Write;

        let mut once = ZlibEncoder::new(Vec::new(), Compression::fast());
        once.write_all(&[0x7e, 0, 0, 0, 0, 0x01]).unwrap();
        let once = once.finish().unwrap();

        let mut twice = ZlibEncoder::new(Vec::new(), Compression::fast());
        twice.write_all(&once).unwrap();
        let twice = twice.finish().unwrap();

        assert_eq!(decode(&once), Ok(PyValue::PyNone));
        assert_eq!(decode(&twice), Err(DecodeError::BadHeader(0x78)));
    }

    #[test]
    fn decodes_a_sub_stream() {
        use PyValue::*;

        // Known-good bytes: a sub-stream holding (5, None)
        let bytes = [
            0x7e, 0x00, 0x00, 0x00, 0x00, 0x2b, 0x09, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x06,
            0x05, 0x01,
        ];

        assert_eq!(
            decode(&bytes),
            Ok(PySubStream(Box::new(PyTuple(vec![PyInteger(5), PyNone]))))
        );
    }

    #[test]
    fn a_sub_stream_has_its_own_shared_objects() {
        use PyValue::*;

        // Known-good bytes: a row, then a sub-stream of two rows. The sub-stream writes the
        // descriptor again and shares it with its own table, since it can't see the outer one.
        let bytes = [
            0x7e, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
            0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69, 0x70,
            0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d, 0x02, 0xb7,
            0x05, 0x2b, 0x35, 0x7e, 0x01, 0x00, 0x00, 0x00, 0x2c, 0x2a, 0x62, 0x2c, 0x02, 0x14,
            0x62, 0x6c, 0x75, 0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63,
            0x72, 0x69, 0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d,
            0x2d, 0x02, 0xb7, 0x06, 0x2a, 0x1b, 0x01, 0x02, 0xb7, 0x07, 0x01, 0x00, 0x00, 0x00,
        ];

        let rows = PyTuple(vec![type_id_row(6), type_id_row(7)]);
        let expected = PyTuple(vec![type_id_row(5), PySubStream(Box::new(rows))]);

        assert_eq!(decode(&bytes), Ok(expected));
    }

    #[test]
    fn a_reference_cannot_reach_into_a_sub_stream() {
        // The sub-stream saves a value, then the outer stream tries to copy it
        let bytes = [
            0x7e, 0x01, 0, 0, 0, 0x2c, 0x2b, 0x0b, 0x7e, 0x01, 0, 0, 0, 0x42, 1, b'a', 1, 0, 0, 0,
            0x1b, 1, 1, 0, 0, 0,
        ];

        assert_eq!(decode(&bytes), Err(DecodeError::BadSharedTable));
    }

    #[test]
    fn sub_streams_cannot_nest_too_deep() {
        let mut stream = vec![0x7e, 0, 0, 0, 0, 0x01];

        for _ in 0..120 {
            let mut outer = vec![0x7e, 0, 0, 0, 0, 0x2b];
            outer.push(0xff);
            outer.extend_from_slice(&(stream.len() as u32).to_le_bytes());
            outer.extend_from_slice(&stream);
            stream = outer;
        }

        assert_eq!(decode(&stream), Err(DecodeError::TooDeep));
    }

    #[test]
    fn sub_streams_share_one_copy_limit() {
        // Each sub-stream copies a 200 value list 200 times, about 40,000 values. That's fine
        // on its own, and 20 of them is fine, but 30 of them goes over the limit for the message.
        let mut inner = vec![0x7e, 1, 0, 0, 0, 0x2c];
        inner.push(0x55);
        inner.push(200);
        inner.extend_from_slice(&[0x08; 200]);
        inner.push(0x15);
        inner.push(200);

        for _ in 0..200 {
            inner.push(0x1b);
            inner.push(1);
        }

        inner.extend_from_slice(&[1, 0, 0, 0]);

        let message_with = |count: u8| {
            let mut bytes = vec![0x7e, 0, 0, 0, 0, 0x15, count];

            for _ in 0..count {
                bytes.push(0x2b);
                bytes.push(0xff);
                bytes.extend_from_slice(&(inner.len() as u32).to_le_bytes());
                bytes.extend_from_slice(&inner);
            }

            bytes
        };

        assert!(decode(&message_with(20)).is_ok());
        assert_eq!(decode(&message_with(30)), Err(DecodeError::TooBig));
    }

    #[test]
    fn buffers_and_sub_structs() {
        use PyValue::*;

        assert_round_trip(PyBuffer(vec![1, 2, 3]));
        assert_round_trip(PyBuffer(vec![0; 300]));
        assert_round_trip(PySubStruct(Box::new(PyTuple(vec![PyInteger(5), PyNone]))));
    }

    #[test]
    fn var_integers() {
        let cases: [(&[u8], i64); 6] = [
            (&[0], 0),
            (&[1, 0x05], 5),
            (&[1, 0xff], -1),
            (&[2, 0x10, 0x27], 10_000),
            // Known-good bytes
            (&[3, 0x01, 0x00, 0x80], -8_388_607),
            (&[8, 0, 0, 0, 0, 0, 0, 0, 0x80], i64::MIN),
        ];

        for (data, expected) in cases {
            let mut bytes = vec![0x7e, 0, 0, 0, 0, 0x2f];
            bytes.extend_from_slice(data);
            assert_eq!(decode(&bytes), Ok(PyValue::PyInteger(expected)));
        }

        let too_long = [0x7e, 0, 0, 0, 0, 0x2f, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(decode(&too_long), Err(DecodeError::NumberTooBig));
    }

    #[test]
    fn a_flagged_var_integer_can_be_referenced() {
        use PyValue::*;

        // Known-good bytes: (10000 saved, reference to it)
        let bytes = [
            0x7e, 1, 0, 0, 0, 0x2c, 0x6f, 2, 0x10, 0x27, 0x1b, 1, 1, 0, 0, 0,
        ];

        assert_eq!(
            decode(&bytes),
            Ok(PyTuple(vec![PyInteger(10_000), PyInteger(10_000)]))
        );
    }
}
