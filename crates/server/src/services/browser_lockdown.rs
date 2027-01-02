//! The `browserLockdownSvc` service: websites that can't be linked in chat.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

/// The MD5 of `[]`. The client compares it with the list it saved.
const EMPTY_LIST_HASH: &str = "d751713988987e9331980363e24189ce";

/// The client needs a list before it can open a chat channel. Without one it loses the first
/// player it's told about.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetFlaggedSitesHash" => Answer::Result(text(EMPTY_LIST_HASH)),
        "GetFlaggedSitesList" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn no_sites_are_flagged() {
        let hash = answer_in_game("browserLockdownSvc", "GetFlaggedSitesHash");
        assert_eq!(hash, "b\"d751713988987e9331980363e24189ce\"");

        let list = answer_in_game("browserLockdownSvc", "GetFlaggedSitesList");
        assert_eq!(list, "[]");
    }
}
