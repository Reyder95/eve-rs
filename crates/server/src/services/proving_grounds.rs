//! The Proving Grounds, where players fight each other in events. There are no events yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

/// Answers for `pvpFilamentMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetActiveEvents" => Answer::Result(only_a_hidden_event()),
        // Shown while no event is active. None is no event at all
        "GetMostRecentEvent" => Answer::Result(PyValue::PyNone),
        _ => Answer::Unhandled,
    }
}

/// The events by their IDs. The client's window fails when there are none, but it leaves out test
/// events, so one of those stands in for an empty list.
fn only_a_hidden_event() -> PyValue {
    let event = PyValue::PyDict(vec![
        (text("QA"), PyValue::PyBool(true)),
        // The item that starts the event. There is no type 0
        (text("filamentTypeID"), PyValue::PyInteger(0)),
    ]);

    PyValue::PyDict(vec![(PyValue::PyInteger(0), event)])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn players_see_no_events() {
        assert_eq!(
            answer_in_game("pvpFilamentMgr", "GetActiveEvents"),
            "{0: {b\"QA\": True, b\"filamentTypeID\": 0}}"
        );
        assert_eq!(
            answer_in_game("pvpFilamentMgr", "GetMostRecentEvent"),
            "None"
        );
    }
}
