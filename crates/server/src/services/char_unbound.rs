//! The account before a character is picked: what the character selection screen shows.

use wire::PyValue;

use crate::packet::Call;
use crate::services::values::{key_val, text};
use crate::services::{Answer, Caller};

const CHARACTER_SLOTS: i64 = 3;

/// 2100-01-01 on EVE's clock: every account is subscribed for good.
const SUBSCRIPTION_END: i64 = 157_469_184_000_000_000;

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.method.as_str() {
        "GetCharacterSelectionData" => Answer::Result(selection_data(caller)),
        _ => Answer::Unhandled,
    }
}

/// The account, its extra skill training slots, its characters, and their wars.
fn selection_data(caller: &Caller) -> PyValue {
    let account = key_val(vec![
        ("characterSlots", PyValue::PyInteger(CHARACTER_SLOTS)),
        ("userName", text(&caller.account_name)),
        ("creationDate", PyValue::PyInteger(caller.created)),
        ("subscriptionEndTime", PyValue::PyInteger(SUBSCRIPTION_END)),
        ("maxCharacterSlots", PyValue::PyInteger(CHARACTER_SLOTS)),
    ]);

    // No characters can be made yet, so there's no training and there are no wars
    PyValue::PyTuple(vec![
        PyValue::PyList(vec![account]),
        PyValue::PyTuple(vec![]),
        PyValue::PyList(vec![]),
        PyValue::PyList(vec![]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{call_to, caller};

    #[test]
    fn an_account_with_no_characters_looks_like_the_recording() {
        let call = call_to("charUnboundMgr", "GetCharacterSelectionData");

        let account = key_val(vec![
            ("characterSlots", PyValue::PyInteger(3)),
            ("userName", text("Scarlet")),
            ("creationDate", PyValue::PyInteger(134_400_000_000_000_000)),
            (
                "subscriptionEndTime",
                PyValue::PyInteger(157_469_184_000_000_000),
            ),
            ("maxCharacterSlots", PyValue::PyInteger(3)),
        ]);

        let expected = PyValue::PyTuple(vec![
            PyValue::PyList(vec![account]),
            PyValue::PyTuple(vec![]),
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
        ]);

        assert_eq!(super::call(&call, &caller()), Answer::Result(expected));
    }

    #[test]
    fn other_methods_are_unhandled() {
        let call = call_to("charUnboundMgr", "GetCharOmegaDowngradeStatus");

        assert_eq!(super::call(&call, &caller()), Answer::Unhandled);
    }
}
