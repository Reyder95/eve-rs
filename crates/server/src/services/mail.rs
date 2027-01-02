//! EVE Mail and mailing lists. Mail can't be sent yet, so every mailbox is empty.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::key_val;

/// Answers for `mailMgr` and `mailingListsMgr`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "SyncMail" => Answer::Result(mailbox()),
        "GetMailHeaders" => Answer::Result(PyValue::PyList(vec![])),
        "GetLabels" => Answer::Result(PyValue::PyDict(vec![])),
        "GetJoinedLists" => Answer::Result(PyValue::PyDict(vec![])),
        "SendMail" => Answer::Refused("Mail isn't available yet.".to_string()),
        "Join" => no_lists(),
        "Create" => no_lists(),
        _ => Answer::Unhandled,
    }
}

fn no_lists() -> Answer {
    Answer::Refused("Mailing lists aren't available yet.".to_string())
}

/// The mail the client doesn't have yet, newer and older, then which mail is read or in the trash.
fn mailbox() -> PyValue {
    key_val(vec![
        ("newMail", PyValue::PyList(vec![])),
        ("oldMail", PyValue::PyList(vec![])),
        ("mailStatus", PyValue::PyList(vec![])),
    ])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn the_mailbox_is_empty() {
        let mailbox = "util.KeyVal({b\"newMail\": [], b\"oldMail\": [], b\"mailStatus\": []})";

        assert_eq!(answer_in_game("mailMgr", "SyncMail"), mailbox);
        assert_eq!(answer_in_game("mailMgr", "GetLabels"), "{}");
        assert_eq!(answer_in_game("mailingListsMgr", "GetJoinedLists"), "{}");
    }
}
