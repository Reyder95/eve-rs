//! Bounties on players, and kill rights. Nobody can place a bounty yet.

use wire::PyValue;

use crate::clock;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{argument, elements, key_val};

/// Answers for `bountyProxy`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetBounties" => Answer::Result(bounties(call)),
        "GetBountiesAndKillRights" => Answer::Result(PyValue::PyTuple(vec![
            bounties(call),
            PyValue::PyList(vec![]),
        ])),
        "GetMyBounties" => Answer::Result(PyValue::PyList(vec![])),
        "GetMyKillRights" => Answer::Result(PyValue::PyList(vec![])),

        "GetTopPilotBounties" => Answer::Result(nobody()),
        "GetTopCorpBounties" => Answer::Result(nobody()),
        "GetTopAllianceBounties" => Answer::Result(nobody()),
        "GetTopPilotBountyHunters" => Answer::Result(nobody()),
        "GetTopCorporationBountyHunters" => Answer::Result(nobody()),
        "GetTopAllianceBountyHunters" => Answer::Result(nobody()),

        "AddToBounty" => Answer::Refused("Bounties aren't available yet.".to_string()),

        "SearchCharBounties" => Answer::Result(PyValue::PyList(vec![])),
        "SearchCorpBounties" => Answer::Result(PyValue::PyList(vec![])),
        "SearchAllianceBounties" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The bounties on some characters, corporations and alliances: (owners). The client looks up every
/// one it asked for, so those without a bounty are in the answer too.
fn bounties(call: &Call) -> PyValue {
    let owners = argument(&call.args, 0).map_or(&[][..], elements);
    let mut bounties = Vec::new();

    for owner in owners {
        let bounty = key_val(vec![
            ("targetID", owner.clone()),
            ("bounty", PyValue::PyInteger(0)),
        ]);

        bounties.push(PyValue::PyTuple(vec![owner.clone(), bounty]));
    }

    PyValue::PyList(bounties)
}

/// A ranking with nobody in it, and when it was made.
fn nobody() -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyList(vec![]),
        PyValue::PyInteger(clock::now()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};
    use crate::services::values::set;

    #[test]
    fn everyone_asked_about_has_no_bounty() {
        let owners = set(vec![PyValue::PyInteger(90000001)]);

        let call = Call {
            args: PyValue::PyTuple(vec![owners]),
            ..call_to("bountyProxy", "GetBounties")
        };

        let Answer::Result(answer) = super::call(&call) else {
            panic!("expected a result");
        };

        assert_eq!(
            answer.to_string(),
            "[(90000001, util.KeyVal({b\"targetID\": 90000001, b\"bounty\": 0}))]"
        );
    }

    #[test]
    fn there_are_no_rankings_or_kill_rights() {
        let ranking = answer_in_game("bountyProxy", "GetTopPilotBounties");

        assert!(ranking.starts_with("([], "));
        assert_eq!(answer_in_game("bountyProxy", "GetBounties"), "[]");
        assert_eq!(answer_in_game("bountyProxy", "GetMyKillRights"), "[]");
    }
}
