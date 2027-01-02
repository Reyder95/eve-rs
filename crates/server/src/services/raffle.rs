//! HyperNet, where players raffle items off.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

const HISTORY_PAGE: i64 = 50;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "AmIBanned" => Answer::Result(PyValue::PyBool(false)),
        // Whether the client hears about sold tickets. It doesn't read the answers
        "SubscribeToTickets" => Answer::Result(PyValue::PyNone),
        "UnSubscribeFromTickets" => Answer::Result(PyValue::PyNone),
        "GetMyActiveTickets" => Answer::Result(PyValue::PyList(vec![])),
        // The raffles to choose from
        "Grab" => Answer::Result(PyValue::PyList(vec![])),
        "FilteredGrab" => Answer::Result(PyValue::PyList(vec![])),
        "GetMyRaffleHistory" => Answer::Result(history()),
        "GetCreatedParticipated" => Answer::Result(statistics()),
        "CreateRaffle" => Answer::Refused("The HyperNet isn't available yet.".to_string()),
        _ => Answer::Unhandled,
    }
}

/// A page of the character's raffles, then how many fit on one. The client asks for the next page
/// while they're full.
fn history() -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyList(vec![]),
        PyValue::PyInteger(HISTORY_PAGE),
    ])
}

/// How many raffles the character joined and won, and how the ones they made ended.
fn statistics() -> PyValue {
    let names = [
        "raffles_participated",
        "raffles_won",
        "created_running",
        "finished_delivered",
        "finished_undelivered",
        "finished_expired",
    ];

    let none = |name| (text(name), PyValue::PyInteger(0));
    PyValue::PyDict(names.into_iter().map(none).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn there_are_no_raffles() {
        let statistics = answer_in_game("raffleProxy", "GetCreatedParticipated");

        assert_eq!(answer_in_game("raffleProxy", "GetMyActiveTickets"), "[]");
        assert_eq!(answer_in_game("raffleProxy", "Grab"), "[]");
        assert_eq!(
            answer_in_game("raffleProxy", "GetMyRaffleHistory"),
            "([], 50)"
        );
        assert!(statistics.contains("b\"raffles_won\": 0"));
    }

    #[test]
    fn nobody_is_banned() {
        let call = call_to("raffleProxy", "AmIBanned");

        assert_eq!(super::call(&call), Answer::Result(PyValue::PyBool(false)));
    }
}
