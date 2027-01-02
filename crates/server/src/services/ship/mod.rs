//! The character's ships: assembling them, boarding and leaving them, and what they look like.

mod assembling;
mod boarding;
mod leaving;

use wire::PyValue;

use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::values::text;
use crate::services::{Answer, Caller};

/// Answers for `ship`, `fighterMgr`, `shipKillCounter` and `shipCosmeticsMgr`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    match call.method.as_str() {
        "AssembleShip" => assembling::assemble_ships(call, character, server),
        "Board" => boarding::board_ship(call, character, server),
        "ActivateShip" => boarding::board_ship(call, character, server),
        "LeaveShip" => leaving::leave_ship(call, character, server),
        "FitShips" => {
            let reason = "Fitting several ships at once isn't supported yet.";
            Answer::Refused(reason.to_string())
        }
        // When the ship was last cleaned. The client draws more dirt the longer ago it was, and
        // no ship at all without a time. Ships don't get dirty yet
        "GetDirtTimestamp" => Answer::Result(PyValue::PyInteger(clock::now())),
        "GetShipConfiguration" => Answer::Result(nobody_else_has_access()),
        // The kills shown on the hull. Like the dirt, there's no ship without a number
        "GetItemKillCountPlayer" => Answer::Result(PyValue::PyInteger(0)),
        // Corporation and alliance logos on the hull
        "GetEnabledCosmetics" => Answer::Result(PyValue::PyDict(vec![])),
        // The SKINs the character owns, which is how the client spells it
        "GetLicencedSkins" => Answer::Result(PyValue::PyList(vec![])),
        "GetLicencedSkinsForShipType" => Answer::Result(PyValue::PyList(vec![])),
        // Fighters in the bay, fighters in the launch tubes, and their abilities
        "GetFightersForShip" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
            PyValue::PyDict(vec![]),
        ])),
        _ => Answer::Unhandled,
    }
}

/// Who else can use the ship's maintenance bay and fleet hangar. The client fails to draw the ship
/// in the inventory if one of these is missing.
fn nobody_else_has_access() -> PyValue {
    let settings = [
        "SMB_AllowFleetAccess",
        "SMB_AllowCorpAccess",
        "FleetHangar_AllowFleetAccess",
        "FleetHangar_AllowCorpAccess",
    ];

    PyValue::PyDict(
        settings
            .map(|name| (text(name), PyValue::PyBool(false)))
            .to_vec(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    #[test]
    fn ships_are_clean() {
        let (server, caller) = bob_in_game();
        let before = clock::now();

        let cleaned = match super::call(&call_to("ship", "GetDirtTimestamp"), &caller, &server) {
            Answer::Result(PyValue::PyInteger(time)) => time,
            other => panic!("expected a time, got {other:?}"),
        };

        assert!(cleaned >= before);
    }

    #[test]
    fn nobody_else_can_use_the_ships_bays() {
        let access = answer_in_game("ship", "GetShipConfiguration");

        for setting in [
            "SMB_AllowFleetAccess",
            "SMB_AllowCorpAccess",
            "FleetHangar_AllowFleetAccess",
            "FleetHangar_AllowCorpAccess",
        ] {
            assert!(access.contains(setting), "{setting} is missing: {access}");
        }
        assert!(!access.contains("True"), "{access}");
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
        for method in ["GetLicencedSkins", "GetLicencedSkinsForShipType"] {
            assert_eq!(answer_in_game("shipCosmeticsMgr", method), "[]");
        }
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
