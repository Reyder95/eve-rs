//! The `repairSvc` service, for the station's repair shop. Nothing can be damaged yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{argument, elements};

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetRepairQuotes" => Answer::Result(quotes(call)),
        _ => Answer::Unhandled,
    }
}

/// What's damaged in each item, which can be the item itself or what's fitted to it: (items). The
/// client needs every item it asked about to be in the answer.
fn quotes(call: &Call) -> PyValue {
    let items = argument(&call.args, 0).map_or(&[][..], elements);
    let undamaged = |id: &PyValue| (id.clone(), PyValue::PyList(vec![]));

    PyValue::PyDict(items.iter().map(undamaged).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn every_item_asked_about_is_undamaged() {
        let items = PyValue::PyList(vec![PyValue::PyInteger(7), PyValue::PyInteger(8)]);

        let call = Call {
            args: PyValue::PyTuple(vec![items]),
            ..call_to("repairSvc", "GetRepairQuotes")
        };

        let Answer::Result(answer) = super::call(&call) else {
            panic!("expected a result");
        };

        assert_eq!(answer.to_string(), "{7: [], 8: []}");
    }

    #[test]
    fn a_request_without_items_gets_nothing() {
        assert_eq!(answer_in_game("repairSvc", "GetRepairQuotes"), "{}");
    }
}
