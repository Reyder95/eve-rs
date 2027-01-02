//! The places the character has saved.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // Folders, bookmarks and subfolders
        "GetMyActiveBookmarks" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
        ])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_bookmarks() {
        assert_eq!(
            answer_in_game("accessGroupBookmarkMgr", "GetMyActiveBookmarks"),
            "([], [], [])"
        );
    }
}
