//! Shows a `PyValue` the way Python would, more or less, for logs and tools.

use std::fmt;

use crate::value::PyValue;

impl fmt::Display for PyValue {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            PyValue::PyNone => write!(f, "None"),
            PyValue::PyBool(true) => write!(f, "True"),
            PyValue::PyBool(false) => write!(f, "False"),
            PyValue::PyInteger(integer) => write!(f, "{integer}"),
            PyValue::PyFloat(float) => write!(f, "{float:?}"),
            PyValue::PyString(bytes) => write!(f, "b\"{}\"", bytes.escape_ascii()),
            PyValue::PyUnicodeString(string) => write!(f, "{string:?}"),
            PyValue::PyTuple(items) => {
                write!(f, "(")?;
                write_items(f, items)?;

                if items.len() == 1 {
                    write!(f, ",")?;
                }

                write!(f, ")")
            }
            PyValue::PyList(items) => {
                write!(f, "[")?;
                write_items(f, items)?;
                write!(f, "]")
            }
            PyValue::PyDict(pairs) => {
                write!(f, "{{")?;
                write_pairs(f, pairs)?;
                write!(f, "}}")
            }
            PyValue::PyObject { name, args } => write!(f, "{name}({args})"),
            PyValue::PyToken(name) => write!(f, "{name}"),
            PyValue::PyObjectEx {
                is_ex2,
                header,
                list,
                dict,
            } => {
                if *is_ex2 {
                    write!(f, "ObjectEx2({header}")?;
                } else {
                    write!(f, "ObjectEx1({header}")?;
                }

                if !list.is_empty() {
                    write!(f, ", [")?;
                    write_items(f, list)?;
                    write!(f, "]")?;
                }

                if !dict.is_empty() {
                    write!(f, ", {{")?;
                    write_pairs(f, dict)?;
                    write!(f, "}}")?;
                }

                write!(f, ")")
            }
            PyValue::PyPackedRow {
                columns, values, ..
            } => {
                write!(f, "Row(")?;

                for (index, column) in columns.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }

                    let value = values.get(index).unwrap_or(&PyValue::PyNone);
                    write!(f, "{}={value}", column.name)?;
                }

                write!(f, ")")
            }
            PyValue::PySubStream(inner) => write!(f, "SubStream({inner})"),
            PyValue::PyBuffer(bytes) => write!(f, "buffer(b\"{}\")", bytes.escape_ascii()),
            PyValue::PySubStruct(inner) => write!(f, "SubStruct({inner})"),
        }
    }
}

fn write_items(f: &mut fmt::Formatter, items: &[PyValue]) -> fmt::Result {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            write!(f, ", ")?;
        }

        write!(f, "{item}")?;
    }

    Ok(())
}

fn write_pairs(f: &mut fmt::Formatter, pairs: &[(PyValue, PyValue)]) -> fmt::Result {
    for (index, (key, value)) in pairs.iter().enumerate() {
        if index > 0 {
            write!(f, ", ")?;
        }

        write!(f, "{key}: {value}")?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::packed_row::{Column, DbType};
    use crate::value::PyValue::*;

    #[test]
    fn simple_values() {
        assert_eq!(PyNone.to_string(), "None");
        assert_eq!(PyBool(true).to_string(), "True");
        assert_eq!(PyInteger(-5).to_string(), "-5");
        assert_eq!(PyFloat(1.0).to_string(), "1.0");
        assert_eq!(PyFloat(0.25).to_string(), "0.25");
    }

    #[test]
    fn strings() {
        assert_eq!(PyString(b"abc".to_vec()).to_string(), "b\"abc\"");
        assert_eq!(
            PyString(vec![0x00, b'"', 0xff]).to_string(),
            "b\"\\x00\\\"\\xff\""
        );
        assert_eq!(
            PyUnicodeString("é \"x\"".to_string()).to_string(),
            "\"é \\\"x\\\"\""
        );
    }

    #[test]
    fn containers() {
        assert_eq!(PyTuple(vec![]).to_string(), "()");
        assert_eq!(PyTuple(vec![PyInteger(1)]).to_string(), "(1,)");
        assert_eq!(PyTuple(vec![PyInteger(1), PyNone]).to_string(), "(1, None)");
        assert_eq!(
            PyList(vec![PyInteger(1), PyInteger(2)]).to_string(),
            "[1, 2]"
        );
        assert_eq!(
            PyDict(vec![(PyString(b"a".to_vec()), PyInteger(5))]).to_string(),
            "{b\"a\": 5}"
        );
    }

    #[test]
    fn objects_and_tokens() {
        let object = PyObject {
            name: "util.KeyVal".to_string(),
            args: Box::new(PyDict(vec![])),
        };
        assert_eq!(object.to_string(), "util.KeyVal({})");

        let object_ex = PyObjectEx {
            is_ex2: false,
            header: Box::new(PyTuple(vec![PyToken("foo.Bar".to_string())])),
            list: vec![PyInteger(1)],
            dict: vec![(PyInteger(2), PyInteger(3))],
        };
        assert_eq!(object_ex.to_string(), "ObjectEx1((foo.Bar,), [1], {2: 3})");
    }

    #[test]
    fn packed_rows_show_their_column_names() {
        let row = PyPackedRow {
            columns: vec![
                Column {
                    name: "typeID".to_string(),
                    db_type: DbType::I4,
                },
                Column {
                    name: "flag".to_string(),
                    db_type: DbType::Bool,
                },
            ],
            virtual_columns: vec![],
            values: vec![PyInteger(587), PyBool(true)],
        };
        assert_eq!(row.to_string(), "Row(typeID=587, flag=True)");
    }

    #[test]
    fn sub_streams() {
        let stream = PySubStream(Box::new(PyTuple(vec![PyInteger(5), PyNone])));
        assert_eq!(stream.to_string(), "SubStream((5, None))");
    }

    #[test]
    fn buffers_and_sub_structs() {
        assert_eq!(PyBuffer(vec![b'a', 0]).to_string(), "buffer(b\"a\\x00\")");
        assert_eq!(
            PySubStruct(Box::new(PyInteger(5))).to_string(),
            "SubStruct(5)"
        );
    }
}
