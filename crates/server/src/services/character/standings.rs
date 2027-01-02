//! What factions and corporations think of each other, and of the character. Nobody has a
//! standing yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::rowset;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetNPCNPCStandings" => Answer::Result(rowset(&["fromID", "toID", "standing"], vec![])),
        "GetCharStandings" => Answer::Result(rowset(&["fromID", "standing"], vec![])),
        // What changed a standing
        "GetStandingTransactions" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    // The recording's #118, without its rows
    #[test]
    fn the_character_has_no_standings() {
        assert_eq!(
            answer_in_game("standingMgr", "GetCharStandings"),
            "eve.common.script.sys.rowset.Rowset({b\"header\": [b\"fromID\", b\"standing\"], \
             b\"RowClass\": util.Row, b\"lines\": []})"
        );

        assert_eq!(
            answer_in_game("standingMgr", "GetStandingTransactions"),
            "[]"
        );
    }
}
