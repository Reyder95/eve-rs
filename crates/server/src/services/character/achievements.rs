//! Achievements, and how often the character has done the things that count towards them.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetCompletedAchievementsAndClientEventCount" => {
            let nothing = PyValue::PyDict(vec![]);

            Answer::Result(PyValue::PyDict(vec![
                (text("eventDict"), nothing.clone()),
                (text("completedDict"), nothing),
            ]))
        }
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn nothing_is_completed() {
        let method = "GetCompletedAchievementsAndClientEventCount";

        assert_eq!(
            answer_in_game("monolithTaskTrackerMgr", method),
            "{b\"eventDict\": {}, b\"completedDict\": {}}"
        );
    }
}
