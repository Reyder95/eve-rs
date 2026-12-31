//! Insuring ships, which isn't possible yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client reads this before it repackages a ship, since that ends the insurance
        "GetContracts" => Answer::Result(PyValue::PyList(vec![])),
        // The client doesn't offer to insure a ship that's worth nothing
        "GetInsurancePrice" => Answer::Result(PyValue::PyFloat(0.0)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn nothing_is_insured() {
        assert_eq!(answer_in_game("insuranceSvc", "GetContracts"), "[]");
        assert_eq!(answer_in_game("insuranceSvc", "GetInsurancePrice"), "0.0");
    }
}
