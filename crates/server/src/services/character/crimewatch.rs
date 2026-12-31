//! Timers: the ones for fighting and crimes, and the ones for jumping between systems. None of
//! them run yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::set;

/// The IDs of the timers, in the recording's order.
const TIMERS: [i64; 5] = [100, 200, 400, 300, 500];

/// How much the client keeps the player from committing crimes. This is the recording's.
const SAFETY_LEVEL: i64 = 2;

/// Answers for `crimewatch`, `jumpTimers` and `bountyProxy`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetClientStates" => Answer::Result(client_states()),
        "GetMySecurityStatus" => Answer::Result(PyValue::PyInteger(0)),
        // Anyone's, for the character's window
        "GetCharacterSecurityStatus" => Answer::Result(PyValue::PyFloat(0.0)),
        // What changed the security status
        "GetSecurityStatusTransactions" => Answer::Result(PyValue::PyList(vec![])),
        "GetMyKillRights" => Answer::Result(PyValue::PyList(vec![])),
        "GetTimers" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyNone,
            PyValue::PyNone,
            PyValue::PyNone,
        ])),
        _ => Answer::Unhandled,
    }
}

/// The timers, who the player is fighting, the players flagged as criminals or suspects, then
/// the safety level.
fn client_states() -> PyValue {
    let mut timers = Vec::new();

    for id in TIMERS {
        let timer = PyValue::PyTuple(vec![PyValue::PyInteger(id), PyValue::PyNone]);
        timers.push(timer);
    }

    let flagged = PyValue::PyTuple(vec![set(vec![]), set(vec![])]);

    PyValue::PyTuple(vec![
        PyValue::PyTuple(timers),
        PyValue::PyDict(vec![]),
        flagged,
        PyValue::PyInteger(SAFETY_LEVEL),
    ])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    // The recording's #108
    #[test]
    fn no_timers_are_running() {
        let expected = "(((100, None), (200, None), (400, None), (300, None), (500, None)), {}, \
            (ObjectEx1((__builtin__.set, ([],))), ObjectEx1((__builtin__.set, ([],)))), 2)";

        assert_eq!(answer_in_game("crimewatch", "GetClientStates"), expected);

        assert_eq!(
            answer_in_game("jumpTimers", "GetTimers"),
            "(None, None, None)"
        );
    }

    #[test]
    fn there_are_no_crimes_or_kill_rights() {
        let crimes = answer_in_game("crimewatch", "GetSecurityStatusTransactions");

        let status = answer_in_game("crimewatch", "GetCharacterSecurityStatus");

        assert_eq!(crimes, "[]");
        assert_eq!(status, "0.0");
        assert_eq!(answer_in_game("bountyProxy", "GetMyKillRights"), "[]");
    }
}
