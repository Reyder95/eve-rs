//! The character's skills. There aren't any yet.

use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::values::{empty_table, text};
use crate::services::{Answer, Caller};

const HISTORY_COLUMNS: &[(&str, DbType)] = &[
    ("logDate", DbType::FileTime),
    ("eventTypeID", DbType::I2),
    ("skillTypeID", DbType::I4),
    ("relativePoints", DbType::I4),
    ("absolutePoints", DbType::I4),
];

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.method.as_str() {
        "GetMySkillHandler" => skill_handler(caller),
        "GetSkills" => Answer::Result(PyValue::PyDict(vec![])),
        "GetAllSkills" => Answer::Result(PyValue::PyDict(vec![])),
        "GetBoosters" => Answer::Result(PyValue::PyDict(vec![])),
        // The queue, then the skill points that aren't in a skill
        "GetSkillQueueAndFreePoints" => {
            let queue = PyValue::PyList(vec![]);
            Answer::Result(PyValue::PyTuple(vec![queue, PyValue::PyInteger(0)]))
        }
        "GetSkillHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        // Skills that finished training while the player was away
        "CheckAndSendNotifications" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Tells the client what to bind for the character's skills. It's called a moniker: the service,
/// a node, what to bind, and one more field that's None in the recording.
fn skill_handler(caller: &Caller) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let fields = vec![
        text("skillMgr2"),
        PyValue::PyNone,
        PyValue::PyInteger(character.id),
        PyValue::PyNone,
    ];

    Answer::Result(PyValue::PyObject {
        name: "carbon.common.script.net.moniker.Moniker".to_string(),
        args: Box::new(PyValue::PyTuple(fields)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to, caller};

    // The recording's #141
    #[test]
    fn the_skill_handler_is_for_the_character() {
        assert_eq!(
            answer_in_game("skillMgr2", "GetMySkillHandler"),
            "carbon.common.script.net.moniker.Moniker((b\"skillMgr2\", None, 90000001, None))"
        );
    }

    #[test]
    fn there_is_no_skill_handler_before_a_character_is_picked() {
        let call = call_to("skillMgr2", "GetMySkillHandler");

        assert_eq!(super::call(&call, &caller()), Answer::Unhandled);
    }

    #[test]
    fn nothing_is_trained_or_training() {
        assert_eq!(answer_in_game("skillMgr2", "GetSkills"), "{}");

        assert_eq!(
            answer_in_game("skillMgr2", "GetSkillQueueAndFreePoints"),
            "([], 0)"
        );
    }
}
