//! Insuring ships, which isn't possible yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{argument, elements};

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client reads this before it repackages a ship, since that ends the insurance
        "GetContracts" => Answer::Result(PyValue::PyList(vec![])),
        "GetContractForShip" => Answer::Result(PyValue::PyNone),
        // The client doesn't offer to insure a ship that's worth nothing
        "GetInsurancePrice" => Answer::Result(PyValue::PyFloat(0.0)),
        "GetInsurancePrices" => Answer::Result(prices(call)),
        _ => Answer::Unhandled,
    }
}

/// What several types of ship are worth: (types).
fn prices(call: &Call) -> PyValue {
    let types = argument(&call.args, 0).map_or(&[][..], elements);
    let worthless = |type_id: &PyValue| (type_id.clone(), PyValue::PyFloat(0.0));

    PyValue::PyDict(types.iter().map(worthless).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn nothing_is_insured() {
        assert_eq!(answer_in_game("insuranceSvc", "GetContracts"), "[]");
        assert_eq!(answer_in_game("insuranceSvc", "GetContractForShip"), "None");
        assert_eq!(answer_in_game("insuranceSvc", "GetInsurancePrice"), "0.0");
        assert_eq!(answer_in_game("insuranceSvc", "GetInsurancePrices"), "{}");
    }

    #[test]
    fn every_ship_asked_about_has_a_price() {
        let ships = PyValue::PyList(vec![PyValue::PyInteger(587), PyValue::PyInteger(653)]);

        let call = Call {
            args: PyValue::PyTuple(vec![ships]),
            ..call_to("insuranceSvc", "GetInsurancePrices")
        };

        let expected = vec![
            (PyValue::PyInteger(587), PyValue::PyFloat(0.0)),
            (PyValue::PyInteger(653), PyValue::PyFloat(0.0)),
        ];

        let answer = super::call(&call);
        assert_eq!(answer, Answer::Result(PyValue::PyDict(expected)));
    }
}
