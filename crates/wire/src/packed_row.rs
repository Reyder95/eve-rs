use crate::value::PyValue;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DbType {
    I1,
    UI1,
    I2,
    UI2,
    I4,
    UI4,
    I8,
    UI8,
    R4,
    R8,
    Currency,
    FileTime,
    Bool,
    Bytes,
    Str,
    WStr,
}

impl DbType {
    pub fn from_code(code: u8) -> Option<DbType> {
        match code {
            0x10 => Some(DbType::I1),
            0x11 => Some(DbType::UI1),
            0x02 => Some(DbType::I2),
            0x12 => Some(DbType::UI2),
            0x03 => Some(DbType::I4),
            0x13 => Some(DbType::UI4),
            0x14 => Some(DbType::I8),
            0x15 => Some(DbType::UI8),
            0x04 => Some(DbType::R4),
            0x05 => Some(DbType::R8),
            0x06 => Some(DbType::Currency),
            0x40 => Some(DbType::FileTime),
            0x0b => Some(DbType::Bool),
            0x80 => Some(DbType::Bytes),
            0x81 => Some(DbType::Str),
            0x82 => Some(DbType::WStr),
            _ => None,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            DbType::I1 => 0x10,
            DbType::UI1 => 0x11,
            DbType::I2 => 0x02,
            DbType::UI2 => 0x12,
            DbType::I4 => 0x03,
            DbType::UI4 => 0x13,
            DbType::I8 => 0x14,
            DbType::UI8 => 0x15,
            DbType::R4 => 0x04,
            DbType::R8 => 0x05,
            DbType::Currency => 0x06,
            DbType::FileTime => 0x40,
            DbType::Bool => 0x0b,
            DbType::Bytes => 0x80,
            DbType::Str => 0x81,
            DbType::WStr => 0x82,
        }
    }

    pub fn size_bits(self) -> usize {
        match self {
            DbType::I1 => 8,
            DbType::UI1 => 8,
            DbType::I2 => 16,
            DbType::UI2 => 16,
            DbType::I4 => 32,
            DbType::UI4 => 32,
            DbType::I8 => 64,
            DbType::UI8 => 64,
            DbType::R4 => 32,
            DbType::R8 => 64,
            DbType::Currency => 64,
            DbType::FileTime => 64,
            DbType::Bool => 1,
            DbType::Bytes => 0,
            DbType::Str => 0,
            DbType::WStr => 0,
        }
    }
}

pub fn descriptor(columns: &[Column]) -> PyValue {
    let mut out_columns = Vec::new();

    for column in columns {
        let tuple = vec![
            PyValue::PyString(column.name.as_bytes().to_vec()),
            PyValue::PyInteger(column.db_type.code().into()),
        ];

        out_columns.push(PyValue::PyTuple(tuple));
    }

    let out_tuple = PyValue::PyTuple(out_columns);
    let wrapper = PyValue::PyTuple(vec![out_tuple]);
    let header = PyValue::PyTuple(vec![
        PyValue::PyToken("blue.DBRowDescriptor".to_string()),
        wrapper,
    ]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(header),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

/// A descriptor with virtual columns as well: ones the client works out from the real ones,
/// each named with the client function that does it, like `stacksize`.
pub fn descriptor_with_virtual_columns(
    columns: &[Column],
    virtual_columns: &[VirtualColumn],
) -> PyValue {
    let mut out_columns = Vec::new();

    for column in columns {
        let tuple = vec![
            PyValue::PyString(column.name.as_bytes().to_vec()),
            PyValue::PyInteger(column.db_type.code().into()),
        ];

        out_columns.push(PyValue::PyTuple(tuple));
    }

    let mut out_virtual_columns = Vec::new();

    for column in virtual_columns {
        let tuple = vec![
            PyValue::PyString(column.name.as_bytes().to_vec()),
            PyValue::PyToken(column.function.clone()),
        ];

        out_virtual_columns.push(PyValue::PyTuple(tuple));
    }

    let header = PyValue::PyTuple(vec![
        PyValue::PyToken("blue.DBRowDescriptor".to_string()),
        PyValue::PyTuple(vec![PyValue::PyTuple(out_columns)]),
        PyValue::PyList(out_virtual_columns),
    ]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(header),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

pub fn columns_from_descriptor(descriptor: &PyValue) -> Option<Vec<Column>> {
    let PyValue::PyObjectEx { header, .. } = descriptor else {
        return None;
    };

    let PyValue::PyTuple(items) = header.as_ref() else {
        return None;
    };

    let first = items.first()?; // Token
    let second = items.get(1)?; // Header Tuple

    let PyValue::PyToken(name) = first else {
        return None;
    };

    if name != "blue.DBRowDescriptor" {
        return None;
    }

    let PyValue::PyTuple(first_layer_items) = second else {
        return None;
    };

    let first_layer_item = first_layer_items.first()?; // First layer deep.

    let PyValue::PyTuple(second_layer_items) = first_layer_item else {
        return None;
    };

    let mut out_columns: Vec<Column> = Vec::new();

    for column in second_layer_items {
        let PyValue::PyTuple(column_items) = column else {
            return None;
        };

        let PyValue::PyString(name) = column_items.first()? else {
            return None;
        };

        let PyValue::PyInteger(db_type) = column_items.get(1)? else {
            return None;
        };

        out_columns.push(Column {
            name: String::from_utf8(name.clone()).ok()?,
            db_type: DbType::from_code(u8::try_from(*db_type).ok()?)?,
        })
    }

    Some(out_columns)
}

/// The descriptor's virtual columns, which is an empty list for most. None if they have an
/// invalid format.
pub fn virtual_columns_from_descriptor(descriptor: &PyValue) -> Option<Vec<VirtualColumn>> {
    let header = match descriptor {
        PyValue::PyObjectEx { header, .. } => header,
        _ => return None,
    };

    let items = match header.as_ref() {
        PyValue::PyTuple(items) => items,
        _ => return None,
    };

    let columns = match items.get(2) {
        Some(PyValue::PyList(columns)) => columns,
        Some(_) => return None,
        None => return Some(Vec::new()),
    };

    let mut out = Vec::new();

    for column in columns {
        let parts = match column {
            PyValue::PyTuple(parts) => parts,
            _ => return None,
        };

        match parts.as_slice() {
            [PyValue::PyString(name), PyValue::PyToken(function)] => out.push(VirtualColumn {
                name: String::from_utf8_lossy(name).to_string(),
                function: function.clone(),
            }),
            _ => return None,
        }
    }

    Some(out)
}

pub fn layout(columns: &[Column]) -> Vec<usize> {
    let mut out_vec = Vec::new();

    for index in 0..columns.len() {
        out_vec.push(index);
    }

    // Rust closure - Function that tells rust what we'd like to sort this vec by.
    // Reverse reverses the order, because we want biggest first. By default it would be smallest first.
    out_vec.sort_by_key(|index| std::cmp::Reverse(columns[*index].db_type.size_bits()));

    out_vec
}

pub fn pack(columns: &[Column], values: &[PyValue]) -> Vec<u8> {
    let mut bools: usize = 0;
    let mut bool_counts: Vec<usize> = vec![0; columns.len()];
    let mut out: Vec<u8> = Vec::new();

    for (i, column) in columns.iter().enumerate() {
        if column.db_type == DbType::Bool {
            bool_counts[i] = bools;
            bools += 1;
        }
    }

    let mut bits: Vec<u8> = vec![0; (bools + columns.len()) / 8 + 1];

    for index in layout(columns) {
        let column = &columns[index];
        let value = values.get(index).unwrap_or(&PyValue::PyNone);
        let size = column.db_type.size_bits();

        if size == 0 {
            continue;
        }

        if let PyValue::PyNone = value {
            let n = index + bools;
            bits[n / 8] |= 1 << (n % 8);
        }

        if size == 1 {
            if let PyValue::PyBool(true) = value {
                let n = bool_counts[index];
                bits[n / 8] |= 1 << (n % 8);
            }
        } else {
            write_fixed(column.db_type, value, &mut out);
        }
    }

    out.extend_from_slice(&bits);

    out
}

pub fn write_fixed(db_type: DbType, value: &PyValue, out: &mut Vec<u8>) {
    let integer: i64 = match value {
        PyValue::PyInteger(number) => *number,
        _ => 0,
    };

    let float: f64 = match value {
        PyValue::PyFloat(number) => *number,
        _ => 0.0,
    };

    match db_type {
        DbType::I1 | DbType::UI1 => out.extend_from_slice(&(integer as u8).to_le_bytes()),
        DbType::I2 | DbType::UI2 => out.extend_from_slice(&(integer as u16).to_le_bytes()),
        DbType::I4 | DbType::UI4 => out.extend_from_slice(&(integer as u32).to_le_bytes()),
        DbType::I8 | DbType::UI8 | DbType::FileTime => {
            out.extend_from_slice(&integer.to_le_bytes())
        }
        DbType::R4 => out.extend_from_slice(&(float as f32).to_le_bytes()),
        DbType::R8 => out.extend_from_slice(&float.to_le_bytes()),
        DbType::Currency => {
            out.extend_from_slice(&(((float * 100.0 + 0.5).floor() * 100.0) as i64).to_le_bytes())
        }
        DbType::WStr | DbType::Str | DbType::Bytes | DbType::Bool => {}
    }
}

pub fn read_fixed(column: &Column, bytes: &[u8]) -> PyValue {
    let db_type = column.db_type;

    match db_type {
        DbType::I1 => PyValue::PyInteger(i8::from_le_bytes(fixed(bytes)).into()),
        DbType::UI1 => PyValue::PyInteger(u8::from_le_bytes(fixed(bytes)).into()),
        DbType::I2 => PyValue::PyInteger(i16::from_le_bytes(fixed(bytes)).into()),
        DbType::UI2 => PyValue::PyInteger(u16::from_le_bytes(fixed(bytes)).into()),
        DbType::I4 => PyValue::PyInteger(i32::from_le_bytes(fixed(bytes)).into()),
        DbType::UI4 => PyValue::PyInteger(u32::from_le_bytes(fixed(bytes)).into()),
        DbType::I8 | DbType::UI8 | DbType::FileTime => {
            PyValue::PyInteger(i64::from_le_bytes(fixed(bytes)))
        }
        DbType::R4 => PyValue::PyFloat(f32::from_le_bytes(fixed(bytes)).into()),
        DbType::R8 => PyValue::PyFloat(f64::from_le_bytes(fixed(bytes))),
        DbType::Currency => PyValue::PyFloat(i64::from_le_bytes(fixed(bytes)) as f64 / 10000.0),
        DbType::Bool | DbType::Bytes | DbType::Str | DbType::WStr => PyValue::PyNone,
    }
}

/// The first SIZE bytes. Missing bytes are zero.
fn fixed<const SIZE: usize>(bytes: &[u8]) -> [u8; SIZE] {
    let mut out = [0; SIZE];

    for (index, byte) in bytes.iter().take(SIZE).enumerate() {
        out[index] = *byte;
    }

    out
}

pub fn expected_length(columns: &[Column]) -> usize {
    let mut bools: usize = 0;
    let mut sum_bytes = 0;

    for column in columns {
        let size = column.db_type.size_bits();

        if column.db_type == DbType::Bool {
            bools += 1;
        }

        if size >= 8 {
            sum_bytes += size / 8;
        }
    }

    sum_bytes + ((bools + columns.len()) / 8 + 1)
}

pub fn unpack(columns: &[Column], data: &[u8]) -> Vec<PyValue> {
    let mut values = vec![PyValue::PyNone; columns.len()];
    let mut bools: usize = 0;
    let mut bool_counts: Vec<usize> = vec![0; columns.len()];
    let mut number_bytes = 0;

    for (i, column) in columns.iter().enumerate() {
        let size = column.db_type.size_bits();

        if size >= 8 {
            number_bytes += size / 8;
        }

        if column.db_type == DbType::Bool {
            bool_counts[i] = bools;
            bools += 1;
        }
    }

    let bits = &data[number_bytes..];
    let mut offset = 0;

    for index in layout(columns) {
        let size = columns[index].db_type.size_bits();
        let null_bit = index + bools;
        let is_null = bits[null_bit / 8] & (1 << (null_bit % 8)) != 0;

        if size == 0 {
            continue;
        }

        if size == 1 {
            let n = bool_counts[index];
            let is_true = bits[n / 8] & (1 << (n % 8)) != 0;

            if !is_null {
                values[index] = PyValue::PyBool(is_true);
            }
        } else {
            let bytes = &data[offset..offset + size / 8];
            offset += size / 8;

            if !is_null {
                values[index] = read_fixed(&columns[index], bytes);
            }
        }
    }

    values
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    pub db_type: DbType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VirtualColumn {
    pub name: String,
    /// The client function that works it out from the row.
    pub function: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DecodeError, PyValue, decode, encode};

    const ALL_TYPES: [DbType; 16] = [
        DbType::I1,
        DbType::UI1,
        DbType::I2,
        DbType::UI2,
        DbType::I4,
        DbType::UI4,
        DbType::I8,
        DbType::UI8,
        DbType::R4,
        DbType::R8,
        DbType::Currency,
        DbType::FileTime,
        DbType::Bool,
        DbType::Bytes,
        DbType::Str,
        DbType::WStr,
    ];

    #[test]
    fn codes_match_the_clients() {
        assert_eq!(DbType::I4.code(), 0x03);
        assert_eq!(DbType::Bool.code(), 0x0b);
        assert_eq!(DbType::WStr.code(), 0x82);
        assert_eq!(DbType::from_code(0x40), Some(DbType::FileTime));
        assert_eq!(DbType::from_code(0x99), None);
    }

    #[test]
    fn every_type_survives_a_code_round_trip() {
        for db_type in ALL_TYPES {
            assert_eq!(DbType::from_code(db_type.code()), Some(db_type));
        }
    }

    #[test]
    fn sizes_in_bits() {
        assert_eq!(DbType::Currency.size_bits(), 64);
        assert_eq!(DbType::FileTime.size_bits(), 64);
        assert_eq!(DbType::R8.size_bits(), 64);
        assert_eq!(DbType::UI4.size_bits(), 32);
        assert_eq!(DbType::R4.size_bits(), 32);
        assert_eq!(DbType::I2.size_bits(), 16);
        assert_eq!(DbType::UI1.size_bits(), 8);
        assert_eq!(DbType::Bool.size_bits(), 1);
        assert_eq!(DbType::Str.size_bits(), 0);
        assert_eq!(DbType::WStr.size_bits(), 0);
    }

    fn column(name: &str, db_type: DbType) -> Column {
        Column {
            name: name.to_string(),
            db_type,
        }
    }

    #[test]
    fn descriptor_matches_known_good_bytes() {
        let expected = vec![
            0x7e, 0x00, 0x00, 0x00, 0x00, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75, 0x65, 0x2e,
            0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69, 0x70, 0x74, 0x6f,
            0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d,
        ];
        assert_eq!(
            encode(&descriptor(&[column("typeID", DbType::I4)])),
            expected
        );
    }

    #[test]
    fn virtual_columns_come_after_the_real_ones() {
        let columns = vec![column("quantity", DbType::I4)];
        let virtual_columns = [VirtualColumn {
            name: "stacksize".to_string(),
            function: "eve.common.script.sys.eveCfg.StackSize".to_string(),
        }];

        let value = descriptor_with_virtual_columns(&columns, &virtual_columns);

        let header = PyValue::PyTuple(vec![
            PyValue::PyToken("blue.DBRowDescriptor".to_string()),
            PyValue::PyTuple(vec![PyValue::PyTuple(vec![PyValue::PyTuple(vec![
                PyValue::PyString(b"quantity".to_vec()),
                PyValue::PyInteger(3),
            ])])]),
            PyValue::PyList(vec![PyValue::PyTuple(vec![
                PyValue::PyString(b"stacksize".to_vec()),
                PyValue::PyToken("eve.common.script.sys.eveCfg.StackSize".to_string()),
            ])]),
        ]);

        let expected = PyValue::PyObjectEx {
            is_ex2: false,
            header: Box::new(header),
            list: Vec::new(),
            dict: Vec::new(),
        };

        assert_eq!(value, expected);
        assert_eq!(columns_from_descriptor(&value), Some(columns));
        assert_eq!(decode(&encode(&value)), Ok(value));
    }

    #[test]
    fn columns_come_back_out_of_a_descriptor() {
        let columns = vec![
            column("itemID", DbType::I8),
            column("itemName", DbType::Str),
            column("singleton", DbType::Bool),
        ];
        assert_eq!(
            columns_from_descriptor(&descriptor(&columns)),
            Some(columns)
        );
    }

    #[test]
    fn things_that_are_not_descriptors() {
        assert_eq!(columns_from_descriptor(&PyValue::PyNone), None);

        let wrong_token = PyValue::PyObjectEx {
            is_ex2: false,
            header: Box::new(PyValue::PyTuple(vec![
                PyValue::PyToken("blue.SomethingElse".to_string()),
                PyValue::PyTuple(vec![PyValue::PyTuple(vec![])]),
            ])),
            list: vec![],
            dict: vec![],
        };
        assert_eq!(columns_from_descriptor(&wrong_token), None);

        let unknown_type = PyValue::PyObjectEx {
            is_ex2: false,
            header: Box::new(PyValue::PyTuple(vec![
                PyValue::PyToken("blue.DBRowDescriptor".to_string()),
                PyValue::PyTuple(vec![PyValue::PyTuple(vec![PyValue::PyTuple(vec![
                    PyValue::PyString(b"typeID".to_vec()),
                    PyValue::PyInteger(0x99),
                ])])]),
            ])),
            list: vec![],
            dict: vec![],
        };
        assert_eq!(columns_from_descriptor(&unknown_type), None);
    }

    #[test]
    fn biggest_columns_come_first() {
        let columns = vec![
            column("itemID", DbType::I8),
            column("isOnline", DbType::Bool),
            column("itemName", DbType::Str),
            column("quantity", DbType::I4),
            column("singleton", DbType::Bool),
        ];
        assert_eq!(layout(&columns), vec![0, 3, 1, 4, 2]);
    }

    #[test]
    fn equal_sizes_keep_their_column_order() {
        let columns = vec![
            column("a", DbType::I4),
            column("b", DbType::R8),
            column("c", DbType::UI4),
            column("d", DbType::I8),
        ];
        assert_eq!(layout(&columns), vec![1, 3, 0, 2]);
    }

    #[test]
    fn packs_into_known_good_bytes() {
        let examples: Vec<(Vec<Column>, Vec<PyValue>, Vec<u8>)> = vec![
            (
                vec![column("typeID", DbType::I4)],
                vec![PyValue::PyInteger(587)],
                vec![0x4b, 0x02, 0x00, 0x00, 0x00],
            ),
            (
                vec![column("typeID", DbType::I4)],
                vec![PyValue::PyNone],
                vec![0x00, 0x00, 0x00, 0x00, 0x01],
            ),
            (
                vec![
                    column("itemID", DbType::I8),
                    column("isOnline", DbType::Bool),
                    column("itemName", DbType::Str),
                    column("quantity", DbType::I4),
                    column("singleton", DbType::Bool),
                ],
                vec![
                    PyValue::PyInteger(1000000001),
                    PyValue::PyBool(true),
                    PyValue::PyString(b"Rifter".to_vec()),
                    PyValue::PyInteger(1),
                    PyValue::PyBool(false),
                ],
                vec![
                    0x01, 0xca, 0x9a, 0x3b, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
                ],
            ),
            (
                vec![
                    column("a", DbType::I4),
                    column("b", DbType::Bool),
                    column("c", DbType::R8),
                ],
                vec![PyValue::PyNone, PyValue::PyNone, PyValue::PyFloat(1.5)],
                vec![
                    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x06,
                ],
            ),
            (
                vec![
                    column("balance", DbType::Currency),
                    column("x", DbType::UI1),
                    column("y", DbType::I2),
                    column("r", DbType::R4),
                ],
                vec![
                    PyValue::PyFloat(1234.57),
                    PyValue::PyInteger(200),
                    PyValue::PyInteger(-3),
                    PyValue::PyFloat(0.5),
                ],
                vec![
                    0x64, 0x61, 0xbc, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3f, 0xfd,
                    0xff, 0xc8, 0x00,
                ],
            ),
            (
                vec![
                    column("description", DbType::WStr),
                    column("when", DbType::FileTime),
                    column("count", DbType::UI2),
                ],
                vec![
                    PyValue::PyUnicodeString("Ωmega".to_string()),
                    PyValue::PyInteger(132000000000000000),
                    PyValue::PyInteger(65535),
                ],
                vec![
                    0x00, 0x00, 0x5a, 0xf6, 0x4c, 0xf5, 0xd4, 0x01, 0xff, 0xff, 0x00,
                ],
            ),
        ];

        for (columns, values, expected) in examples {
            assert_eq!(pack(&columns, &values), expected, "{columns:?}");
        }
    }

    #[test]
    fn nine_booleans_need_more_than_one_byte() {
        let mut columns = Vec::new();
        let mut values = Vec::new();
        for i in 0..9 {
            columns.push(column(&format!("b{i}"), DbType::Bool));
            values.push(PyValue::PyBool(i % 2 == 0));
        }
        assert_eq!(pack(&columns, &values), vec![0x55, 0x01, 0x00]);
    }

    #[test]
    fn missing_values_count_as_empty() {
        let columns = vec![column("typeID", DbType::I4)];
        assert_eq!(pack(&columns, &[]), vec![0x00, 0x00, 0x00, 0x00, 0x01]);
    }

    /// Whole packed rows and their known-good bytes.
    /// (Those write short strings with opcode 0x13; ours uses 0x10. Both mean the same.)
    #[expect(clippy::too_many_lines, reason = "test data")]
    fn row_examples() -> Vec<(PyValue, Vec<u8>)> {
        vec![
            (
                PyValue::PyPackedRow {
                    columns: vec![column("typeID", DbType::I4)],
                    virtual_columns: vec![],
                    values: vec![PyValue::PyInteger(587)],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d,
                    0x03, 0xa6, 0x4b, 0x02,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![column("typeID", DbType::I4)],
                    virtual_columns: vec![],
                    values: vec![PyValue::PyNone],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x25, 0x2c, 0x11, 0x4a, 0x06, 0x03, 0x2d, 0x2d,
                    0x02, 0x7b, 0x01,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![
                        column("itemID", DbType::I8),
                        column("isOnline", DbType::Bool),
                        column("itemName", DbType::Str),
                        column("quantity", DbType::I4),
                        column("singleton", DbType::Bool),
                    ],
                    virtual_columns: vec![],
                    values: vec![
                        PyValue::PyInteger(1000000001),
                        PyValue::PyBool(true),
                        PyValue::PyString(b"Rifter".to_vec()),
                        PyValue::PyInteger(1),
                        PyValue::PyBool(false),
                    ],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x14, 0x05, 0x2c, 0x11, 0x27, 0x06, 0x14, 0x2c,
                    0x10, 0x08, 0x69, 0x73, 0x4f, 0x6e, 0x6c, 0x69, 0x6e, 0x65, 0x06, 0x0b, 0x2c,
                    0x10, 0x08, 0x69, 0x74, 0x65, 0x6d, 0x4e, 0x61, 0x6d, 0x65, 0x05, 0x81, 0x00,
                    0x2c, 0x11, 0x41, 0x06, 0x03, 0x2c, 0x11, 0x47, 0x06, 0x0b, 0x2d, 0x2d, 0x09,
                    0xb4, 0x01, 0xca, 0x9a, 0x3b, 0xa7, 0x01, 0x07, 0x01, 0x10, 0x06, 0x52, 0x69,
                    0x66, 0x74, 0x65, 0x72,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![
                        column("a", DbType::I4),
                        column("b", DbType::Bool),
                        column("c", DbType::R8),
                    ],
                    virtual_columns: vec![],
                    values: vec![PyValue::PyNone, PyValue::PyNone, PyValue::PyFloat(1.5)],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x14, 0x03, 0x2c, 0x0f, 0x61, 0x06, 0x03, 0x2c,
                    0x0f, 0x62, 0x06, 0x0b, 0x2c, 0x0f, 0x63, 0x06, 0x05, 0x2d, 0x2d, 0x05, 0x6d,
                    0xf8, 0x3f, 0x7b, 0x06,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![
                        column("balance", DbType::Currency),
                        column("x", DbType::UI1),
                        column("y", DbType::I2),
                        column("r", DbType::R4),
                    ],
                    virtual_columns: vec![],
                    values: vec![
                        PyValue::PyFloat(1234.57),
                        PyValue::PyInteger(200),
                        PyValue::PyInteger(-3),
                        PyValue::PyFloat(0.5),
                    ],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x14, 0x04, 0x2c, 0x10, 0x07, 0x62, 0x61, 0x6c,
                    0x61, 0x6e, 0x63, 0x65, 0x06, 0x06, 0x2c, 0x0f, 0x78, 0x06, 0x11, 0x2c, 0x0f,
                    0x79, 0x06, 0x02, 0x2c, 0x0f, 0x72, 0x06, 0x04, 0x2d, 0x2d, 0x09, 0xf5, 0x64,
                    0x61, 0xbc, 0x84, 0x3f, 0xfd, 0xff, 0xc8,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![
                        column("itemID", DbType::I8),
                        column("itemName", DbType::Str),
                    ],
                    virtual_columns: vec![],
                    values: vec![PyValue::PyInteger(7), PyValue::PyNone],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x2c, 0x2c, 0x11, 0x27, 0x06, 0x14, 0x2c, 0x10,
                    0x08, 0x69, 0x74, 0x65, 0x6d, 0x4e, 0x61, 0x6d, 0x65, 0x05, 0x81, 0x00, 0x2d,
                    0x2d, 0x02, 0xf7, 0x07, 0x01,
                ],
            ),
            (
                PyValue::PyPackedRow {
                    columns: vec![
                        column("description", DbType::WStr),
                        column("when", DbType::FileTime),
                        column("count", DbType::UI2),
                    ],
                    virtual_columns: vec![],
                    values: vec![
                        PyValue::PyUnicodeString("Ωmega".to_string()),
                        PyValue::PyInteger(132000000000000000),
                        PyValue::PyInteger(65535),
                    ],
                },
                vec![
                    0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75,
                    0x65, 0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69,
                    0x70, 0x74, 0x6f, 0x72, 0x25, 0x14, 0x03, 0x2c, 0x11, 0x18, 0x05, 0x82, 0x00,
                    0x2c, 0x10, 0x04, 0x77, 0x68, 0x65, 0x6e, 0x06, 0x40, 0x2c, 0x10, 0x05, 0x63,
                    0x6f, 0x75, 0x6e, 0x74, 0x06, 0x12, 0x2d, 0x2d, 0x09, 0x09, 0x5a, 0xf6, 0x4c,
                    0xf5, 0xd4, 0x01, 0xff, 0xff, 0x2e, 0x06, 0xce, 0xa9, 0x6d, 0x65, 0x67, 0x61,
                ],
            ),
        ]
    }

    #[test]
    fn encodes_rows_into_known_good_bytes() {
        for (row, expected) in row_examples() {
            assert_eq!(encode(&row), expected, "{row:?}");
        }
    }

    #[test]
    fn missing_values_are_written_as_empty() {
        let short = PyValue::PyPackedRow {
            columns: vec![
                column("itemID", DbType::I8),
                column("itemName", DbType::Str),
            ],
            virtual_columns: vec![],
            values: vec![PyValue::PyInteger(7)],
        };
        let full = PyValue::PyPackedRow {
            columns: vec![
                column("itemID", DbType::I8),
                column("itemName", DbType::Str),
            ],
            virtual_columns: vec![],
            values: vec![PyValue::PyInteger(7), PyValue::PyNone],
        };
        assert_eq!(encode(&short), encode(&full));
    }

    #[test]
    fn decodes_known_good_rows() {
        for (row, bytes) in row_examples() {
            assert_eq!(decode(&bytes), Ok(row));
        }
    }

    #[test]
    fn decodes_the_other_short_string_opcode() {
        let bytes = vec![
            0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x22, 0x2c, 0x02, 0x14, 0x62, 0x6c, 0x75, 0x65,
            0x2e, 0x44, 0x42, 0x52, 0x6f, 0x77, 0x44, 0x65, 0x73, 0x63, 0x72, 0x69, 0x70, 0x74,
            0x6f, 0x72, 0x25, 0x14, 0x05, 0x2c, 0x11, 0x27, 0x06, 0x14, 0x2c, 0x13, 0x08, 0x69,
            0x73, 0x4f, 0x6e, 0x6c, 0x69, 0x6e, 0x65, 0x06, 0x0b, 0x2c, 0x13, 0x08, 0x69, 0x74,
            0x65, 0x6d, 0x4e, 0x61, 0x6d, 0x65, 0x05, 0x81, 0x00, 0x2c, 0x11, 0x41, 0x06, 0x03,
            0x2c, 0x11, 0x47, 0x06, 0x0b, 0x2d, 0x2d, 0x09, 0xb4, 0x01, 0xca, 0x9a, 0x3b, 0xa7,
            0x01, 0x07, 0x01, 0x13, 0x06, 0x52, 0x69, 0x66, 0x74, 0x65, 0x72,
        ];
        let (expected, _) = row_examples().remove(2);
        assert_eq!(decode(&bytes), Ok(expected));
    }

    #[test]
    fn rows_survive_a_round_trip() {
        let mut columns = Vec::new();
        let mut values = Vec::new();
        for i in 0..9 {
            columns.push(column(&format!("b{i}"), DbType::Bool));
            values.push(PyValue::PyBool(i % 3 == 0));
        }
        columns.push(column("big", DbType::UI4));
        values.push(PyValue::PyInteger(4_000_000_000));
        columns.push(column("small", DbType::I1));
        values.push(PyValue::PyInteger(-5));
        columns.push(column("gone", DbType::UI8));
        values.push(PyValue::PyNone);
        columns.push(column("maybe", DbType::Bool));
        values.push(PyValue::PyNone);
        columns.push(column("note", DbType::WStr));
        values.push(PyValue::PyUnicodeString("o7".to_string()));

        let row = PyValue::PyPackedRow {
            columns,
            virtual_columns: Vec::new(),
            values,
        };
        assert_eq!(decode(&encode(&row)), Ok(row));
    }

    #[test]
    fn a_row_keeps_its_virtual_columns() {
        let stack_size = VirtualColumn {
            name: "stacksize".to_string(),
            function: "eve.common.script.sys.eveCfg.StackSize".to_string(),
        };

        let row = PyValue::PyPackedRow {
            columns: vec![column("quantity", DbType::I4)],
            virtual_columns: vec![stack_size],
            values: vec![PyValue::PyInteger(-1)],
        };

        assert_eq!(decode(&encode(&row)), Ok(row));
    }

    #[test]
    fn a_bad_descriptor_is_an_error() {
        let bytes = vec![0x7e, 0x00, 0x00, 0x00, 0x00, 0x2a, 0x01, 0x00];
        assert_eq!(decode(&bytes), Err(DecodeError::BadPackedRow));
    }

    #[test]
    fn a_row_cut_short_is_always_an_error() {
        for (_, bytes) in row_examples() {
            for length in 0..bytes.len() {
                assert!(decode(&bytes[..length]).is_err(), "cut at {length}");
            }
        }
    }
}
