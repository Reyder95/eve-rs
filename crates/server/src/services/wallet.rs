//! The character's money and loyalty points. Nothing adds to them yet.

use wire::{DbType, PyValue};

use crate::characters::wallet;
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::{empty_table, integer_at, key_val, text};
use crate::services::{Answer, Caller};

/// The balance of a character's own wallet, in the client's notification.
const CASH: &str = "cash";

/// Loyalty points are kept apart for each corporation that gives them out.
const LOYALTY_COLUMNS: &[(&str, DbType)] =
    &[("issuerCorpID", DbType::I4), ("loyaltyPoints", DbType::I4)];

/// The first argument of `GetCashBalance` when it's about the corporation's wallet. It's 0 for the
/// character's.
const CORPORATION_WALLET: i64 = 1;

/// Answers for `account`, `LPSvc`, `LPStoreMgr` and `rewardMgr`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetCashBalance" => balance(call, caller, server),
        "GetTransactions" => Answer::Result(PyValue::PyList(Vec::new())),
        "GetAllMyCharacterWalletLPBalances" => Answer::Result(empty_table(LOYALTY_COLUMNS)),
        // What a corporation sells for its loyalty points
        "GetAvailableOffersFromCorp" => Answer::Result(PyValue::PyList(Vec::new())),
        // The loyalty points earned in incursions
        "GetRewardLPLogs" => Answer::Result(PyValue::PyList(Vec::new())),
        // What strangers pay to contact the character. None is no price
        "GetDefaultContactCost" => Answer::Result(PyValue::PyNone),
        _ => Answer::Unhandled,
    }
}

/// Always a decimal, because the client's wallet does its sums with those.
fn balance(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    // Corporations don't have wallets yet
    if integer_at(&call.args, 0) == Some(CORPORATION_WALLET) {
        return Answer::Result(PyValue::PyFloat(0.0));
    }

    match wallet::find_balance(&server.lock_database(), character.id) {
        Ok(cents) => Answer::Result(PyValue::PyFloat(wallet::to_isk(cents))),
        Err(error) => {
            println!("Couldn't load the wallet of {}: {error}", character.name);
            Answer::Refused("The server couldn't load your wallet.".to_string())
        }
    }
}

/// The notification for a character's new balance, in cents: its name and arguments.
pub fn balance_notice(character_id: i64, cents: i64) -> (&'static str, PyValue) {
    let args = vec![
        text(CASH),
        PyValue::PyInteger(character_id),
        PyValue::PyFloat(wallet::to_isk(cents)),
    ];

    ("OnAccountChange", PyValue::PyTuple(args))
}

/// What the character's items are worth, then their PLEX. Characters don't have PLEX yet.
pub fn asset_worth(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();

    match wallet::asset_worth(&database, &server.game_data, character.id) {
        Ok(worth) => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyFloat(worth),
            PyValue::PyFloat(0.0),
        ])),
        Err(error) => {
            println!("Couldn't add up the items of {}: {error}", character.name);
            Answer::Refused("The server couldn't load your assets.".to_string())
        }
    }
}

/// The ISK and items held for the character's market orders or contracts. They don't have any yet.
pub fn no_escrow() -> PyValue {
    key_val(vec![
        ("iskEscrow", PyValue::PyFloat(0.0)),
        ("itemsEscrow", PyValue::PyFloat(0.0)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    #[test]
    fn a_new_character_has_the_starting_isk() {
        // A float, like the recording's #338
        assert_eq!(answer_in_game("account", "GetCashBalance"), "100000.0");
    }

    #[test]
    fn the_corporation_wallet_is_not_the_characters() {
        let (server, caller) = bob_in_game();

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(CORPORATION_WALLET)]),
            ..call_to("account", "GetCashBalance")
        };

        let empty = Answer::Result(PyValue::PyFloat(0.0));

        assert_eq!(super::call(&call, &caller, &server), empty);
    }

    #[test]
    fn assets_and_escrow_have_a_worth() {
        let escrow = "util.KeyVal({b\"iskEscrow\": 0.0, b\"itemsEscrow\": 0.0})";

        // The dinghy Bob starts with
        assert_eq!(answer_in_game("charMgr", "GetAssetWorth"), "(250.0, 0.0)");
        assert_eq!(answer_in_game("marketProxy", "GetCharEscrow"), escrow);

        assert_eq!(
            answer_in_game("contractProxy", "GetMyContractEscrow"),
            escrow
        );
    }

    #[test]
    fn there_are_no_transactions_or_loyalty_points() {
        assert_eq!(answer_in_game("account", "GetTransactions"), "[]");
        assert_eq!(answer_in_game("marketProxy", "CharGetTransactions"), "[]");
        assert_eq!(answer_in_game("rewardMgr", "GetRewardLPLogs"), "[]");

        let offers = answer_in_game("LPStoreMgr", "GetAvailableOffersFromCorp");
        assert_eq!(offers, "[]");

        let points = answer_in_game("LPSvc", "GetAllMyCharacterWalletLPBalances");

        assert!(points.contains("((b\"issuerCorpID\", 3), (b\"loyaltyPoints\", 3))"));
    }
}
