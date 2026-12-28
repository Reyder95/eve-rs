//! Shapes of value that many answers share.

use wire::PyValue;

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

#[cfg(test)]
mod tests {
    use super::*;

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
