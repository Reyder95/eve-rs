//! The ship the character is in.

use wire::PyValue;

use crate::clock;
use crate::packet::Call;
use crate::services::Answer;

/// Answers for `ship`, `fighterMgr`, `shipKillCounter` and `shipCosmeticsMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // When the ship was last cleaned. The client draws more dirt the longer ago it was, and
        // no ship at all without a time. Ships don't get dirty yet
        "GetDirtTimestamp" => Answer::Result(PyValue::PyInteger(clock::now())),
        // The kills shown on the hull. Like the dirt, there's no ship without a number
        "GetItemKillCountPlayer" => Answer::Result(PyValue::PyInteger(0)),
        // Corporation and alliance logos on the hull
        "GetEnabledCosmetics" => Answer::Result(PyValue::PyDict(vec![])),
        // The SKINs the character owns, which is how the client spells it
        "GetLicencedSkins" => Answer::Result(PyValue::PyList(vec![])),
        // Fighters in the bay, fighters in the launch tubes, and their abilities
        "GetFightersForShip" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
            PyValue::PyDict(vec![]),
        ])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn ships_are_clean() {
        let before = clock::now();

        let cleaned = match super::call(&call_to("ship", "GetDirtTimestamp")) {
            Answer::Result(PyValue::PyInteger(time)) => time,
            other => panic!("expected a time, got {other:?}"),
        };

        assert!(cleaned >= before);
    }

    #[test]
    fn the_hull_has_no_kills_or_logos() {
        let kills = answer_in_game("shipKillCounter", "GetItemKillCountPlayer");
        let logos = answer_in_game("shipCosmeticsMgr", "GetEnabledCosmetics");

        // The same as the recording's #244 and #248
        assert_eq!(kills, "0");
        assert_eq!(logos, "{}");
    }

    #[test]
    fn the_character_owns_no_skins() {
        assert_eq!(answer_in_game("shipCosmeticsMgr", "GetLicencedSkins"), "[]");
    }

    #[test]
    fn there_are_no_fighters() {
        // The same as the recording's #136
        assert_eq!(
            answer_in_game("fighterMgr", "GetFightersForShip"),
            "([], [], {})"
        );
    }
}
