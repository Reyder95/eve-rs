//! The account before a character is picked: what the character selection screen shows.

use wire::PyValue;

use crate::packet::Call;
use crate::services::values::{key_val, text};
use crate::services::{Answer, Caller};

const CHARACTER_SLOTS: i64 = 3;

/// 2100-01-01 on EVE's clock: an Omega account is subscribed for good.
const SUBSCRIPTION_END: i64 = 157_469_184_000_000_000;

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.method.as_str() {
        "GetCharacterSelectionData" => Answer::Result(selection_data(caller)),
        // Groups CCP sorts players into, to try things out on some of them
        "GetCohortsForUser" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The account, its extra skill training slots, its characters, and their wars.
fn selection_data(caller: &Caller) -> PyValue {
    // No characters can be made yet, so there's no training and there are no wars
    PyValue::PyTuple(vec![
        PyValue::PyList(vec![account_details(caller)]),
        PyValue::PyTuple(vec![]),
        PyValue::PyList(vec![]),
        PyValue::PyList(vec![]),
    ])
}

fn account_details(caller: &Caller) -> PyValue {
    // An Alpha account has no subscription. None for it is our guess: no recording has one
    let subscription_end = if caller.omega {
        PyValue::PyInteger(SUBSCRIPTION_END)
    } else {
        PyValue::PyNone
    };

    key_val(vec![
        ("characterSlots", PyValue::PyInteger(CHARACTER_SLOTS)),
        ("userName", text(&caller.account_name)),
        ("creationDate", PyValue::PyInteger(caller.created)),
        ("subscriptionEndTime", subscription_end),
        ("maxCharacterSlots", PyValue::PyInteger(CHARACTER_SLOTS)),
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
    fn an_alpha_account_has_no_subscription_end() {
        let alpha = Caller {
            omega: false,
            ..caller()
        };

        let expected = key_val(vec![
            ("characterSlots", PyValue::PyInteger(3)),
            ("userName", text("Scarlet")),
            ("creationDate", PyValue::PyInteger(134_400_000_000_000_000)),
            ("subscriptionEndTime", PyValue::PyNone),
            ("maxCharacterSlots", PyValue::PyInteger(3)),
        ]);

        assert_eq!(account_details(&alpha), expected);
    }

    #[test]
    fn there_are_no_cohorts() {
        let call = call_to("charUnboundMgr", "GetCohortsForUser");

        let expected = Answer::Result(PyValue::PyList(vec![]));

        assert_eq!(super::call(&call, &caller()), expected);
    }

    #[test]
    fn other_methods_are_unhandled() {
        let call = call_to("charUnboundMgr", "GetCharOmegaDowngradeStatus");

        assert_eq!(super::call(&call, &caller()), Answer::Unhandled);
    }
}
