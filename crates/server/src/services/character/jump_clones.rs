//! Jump clones: other bodies the character can move to. They can't be installed yet, so nobody
//! has any.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{key_val, rowset, text};

/// One of the client's own texts, shown on the button that installs a clone.
const NOT_POSSIBLE: &str = "UI/Medical/Errors/UnknownValidationError";

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetCloneState" => Answer::Result(clone_state()),
        // The reasons a clone can't be installed here. An empty list turns the button on
        "ValidateInstallJumpClone" => Answer::Result(PyValue::PyList(vec![text(NOT_POSSIBLE)])),
        _ => Answer::Unhandled,
    }
}

/// The clones, the implants in them, and the last time the character moved to one. The client
/// asks for this before it makes any of the character sheet's tabs.
fn clone_state() -> PyValue {
    let clones = rowset(&["jumpCloneID", "locationID", "cloneName"], vec![]);
    let implants = rowset(&["jumpCloneID", "typeID"], vec![]);

    key_val(vec![
        ("clones", clones),
        ("implants", implants),
        ("timeLastJump", PyValue::PyInteger(0)),
    ])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_clones() {
        let state = "util.KeyVal({b\"clones\": eve.common.script.sys.rowset.Rowset(\
            {b\"header\": [b\"jumpCloneID\", b\"locationID\", b\"cloneName\"], \
            b\"RowClass\": util.Row, b\"lines\": []}), \
            b\"implants\": eve.common.script.sys.rowset.Rowset(\
            {b\"header\": [b\"jumpCloneID\", b\"typeID\"], \
            b\"RowClass\": util.Row, b\"lines\": []}), b\"timeLastJump\": 0})";

        assert_eq!(answer_in_game("jumpCloneSvc", "GetCloneState"), state);
    }

    #[test]
    fn a_clone_cannot_be_installed() {
        assert_eq!(
            answer_in_game("jumpCloneSvc", "ValidateInstallJumpClone"),
            "[b\"UI/Medical/Errors/UnknownValidationError\"]"
        );
    }
}
