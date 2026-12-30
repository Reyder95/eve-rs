//! The character's settings and contacts.

use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{empty_table, key_val, text};

/// Python bytecode the client runs before it sends CCP statistics about the player's settings.
/// This is the recording's, a function that only returns an empty dict.
const SETTINGS_STATISTICS: &[u8] = b"c\0\0\0\0\0\0\0\0\x01\0\0\0C\0\0\0s\x04\0\0\0i\0\0S\
    (\x01\0\0\0N(\0\0\0\0(\0\0\0\0(\0\0\0\0(\0\0\0\0\
    s\x08\0\0\0<string>t\x01\0\0\0f\x01\0\0\0s\0\0\0\0";

const CONTACT_COLUMNS: &[(&str, DbType)] = &[
    ("contactID", DbType::I4),
    ("inWatchlist", DbType::Bool),
    ("relationshipID", DbType::R8),
    ("labelMask", DbType::I8),
];

const BLOCKED_COLUMNS: &[(&str, DbType)] = &[("senderID", DbType::I4)];

const ONLINE_COLUMNS: &[(&str, DbType)] = &[("contactID", DbType::I4), ("online", DbType::Bool)];

/// Answers for `charMgr` and `onlineStatus`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetCharacterSettings" => Answer::Result(settings()),
        "GetSettingsInfo" => {
            let code = PyValue::PyBuffer(SETTINGS_STATISTICS.to_vec());
            Answer::Result(PyValue::PyTuple(vec![code, PyValue::PyInteger(0)]))
        }
        "GetContactList" => {
            let contacts = key_val(vec![
                ("addresses", empty_table(CONTACT_COLUMNS)),
                ("blocked", empty_table(BLOCKED_COLUMNS)),
            ]);

            Answer::Result(contacts)
        }
        // Which contacts are in the game
        "GetInitialState" => Answer::Result(empty_table(ONLINE_COLUMNS)),
        _ => Answer::Unhandled,
    }
}

/// The settings the client keeps on the server, such as the mail window's. None are saved yet.
fn settings() -> PyValue {
    // The recording has this too, beside the settings
    let fields = vec![(text("__doc__"), text("Settings KeyVal/Dictionary"))];

    PyValue::PyObject {
        name: "utillib.KeyVal".to_string(),
        args: Box::new(PyValue::PyDict(fields)),
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_settings() {
        assert_eq!(
            answer_in_game("charMgr", "GetCharacterSettings"),
            "utillib.KeyVal({b\"__doc__\": b\"Settings KeyVal/Dictionary\"})"
        );
    }

    #[test]
    fn the_bytecode_is_the_recordings() {
        let answer = answer_in_game("charMgr", "GetSettingsInfo");

        // The recording's #131
        let recorded = r#"(buffer(b"c\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00C\x00\x00\x00s\x04\x00\x00\x00i\x00\x00S(\x01\x00\x00\x00N(\x00\x00\x00\x00(\x00\x00\x00\x00(\x00\x00\x00\x00(\x00\x00\x00\x00s\x08\x00\x00\x00<string>t\x01\x00\x00\x00f\x01\x00\x00\x00s\x00\x00\x00\x00"), 0)"#;

        assert_eq!(answer, recorded);
    }

    // The recording's #169 and #170, without their one contact
    #[test]
    fn there_are_no_contacts() {
        let contacts = "util.KeyVal({b\"addresses\": \
            ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"contactID\", 3), \
            (b\"inWatchlist\", 11), (b\"relationshipID\", 5), (b\"labelMask\", 20)),)))})), \
            b\"blocked\": ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"senderID\", 3),),)))}))})";

        let online = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"contactID\", 3), \
            (b\"online\", 11)),)))}))";

        assert_eq!(answer_in_game("charMgr", "GetContactList"), contacts);
        assert_eq!(answer_in_game("onlineStatus", "GetInitialState"), online);
    }
}
