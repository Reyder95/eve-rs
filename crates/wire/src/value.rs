use crate::packed_row::{Column, VirtualColumn};

#[derive(Debug, Clone, PartialEq)]
pub enum PyValue {
    PyNone,
    PyBool(bool),
    PyInteger(i64),
    PyFloat(f64),
    PyString(Vec<u8>),
    PyUnicodeString(String),
    PyTuple(Vec<PyValue>),
    PyList(Vec<PyValue>),
    PyDict(Vec<(PyValue, PyValue)>),
    PyObject {
        name: String,
        args: Box<PyValue>,
    },
    PyToken(String),
    PyObjectEx {
        is_ex2: bool,
        header: Box<PyValue>,
        list: Vec<PyValue>,
        dict: Vec<(PyValue, PyValue)>,
    },
    PyPackedRow {
        columns: Vec<Column>,
        /// These don't have values: the client works them out itself.
        virtual_columns: Vec<VirtualColumn>,
        values: Vec<PyValue>,
    },
    PySubStream(Box<PyValue>),
    PyBuffer(Vec<u8>),
    PySubStruct(Box<PyValue>),
}
