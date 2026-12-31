//! What an account has outside of its characters.

use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::empty_table;

const REDEEM_TOKEN_COLUMNS: &[(&str, DbType)] = &[
    ("tokenID", DbType::I4),
    ("massTokenID", DbType::I4),
    ("typeID", DbType::I4),
    ("quantity", DbType::I4),
    ("blueprintRuns", DbType::I4),
    ("blueprintMaterialLevel", DbType::I4),
    ("blueprintProductivityLevel", DbType::I4),
    ("label", DbType::WStr),
    ("description", DbType::WStr),
    ("dateTime", DbType::FileTime),
    ("expireDateTime", DbType::FileTime),
    ("availableDateTime", DbType::FileTime),
    ("stationID", DbType::I8),
    ("soulbound", DbType::I4),
];

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // Items waiting in the redeeming queue. Nothing gives them out yet
        "GetRedeemTokens" => Answer::Result(empty_table(REDEEM_TOKEN_COLUMNS)),
        // The extra characters the account can train at once, and until when
        "GetMultiCharactersTrainingSlots" => Answer::Result(PyValue::PyDict(vec![])),
        "UserLogOffCharacter" => Answer::Left,
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to};

    #[test]
    fn there_are_no_extra_training_slots() {
        let answer = answer_in_game("userSvc", "GetMultiCharactersTrainingSlots");

        assert_eq!(answer, "{}");
    }

    #[test]
    fn there_is_nothing_to_redeem() {
        let call = call_to("userSvc", "GetRedeemTokens");

        let answer = match super::call(&call) {
            Answer::Result(answer) => answer,
            other => panic!("expected a table, got {other:?}"),
        };

        // The recording's #54, without its rows
        let recorded = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
                        {b\"header\": ObjectEx1((blue.DBRowDescriptor, \
                        (((b\"tokenID\", 3), (b\"massTokenID\", 3), (b\"typeID\", 3), \
                        (b\"quantity\", 3), (b\"blueprintRuns\", 3), \
                        (b\"blueprintMaterialLevel\", 3), (b\"blueprintProductivityLevel\", 3), \
                        (b\"label\", 130), (b\"description\", 130), (b\"dateTime\", 64), \
                        (b\"expireDateTime\", 64), (b\"availableDateTime\", 64), \
                        (b\"stationID\", 20), (b\"soulbound\", 3)),)))}))";

        assert_eq!(answer.to_string(), recorded);
    }
}
