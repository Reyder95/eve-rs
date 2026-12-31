//! The character's money and loyalty points. Nothing gives them any yet.

use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::empty_table;

/// Loyalty points are kept apart for each corporation that gives them out.
const LOYALTY_COLUMNS: &[(&str, DbType)] =
    &[("issuerCorpID", DbType::I4), ("loyaltyPoints", DbType::I4)];

/// Answers for `account` and `LPSvc`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetCashBalance" => Answer::Result(PyValue::PyFloat(0.0)),
        "GetTransactions" => Answer::Result(PyValue::PyList(Vec::new())),
        "GetAllMyCharacterWalletLPBalances" => Answer::Result(empty_table(LOYALTY_COLUMNS)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn the_wallet_is_empty() {
        // A float, like the recording's #338
        assert_eq!(answer_in_game("account", "GetCashBalance"), "0.0");
        assert_eq!(answer_in_game("account", "GetTransactions"), "[]");

        let points = answer_in_game("LPSvc", "GetAllMyCharacterWalletLPBalances");

        assert!(points.contains("((b\"issuerCorpID\", 3), (b\"loyaltyPoints\", 3))"));
    }
}
