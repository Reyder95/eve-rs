//! The client's crash reporting.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "BeanCount" => Answer::Result(bean_count()),
        _ => Answer::Unhandled,
    }
}

/// The client asks about an error by its hash before sending the details, and reads two values
/// back: an error ID and how much to send. None for both means "not seen before".
fn bean_count() -> PyValue {
    PyValue::PyTuple(vec![PyValue::PyNone, PyValue::PyNone])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn every_error_is_new() {
        let call = call_to("alert", "BeanCount");

        let expected = PyValue::PyTuple(vec![PyValue::PyNone, PyValue::PyNone]);

        assert_eq!(super::call(&call), Answer::Result(expected));
    }
}
