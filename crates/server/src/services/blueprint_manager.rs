//! The `blueprintManager` service, for the blueprints a player has.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

/// The most blueprints the industry window lists.
const MOST_BLUEPRINTS: i64 = 500;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client asks the first time it shows a blueprint. Without an answer, it can't show any
        // items from then on
        "GetLimits" => {
            let most = PyValue::PyInteger(MOST_BLUEPRINTS);
            let limits = vec![(text("maxBlueprintResults"), most)];

            Answer::Result(PyValue::PyDict(limits))
        }
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_is_a_limit() {
        let expected = "{b\"maxBlueprintResults\": 500}";

        assert_eq!(answer_in_game("blueprintManager", "GetLimits"), expected);
    }
}
