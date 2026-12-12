#[derive(Debug, Clone, PartialEq)]
pub enum PyValue {
    PyNone,
    PyBool(bool),
    PyInteger(i64),
    PyFloat(f64),
    PyString(Vec<u8>),
    PyUnicodeString(String),
}
