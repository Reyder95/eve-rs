//! Contracts between players.

use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items;
use crate::packet::Call;
use crate::services::character::assets;
use crate::services::inventory::{self, stacking};
use crate::services::values::{argument, elements, integer_at, key_val, rowset};
use crate::services::wallet::no_escrow;
use crate::services::{Answer, Caller};

/// The client says there are too many results from this number on.
const MOST_RESULTS: i64 = 1000;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    match call.method.as_str() {
        "GetLoginInfo" => at_login(),
        "GetMyContractEscrow" => Answer::Result(no_escrow()),
        "CollectMyPageInfo" => Answer::Result(overview()),
        // The My Contracts tab, with a method for each of its filters
        "GetContractListForOwner" => Answer::Result(key_val(no_contracts())),
        "GetMyBids" => Answer::Result(key_val(no_contracts())),
        "GetMyExpiredContractList" => Answer::Result(key_val(no_contracts())),
        "GetMyCurrentContractList" => Answer::Result(key_val(no_contracts())),
        "SearchContracts" => Answer::Result(search_results()),
        // The pages of the Create Contract window, then its last button
        "NumOutstandingContracts" => Answer::Result(outstanding()),
        "GetItemsInDockableLocation" => items_in_station(call, caller, server),
        "GetItemsInContainer" => items_in_container(call, character, server),
        "GetNumItemsInContainers" => count_items(call, character, server),
        "SplitStack" => split_stack(call, character, server),
        "CreateContract" => Answer::Refused("Contracts aren't available yet.".to_string()),
        _ => Answer::Unhandled,
    }
}

/// How many contracts the character and their corporation have out, for the limits their skills
/// give them.
fn outstanding() -> PyValue {
    let counts = [
        "myCharTotal",
        "nonCorpForMyChar",
        "myCorpTotal",
        "nonCorpForMyCorp",
    ];

    key_val(counts.map(|name| (name, PyValue::PyInteger(0))).to_vec())
}

/// What the character can put in a contract: (station, whether it's for the corporation).
fn items_in_station(call: &Call, caller: &Caller, server: &Server) -> Answer {
    if is_for_corporation(call, 1) {
        return Answer::Result(PyValue::PyList(vec![]));
    }

    assets::items_in_station(call, caller, server)
}

/// What's in a ship: (station, ship, whether it's for the corporation, flag).
fn items_in_container(call: &Call, character: &Character, server: &Server) -> Answer {
    if is_for_corporation(call, 2) {
        return Answer::Result(PyValue::PyList(vec![]));
    }

    match integer_at(&call.args, 1) {
        Some(ship_id) => inventory::items_in(ship_id, character, server),
        None => Answer::Unhandled,
    }
}

/// How many items are in each ship, without the empty ones: (station, ships, whether it's for the
/// corporation, flag).
fn count_items(call: &Call, character: &Character, server: &Server) -> Answer {
    if is_for_corporation(call, 2) {
        return Answer::Result(PyValue::PyDict(vec![]));
    }

    let database = server.lock_database();
    let mut counts = Vec::new();

    for ship in argument(&call.args, 1).map_or(&[][..], elements) {
        let PyValue::PyInteger(ship_id) = ship else {
            return Answer::Unhandled;
        };

        match items::in_location(&database, *ship_id, character.id) {
            Ok(items) if items.is_empty() => {}
            Ok(items) => counts.push((ship.clone(), PyValue::PyInteger(items.len() as i64))),
            Err(error) => return inventory::couldnt_load(*ship_id, error),
        }
    }

    Answer::Result(PyValue::PyDict(counts))
}

/// The arguments start like the hangar's: (station, item, quantity). The window only lists the
/// items again if the answer is true.
fn split_stack(call: &Call, character: &Character, server: &Server) -> Answer {
    match stacking::split_stack(call, character, server) {
        Answer::Changed { changes, .. } => Answer::Changed {
            result: PyValue::PyBool(true),
            changes,
        },
        other => other,
    }
}

/// An NPC corporation has no items for its members to use. The client sends this as a number or as
/// true and false.
fn is_for_corporation(call: &Call, index: usize) -> bool {
    matches!(
        argument(&call.args, index),
        Some(PyValue::PyBool(true) | PyValue::PyInteger(1))
    )
}

/// A list of contracts, then the items in them by the contract's ID.
fn no_contracts() -> Vec<(&'static str, PyValue)> {
    vec![
        ("contracts", PyValue::PyList(vec![])),
        ("items", PyValue::PyDict(vec![])),
    ]
}

fn search_results() -> PyValue {
    let mut fields = no_contracts();

    fields.push(("numFound", PyValue::PyInteger(0)));
    fields.push(("searchTime", PyValue::PyInteger(0)));
    fields.push(("maxResults", PyValue::PyInteger(MOST_RESULTS)));
    key_val(fields)
}

/// The window's first page: how many contracts the character and their corporation have.
fn overview() -> PyValue {
    let counts = [
        "numOutstandingContracts",
        "numOutstandingContractsNonCorp",
        "numOutstandingContractsForCorp",
        "numRequiresAttention",
        "numRequiresAttentionCorp",
        "numInProgress",
        "numInProgressCorp",
        "numBiddingOn",
        "numBiddingOnCorp",
    ];

    let mut fields = Vec::new();

    for name in counts {
        fields.push((name, PyValue::PyInteger(0)));
    }

    fields.push(("outstandingContracts", PyValue::PyList(vec![])));
    key_val(fields)
}

/// The contracts the client tells the player about when they enter the game.
fn at_login() -> Answer {
    let needs_attention = rowset(&["contractID", "state"], vec![]);
    let assigned = rowset(&["contractID", "issuerID"], vec![]);

    let in_progress = rowset(
        &["contractID", "startStationID", "endStationID", "expires"],
        vec![],
    );

    Answer::Result(key_val(vec![
        ("needsAttention", needs_attention),
        ("inProgress", in_progress),
        ("assignedToMe", assigned),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    const ROPE: i64 = 101;
    const STATION_ID: i64 = 2000;
    const SHIP_ID: i64 = 1_000_000_000_001;

    /// Bob in his ship, with five rope in the hangar and two in the cargo hold. Someone else has
    /// rope in both places too. The ID is the rope in the hangar.
    fn bob_with_rope() -> (Server, Caller, i64) {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;

        let rope = {
            let database = server.lock_database();

            let give = |owner, place, flag, quantity| {
                items::create_stack(&database, ROPE, owner, place, flag, quantity).unwrap()
            };

            give(999, STATION_ID, HANGAR_FLAG, 5);
            give(999, SHIP_ID, CARGO_FLAG, 5);
            give(bob, SHIP_ID, CARGO_FLAG, 2);
            give(bob, STATION_ID, HANGAR_FLAG, 5).id
        };

        (server, caller, rope)
    }

    fn ask(method: &str, args: Vec<PyValue>, server: &Server, caller: &Caller) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("contractProxy", method)
        };

        super::call(&call, caller, server)
    }

    fn count(answer: Answer) -> usize {
        match answer {
            Answer::Result(PyValue::PyList(rows)) => rows.len(),
            other => panic!("expected a list, got {other:?}"),
        }
    }

    #[test]
    fn the_character_can_pick_their_own_items() {
        let (server, caller, _) = bob_with_rope();
        let station = PyValue::PyInteger(STATION_ID);
        let ship = PyValue::PyInteger(SHIP_ID);
        let corporation = PyValue::PyInteger(1);
        let character = PyValue::PyBool(false);

        let method = "GetItemsInDockableLocation";
        let own = vec![station.clone(), character.clone()];
        let corporations = vec![station.clone(), corporation.clone()];

        // The ship and the rope
        assert_eq!(count(ask(method, own, &server, &caller)), 2);
        assert_eq!(count(ask(method, corporations, &server, &caller)), 0);

        let method = "GetItemsInContainer";
        let own = vec![station.clone(), ship.clone(), character.clone()];
        let corporations = vec![station.clone(), ship.clone(), corporation];

        assert_eq!(count(ask(method, own, &server, &caller)), 1);
        assert_eq!(count(ask(method, corporations, &server, &caller)), 0);
        assert_eq!(ask(method, vec![], &server, &caller), Answer::Unhandled);

        // The second one has nothing in it
        let ships = PyValue::PyList(vec![ship.clone(), PyValue::PyInteger(SHIP_ID + 1000)]);
        let args = vec![station, ships, character];
        let counts = PyValue::PyDict(vec![(ship, PyValue::PyInteger(1))]);

        assert_eq!(
            ask("GetNumItemsInContainers", args, &server, &caller),
            Answer::Result(counts)
        );
    }

    #[test]
    fn a_stack_can_be_split() {
        let (server, caller, rope) = bob_with_rope();
        let args = [STATION_ID, rope, 2, 0, HANGAR_FLAG].map(PyValue::PyInteger);

        match ask("SplitStack", args.to_vec(), &server, &caller) {
            Answer::Changed { result, changes } => {
                assert_eq!(result, PyValue::PyBool(true));
                assert_eq!(changes.len(), 2);
            }
            other => panic!("expected changes, got {other:?}"),
        }

        let too_many = [STATION_ID, rope, 50, 0, HANGAR_FLAG].map(PyValue::PyInteger);
        let refused = ask("SplitStack", too_many.to_vec(), &server, &caller);
        assert!(matches!(refused, Answer::Refused(_)));
    }

    #[test]
    fn a_contract_cant_be_created_yet() {
        let counts = answer_in_game("contractProxy", "NumOutstandingContracts");
        let (server, caller) = bob_in_game();
        let created = ask("CreateContract", vec![], &server, &caller);

        assert!(counts.starts_with("util.KeyVal({b\"myCharTotal\": 0, "));
        assert!(matches!(created, Answer::Refused(_)));
    }

    #[test]
    fn there_are_no_contracts() {
        let answer = answer_in_game("contractProxy", "GetLoginInfo");

        assert!(answer.starts_with("util.KeyVal({b\"needsAttention\": "));
        assert!(answer.contains("b\"assignedToMe\": "));
        assert_eq!(answer.matches("b\"lines\": []").count(), 3);
    }

    #[test]
    fn every_list_of_contracts_is_empty() {
        let methods = [
            "GetContractListForOwner",
            "GetMyBids",
            "GetMyExpiredContractList",
            "GetMyCurrentContractList",
        ];

        for method in methods {
            let answer = answer_in_game("contractProxy", method);
            assert_eq!(answer, "util.KeyVal({b\"contracts\": [], b\"items\": {}})");
        }

        assert_eq!(
            answer_in_game("contractProxy", "SearchContracts"),
            "util.KeyVal({b\"contracts\": [], b\"items\": {}, b\"numFound\": 0, \
             b\"searchTime\": 0, b\"maxResults\": 1000})"
        );
    }

    #[test]
    fn the_first_page_counts_no_contracts() {
        let answer = answer_in_game("contractProxy", "CollectMyPageInfo");

        assert!(answer.starts_with("util.KeyVal({b\"numOutstandingContracts\": 0, "));
        assert!(answer.ends_with("b\"outstandingContracts\": []})"));
    }
}
