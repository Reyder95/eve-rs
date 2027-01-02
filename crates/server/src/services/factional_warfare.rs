//! Enlisting in Factional Warfare, which isn't possible yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

/// Answers for `fwCharacterEnlistmentMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The faction the character fights for, then the one they enlisted in themselves, then
        // their corporation's
        "GetMyEnlistment" => Answer::Result(PyValue::PyTuple(vec![PyValue::PyNone; 3])),
        // The factions a corporation lets its members enlist in
        "GetCorpAllowedEnlistmentFactions" => Answer::Result(PyValue::PyList(vec![])),
        "CreateMyDirectEnlistment" => {
            Answer::Refused("Factional Warfare isn't available yet.".to_string())
        }
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn nobody_is_enlisted() {
        let service = "fwCharacterEnlistmentMgr";
        let factions = answer_in_game(service, "GetCorpAllowedEnlistmentFactions");

        assert_eq!(
            answer_in_game(service, "GetMyEnlistment"),
            "(None, None, None)"
        );
        assert_eq!(factions, "[]");
    }
}
