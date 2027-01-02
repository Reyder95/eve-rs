//! The Industry window. Jobs can't be started yet, so there are none, and no facilities to start
//! them in.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

/// The client's number for manufacturing.
const MANUFACTURING: i64 = 1;

/// Answers for `industryManager`, `industryMonitor`, `facilityManager` and
/// `characterMiningLedger`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // How many jobs are running, by the kind of job. The client asks again and again until it
        // gets a dict
        "GetJobCounts" => Answer::Result(PyValue::PyDict(vec![])),
        "GetJobsByOwner" => Answer::Result(PyValue::PyList(vec![])),
        "GetFacilities" => Answer::Result(PyValue::PyList(vec![])),
        "GetMaxActivityModifiers" => Answer::Result(activity_modifiers()),
        // The player closed a job that wasn't started. The client doesn't read the answer
        "DisconnectJob" => Answer::Result(PyValue::PyNone),
        // What the character has mined, for the Mining Ledger
        "GetCharacterLogs" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// How much facilities change each kind of job at most, where 1 is no change. The client takes the
/// highest one, which fails if there are none.
fn activity_modifiers() -> PyValue {
    PyValue::PyDict(vec![(
        PyValue::PyInteger(MANUFACTURING),
        PyValue::PyFloat(1.0),
    )])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_jobs_or_facilities() {
        assert_eq!(answer_in_game("industryManager", "GetJobCounts"), "{}");
        assert_eq!(answer_in_game("industryManager", "GetJobsByOwner"), "[]");
        assert_eq!(answer_in_game("industryMonitor", "DisconnectJob"), "None");
        assert_eq!(answer_in_game("facilityManager", "GetFacilities"), "[]");

        let mined = answer_in_game("characterMiningLedger", "GetCharacterLogs");
        assert_eq!(mined, "[]");

        assert_eq!(
            answer_in_game("facilityManager", "GetMaxActivityModifiers"),
            "{1: 1.0}"
        );
    }
}
