//! Contracts between players.

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{key_val, rowset};
use crate::services::wallet::no_escrow;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetLoginInfo" => at_login(),
        "GetMyContractEscrow" => Answer::Result(no_escrow()),
        _ => Answer::Unhandled,
    }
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
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_contracts() {
        let answer = answer_in_game("contractProxy", "GetLoginInfo");

        assert!(answer.starts_with("util.KeyVal({b\"needsAttention\": "));
        assert!(answer.contains("b\"assignedToMe\": "));
        assert_eq!(answer.matches("b\"lines\": []").count(), 3);
    }
}
