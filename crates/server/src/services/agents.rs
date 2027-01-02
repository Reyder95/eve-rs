//! Agents, who give out missions. There aren't any yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::rowset;

const AGENT_COLUMNS: &[&str] = &[
    "agentID",
    "agentTypeID",
    "divisionID",
    "level",
    "stationID",
    "bloodlineID",
    "corporationID",
    "gender",
    "isLocatorAgent",
    "factionID",
    "solarsystemID",
];

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetAgents" => Answer::Result(rowset(AGENT_COLUMNS, vec![])),
        // The character's missions, in two lists that were both empty in the recording
        "GetMyJournalDetails" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
        ])),
        // How far the character is in each epic arc, by its ID
        "GetMyEpicArcStatus" => Answer::Result(PyValue::PyDict(vec![])),
        // The texts of their missions, by the kind of text
        "GetMessagesForEpicArcMissions" => Answer::Result(PyValue::PyDict(vec![])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_agents_or_missions() {
        let agents = "eve.common.script.sys.rowset.Rowset({b\"header\": [b\"agentID\", \
            b\"agentTypeID\", b\"divisionID\", b\"level\", b\"stationID\", b\"bloodlineID\", \
            b\"corporationID\", b\"gender\", b\"isLocatorAgent\", b\"factionID\", \
            b\"solarsystemID\"], b\"RowClass\": util.Row, b\"lines\": []})";

        assert_eq!(answer_in_game("agentMgr", "GetAgents"), agents);
        assert_eq!(
            answer_in_game("agentMgr", "GetMyJournalDetails"),
            "([], [])"
        );
        assert_eq!(answer_in_game("agentMgr", "GetMyEpicArcStatus"), "{}");

        let texts = answer_in_game("agentMgr", "GetMessagesForEpicArcMissions");
        assert_eq!(texts, "{}");
    }
}
