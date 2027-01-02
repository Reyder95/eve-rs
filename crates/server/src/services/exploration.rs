//! Finding sites in space. There aren't any yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

/// Answers for `scanMgr` and `dungeonExplorationMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The scanner of the character's solar system. The client asks it for the sites there
        "GetSystemScanMgr" => Answer::Object,
        "GetFullState" => Answer::Result(no_sites()),
        // The expeditions the character has found. The client asks again every few seconds until
        // it gets a list
        "GetMyEscalatingPathDetails" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The anomalies, signatures, landmarks and structures in the solar system, by their IDs.
fn no_sites() -> PyValue {
    PyValue::PyTuple(vec![PyValue::PyDict(vec![]); 4])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn there_is_nothing_to_find() {
        let sites = answer_in_game("scanMgr", "GetFullState");
        let expeditions = answer_in_game("dungeonExplorationMgr", "GetMyEscalatingPathDetails");

        assert_eq!(sites, "({}, {}, {}, {})");
        assert_eq!(expeditions, "[]");
    }

    #[test]
    fn the_scanner_is_an_object() {
        let call = call_to("scanMgr", "GetSystemScanMgr");

        assert_eq!(super::call(&call), Answer::Object);
    }
}
