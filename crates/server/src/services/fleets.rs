//! Fleets, which can't be made yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

/// Answers for `fleetObjectHandler` and `fleetProxy`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client needs a fleet back from this, and None is an error there
        "CreateFleet" => Answer::Refused("Fleets aren't available yet.".to_string()),
        // The fleets that look for members
        "GetAvailableFleetAds" => Answer::Result(PyValue::PyDict(vec![])),
        "GetMyFleetFinderAdvert" => Answer::Result(PyValue::PyNone),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn there_are_no_fleets() {
        let adverts = answer_in_game("fleetProxy", "GetAvailableFleetAds");
        let created = super::call(&call_to("fleetObjectHandler", "CreateFleet"));

        assert_eq!(adverts, "{}");
        assert!(matches!(created, Answer::Refused(_)));
    }
}
