//! Access lists, which say who can use a structure or a shared bookmark folder.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

/// Answers for `ownerGroupManager`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetMyGroups" => Answer::Result(PyValue::PyList(vec![])),
        "Create" => Answer::Refused("Access lists aren't available yet.".to_string()),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_access_lists() {
        assert_eq!(answer_in_game("ownerGroupManager", "GetMyGroups"), "[]");
    }
}
