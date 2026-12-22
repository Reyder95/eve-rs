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
        let mut tuple = vec![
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

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    pub db_type: DbType,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PyValue, encode};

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
    fn codes_match_evejs() {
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
    fn descriptor_matches_evejs() {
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
}
