//! A character's medals, and their ranks in factional warfare. Nothing awards either yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::rowset;

/// Answers for `facWarMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // None is a character without a rank
        "GetMyCharacterRankInfo" => Answer::Result(PyValue::PyNone),
        "GetCharacterRankInfo" => Answer::Result(PyValue::PyNone),
        // One for each faction the character has fought for
        "GetMyCharacterRankOverview" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The medals a character has, then the pictures that make up each medal. The client needs both
/// tables to open the character's window.
pub fn medals() -> PyValue {
    let medals = [
        "medalID",
        "issuerID",
        "ownerID",
        "status",
        "reason",
        "date",
        "isDeleted",
        "title",
        "description",
    ];

    let pictures = ["medalID", "part", "graphic", "color"];

    PyValue::PyTuple(vec![rowset(&medals, vec![]), rowset(&pictures, vec![])])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_medals_or_ranks() {
        let medals = answer_in_game("corporationSvc", "GetMedalsReceived");

        assert!(medals.starts_with("(eve.common.script.sys.rowset.Rowset({"));
        assert_eq!(medals.matches("b\"lines\": []").count(), 2);

        let ranks = answer_in_game("facWarMgr", "GetMyCharacterRankOverview");

        assert_eq!(ranks, "[]");
        assert_eq!(
            answer_in_game("facWarMgr", "GetMyCharacterRankInfo"),
            "None"
        );
        assert_eq!(answer_in_game("facWarMgr", "GetCharacterRankInfo"), "None");
    }
}
