//! The tutorial new characters start in. There isn't one yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "is_air_npe_enabled" => Answer::Result(PyValue::PyBool(false)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn the_tutorial_is_off() {
        let call = call_to("air_npe", "is_air_npe_enabled");

        assert_eq!(super::call(&call), Answer::Result(PyValue::PyBool(false)));
    }
}
