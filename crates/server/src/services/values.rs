//! Shapes of value that many answers share.

use wire::{Column, DbType, PyValue, descriptor};

/// Columns for a table, from their names and types.
pub fn columns(columns: &[(&str, DbType)]) -> Vec<Column> {
    let mut out = Vec::new();

    for (name, db_type) in columns {
        out.push(Column {
            name: name.to_string(),
            db_type: *db_type,
        });
    }

    out
}

/// A table with these columns and no rows. The client reads the columns even when it's empty,
/// so None instead of a table is an error there.
pub fn empty_table(names_and_types: &[(&str, DbType)]) -> PyValue {
    table(names_and_types, Vec::new())
}

/// A table with these columns. Each row has a value for every column, in the same order.
pub fn table(names_and_types: &[(&str, DbType)], rows: Vec<Vec<PyValue>>) -> PyValue {
    let columns = columns(names_and_types);
    let fields = vec![(text("header"), descriptor(&columns))];
    let mut packed = Vec::new();

    for values in rows {
        packed.push(PyValue::PyPackedRow {
            columns: columns.clone(),
            virtual_columns: Vec::new(),
            values,
        });
    }

    crowset("CRowset", fields, packed)
}

/// An empty table that the client looks things up in by one of its columns, like a dict.
pub fn empty_indexed_table(names_and_types: &[(&str, DbType)], key_column: &str) -> PyValue {
    let descriptor = descriptor(&columns(names_and_types));

    let fields = vec![
        (text("header"), descriptor),
        (text("columnName"), text(key_column)),
    ];

    crowset("CIndexedRowset", fields, Vec::new())
}

fn crowset(class: &str, fields: Vec<(PyValue, PyValue)>, rows: Vec<PyValue>) -> PyValue {
    let class = PyValue::PyToken(format!("carbon.common.script.sys.crowset.{class}"));

    let header = PyValue::PyTuple(vec![PyValue::PyTuple(vec![class]), PyValue::PyDict(fields)]);

    PyValue::PyObjectEx {
        is_ex2: true,
        header: Box::new(header),
        list: rows,
        dict: Vec::new(),
    }
}

/// An older kind of table, which doesn't say what type its columns are. Which kind an answer
/// has to be depends on the call.
pub fn rowset(column_names: &[&str], rows: Vec<Vec<PyValue>>) -> PyValue {
    let mut header = Vec::new();
    let mut lines = Vec::new();

    for name in column_names {
        header.push(text(name));
    }

    for row in rows {
        lines.push(PyValue::PyList(row));
    }

    let fields = vec![
        (text("header"), PyValue::PyList(header)),
        (text("RowClass"), PyValue::PyToken("util.Row".to_string())),
        (text("lines"), PyValue::PyList(lines)),
    ];

    PyValue::PyObject {
        name: "eve.common.script.sys.rowset.Rowset".to_string(),
        args: Box::new(PyValue::PyDict(fields)),
    }
}

/// One of a call's arguments, counting from 0.
pub fn argument(args: &PyValue, index: usize) -> Option<&PyValue> {
    match args {
        PyValue::PyTuple(args) => args.get(index),
        _ => None,
    }
}

pub fn text_at(args: &PyValue, index: usize) -> Option<String> {
    read_text(argument(args, index))
}

pub fn text_named(kwargs: &PyValue, name: &str) -> Option<String> {
    read_text(named(kwargs, name))
}

fn read_text(value: Option<&PyValue>) -> Option<String> {
    match value {
        Some(PyValue::PyUnicodeString(text)) => Some(text.clone()),
        Some(PyValue::PyString(bytes)) => Some(String::from_utf8_lossy(bytes).to_string()),
        _ => None,
    }
}

pub fn integer_at(args: &PyValue, index: usize) -> Option<i64> {
    match argument(args, index) {
        Some(PyValue::PyInteger(number)) => Some(*number),
        _ => None,
    }
}

/// What's in a dict, or the fields of an object such as a `util.KeyVal`. Python's `defaultdict` is
/// an object with its values after the header. Other classes can have a dict in the header.
pub fn entries(value: &PyValue) -> &[(PyValue, PyValue)] {
    match value {
        PyValue::PyDict(entries) => entries,
        PyValue::PyObject { args, .. } => entries(args),
        PyValue::PyObjectEx { header, dict, .. } => {
            if !dict.is_empty() {
                return dict;
            }

            if let PyValue::PyTuple(parts) = header.as_ref() {
                for part in parts {
                    if let PyValue::PyDict(fields) = part {
                        return fields;
                    }
                }
            }

            &[]
        }
        _ => &[],
    }
}

/// What's in a list, a tuple or a set.
pub fn elements(value: &PyValue) -> &[PyValue] {
    match value {
        PyValue::PyList(items) | PyValue::PyTuple(items) => items,
        // A set is its class, then a tuple with the list it's made from
        PyValue::PyObjectEx { header, .. } => match header.as_ref() {
            PyValue::PyTuple(parts) => match parts.as_slice() {
                [PyValue::PyToken(class), PyValue::PyTuple(arguments)]
                    if class == "__builtin__.set" =>
                {
                    arguments.first().map_or(&[], elements)
                }
                _ => &[],
            },
            _ => &[],
        },
        _ => &[],
    }
}

/// One of a call's named arguments, or a field of an object.
pub fn named<'a>(value: &'a PyValue, name: &str) -> Option<&'a PyValue> {
    let name = text(name);

    for (key, value) in entries(value) {
        if *key == name {
            return Some(value);
        }
    }

    None
}

pub fn integer_named(kwargs: &PyValue, name: &str) -> Option<i64> {
    match named(kwargs, name) {
        Some(PyValue::PyInteger(number)) => Some(*number),
        _ => None,
    }
}

/// Python bytes, which is what the client's names and keys are.
pub fn text(value: &str) -> PyValue {
    PyValue::PyString(value.as_bytes().to_vec())
}

/// A `util.KeyVal`, which the client reads field by field, like a struct.
pub fn key_val(fields: Vec<(&str, PyValue)>) -> PyValue {
    let mut dict = Vec::new();

    for (name, value) in fields {
        dict.push((text(name), value));
    }

    PyValue::PyObject {
        name: "util.KeyVal".to_string(),
        args: Box::new(PyValue::PyDict(dict)),
    }
}

/// A Python set, which the client gets as a list it turns back into a set.
pub fn set(items: Vec<PyValue>) -> PyValue {
    let header = PyValue::PyTuple(vec![
        PyValue::PyToken("__builtin__.set".to_string()),
        PyValue::PyTuple(vec![PyValue::PyList(items)]),
    ]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(header),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

/// An exception the client shows to the player, with this text. The client has messages of its
/// own for many errors, and `CustomInfo` is the one that shows the server's text.
pub fn user_error(info: &str) -> PyValue {
    client_error("CustomInfo", vec![(text("info"), text(info))])
}

/// The client's error for a GM command that didn't work.
pub fn command_error(reason: &str) -> PyValue {
    client_error("SlashError", vec![(text("reason"), text(reason))])
}

/// One of the client's own errors that it shows as a yes/no question, by the client's name for it.
pub fn question(name: &str) -> PyValue {
    client_error(name, Vec::new())
}

/// The client's own error for items that don't fit. The client then asks how many to move. With
/// `NotEnoughCargoSpace` it only asks for cargo holds, not for containers or fleet hangars.
pub fn no_space_error(available: f64, volume: f64) -> PyValue {
    let values = vec![
        (text("available"), PyValue::PyFloat(available)),
        (text("volume"), PyValue::PyFloat(volume)),
    ];

    client_error("NotEnoughSpecialBaySpace", values)
}

/// One of the client's own errors, with the values that go in its text.
fn client_error(message: &str, values: Vec<(PyValue, PyValue)>) -> PyValue {
    let message = text(message);
    let values = PyValue::PyDict(values);

    let fields = vec![
        (text("msg"), message.clone()),
        (text("dict"), values.clone()),
    ];

    instance("eveexceptions.UserError", vec![message, values], fields)
}

/// An object of one of the client's classes. The client creates it with the arguments, then sets
/// the fields.
pub fn instance(class: &str, arguments: Vec<PyValue>, fields: Vec<(PyValue, PyValue)>) -> PyValue {
    let header = PyValue::PyTuple(vec![
        PyValue::PyToken(class.to_string()),
        PyValue::PyTuple(arguments),
        PyValue::PyDict(fields),
    ]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(header),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_error_survives_encoding() {
        let value = user_error("This name is already in use.");

        assert_eq!(wire::decode(&wire::encode(&value)).unwrap(), value);
    }

    #[test]
    fn a_key_val_keeps_its_fields_in_order() {
        let value = key_val(vec![("b", PyValue::PyInteger(2)), ("a", PyValue::PyNone)]);

        let expected = PyValue::PyObject {
            name: "util.KeyVal".to_string(),
            args: Box::new(PyValue::PyDict(vec![
                (text("b"), PyValue::PyInteger(2)),
                (text("a"), PyValue::PyNone),
            ])),
        };

        assert_eq!(value, expected);
    }

    #[test]
    fn fields_are_found_in_every_kind_of_object() {
        let two = PyValue::PyInteger(2);
        let class = PyValue::PyToken("collections.defaultdict".to_string());

        let default_dict = PyValue::PyObjectEx {
            is_ex2: true,
            header: Box::new(PyValue::PyTuple(vec![PyValue::PyTuple(vec![class])])),
            list: Vec::new(),
            dict: vec![(text("b"), two.clone())],
        };

        let objects = [
            PyValue::PyDict(vec![(text("b"), two.clone())]),
            key_val(vec![("b", two.clone())]),
            instance("a.Class", vec![], vec![(text("b"), two.clone())]),
            default_dict,
        ];

        for object in objects {
            assert_eq!(named(&object, "b"), Some(&two));
            assert_eq!(named(&object, "a"), None);
        }

        assert_eq!(named(&PyValue::PyNone, "b"), None);
    }

    #[test]
    fn a_set_is_shaped_like_the_recording() {
        let value = set(vec![PyValue::PyInteger(40009077)]);

        let header = PyValue::PyTuple(vec![
            PyValue::PyToken("__builtin__.set".to_string()),
            PyValue::PyTuple(vec![PyValue::PyList(vec![PyValue::PyInteger(40009077)])]),
        ]);

        let expected = PyValue::PyObjectEx {
            is_ex2: false,
            header: Box::new(header),
            list: Vec::new(),
            dict: Vec::new(),
        };

        assert_eq!(value, expected);
    }
}
