//! The calendar.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The events in one month. The recording has them in a list, followed by two Nones
        "GetEventList" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyList(vec![]),
            PyValue::PyNone,
            PyValue::PyNone,
        ])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn the_calendar_is_empty() {
        assert_eq!(
            answer_in_game("calendarProxy", "GetEventList"),
            "([], None, None)"
        );
    }
}
