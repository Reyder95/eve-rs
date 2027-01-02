//! The character's settings and contacts.

use wire::{DbType, PyValue};

use crate::characters::biography;
use crate::characters::saved::Character;
use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::character::{asked_about, assets, home_station, notepad, notes};
use crate::services::character_details::character_type;
use crate::services::values::{empty_table, key_val, rowset, text, text_at};
use crate::services::{Answer, Caller, wallet};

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
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetPublicInfo" => public_info(call, server),
        "GetPublicInfo3" => more_public_info(call, server),
        "GetCharacterDescription" => biography(call, server),
        "SetCharacterDescription" => save_biography(call, caller, server),
        "GetNote" => notes::note(call, caller, server),
        "SetNote" => notes::save_note(call, caller, server),
        "ListStations" => assets::stations(caller, server),
        "ListStationItems" => assets::items_in_station(call, caller, server),
        "ListIncludingContainers" => assets::items_in_all_stations(caller, server),
        "GetAssetWorth" => wallet::asset_worth(caller, server),
        "GetHomeStationRow" => home_station::home_station_row(caller, server),
        "GetRecentShipKillsAndLosses" => Answer::Result(PyValue::PyList(vec![])),
        "GetCharacterSettings" => Answer::Result(settings()),
        "GetPrivateInfoOnCorpChange" => joined_corporation(caller),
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
        // The labels for contacts
        "GetLabels" => Answer::Result(PyValue::PyDict(vec![])),
        "GetOwnerNoteLabels" | "GetOwnerNote" | "AddOwnerNote" | "EditOwnerNote"
        | "RemoveOwnerNote" => notepad::call(call, caller, server),
        // Which contacts are in the game
        "GetInitialState" => Answer::Result(empty_table(ONLINE_COLUMNS)),
        _ => Answer::Unhandled,
    }
}

fn biography(call: &Call, server: &Server) -> Answer {
    match asked_about(call, server) {
        Ok(character) => Answer::Result(biography_of(&character, server)),
        Err(answer) => *answer,
    }
}

/// Empty if it can't be loaded.
fn biography_of(character: &Character, server: &Server) -> PyValue {
    let biography = match biography::find(&server.lock_database(), character.id) {
        Ok(biography) => biography,
        Err(error) => {
            println!("Couldn't load the biography of {}: {error}", character.name);
            String::new()
        }
    };

    PyValue::PyUnicodeString(biography)
}

/// The client saves the biography when the player leaves its tab.
fn save_biography(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let biography = match text_at(&call.args, 0) {
        Some(biography) => biography,
        None => return Answer::Unhandled,
    };

    if biography.chars().count() > biography::MAX_LENGTH {
        let reason = "This biography is too long.";
        return Answer::Refused(reason.to_string());
    }

    match biography::save(&server.lock_database(), character.id, &biography) {
        Ok(()) => Answer::Result(PyValue::PyNone),
        Err(error) => {
            println!("Couldn't save the biography of {}: {error}", character.name);

            let reason = "The server couldn't save this biography.";
            Answer::Refused(reason.to_string())
        }
    }
}

/// What anyone can see about a character, which the character sheet uses too.
fn public_info(call: &Call, server: &Server) -> Answer {
    let character = match asked_about(call, server) {
        Ok(character) => character,
        Err(answer) => return *answer,
    };

    let type_id = character_type(character.bloodline_id);
    let created = PyValue::PyInteger(clock::from_unix_seconds(character.created_at));

    // The fields and their order are the recording's
    Answer::Result(key_val(vec![
        ("characterID", PyValue::PyInteger(character.id)),
        ("characterName", text(&character.name)),
        ("typeID", PyValue::PyInteger(type_id)),
        ("raceID", PyValue::PyInteger(character.race_id)),
        ("bloodlineID", PyValue::PyInteger(character.bloodline_id)),
        ("ancestryID", PyValue::PyInteger(character.ancestry_id)),
        ("schoolID", PyValue::PyInteger(character.school_id)),
        ("careerID", PyValue::PyNone),
        ("careerSpecialityID", PyValue::PyNone),
        ("gender", PyValue::PyBool(character.gender != 0)),
        ("createDateTime", created.clone()),
        (
            "corporationID",
            PyValue::PyInteger(character.corporation_id),
        ),
        // Nobody can change corporations yet
        ("corporationDateTime", created),
        ("allianceID", PyValue::PyNone),
        ("warFactionID", PyValue::PyNone),
        ("age", PyValue::PyInteger(0)),
        ("description", biography_of(&character, server)),
    ]))
}

/// The rest of what anyone can see, as a table with one row. The start is when the character
/// joined their corporation.
fn more_public_info(call: &Call, server: &Server) -> Answer {
    let character = match asked_about(call, server) {
        Ok(character) => character,
        Err(answer) => return *answer,
    };

    let joined = clock::from_unix_seconds(character.created_at);

    let columns = [
        "bounty",
        "title",
        "startDateTime",
        "description",
        "corporationID",
        "militiaFactionID",
        "bloodlineID",
    ];

    let row = vec![
        PyValue::PyFloat(0.0),
        text(""),
        PyValue::PyInteger(joined),
        biography_of(&character, server),
        PyValue::PyInteger(character.corporation_id),
        PyValue::PyNone,
        PyValue::PyInteger(character.bloodline_id),
    ];

    Answer::Result(rowset(&columns, vec![row]))
}

/// The character's corporation, and when they joined it. Nobody can change corporations yet, so
/// that's when the character was made.
fn joined_corporation(caller: &Caller) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let joined = clock::from_unix_seconds(character.created_at);

    Answer::Result(key_val(vec![
        (
            "corporationID",
            PyValue::PyInteger(character.corporation_id),
        ),
        ("corporationDateTime", PyValue::PyInteger(joined)),
    ]))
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
    use super::*;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    // Shaped like the recording's #193
    #[test]
    fn anyone_can_see_a_characters_public_info() {
        let (server, caller) = bob_in_game();

        server
            .lock_database()
            .execute("UPDATE characters SET created_at = 0", [])
            .unwrap();

        let mut call = call_to("charMgr", "GetPublicInfo");
        call.args = PyValue::PyTuple(vec![PyValue::PyInteger(90_000_001)]);

        let answer = match super::call(&call, &caller, &server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        };

        let expected = "util.KeyVal({b\"characterID\": 90000001, b\"characterName\": b\"Bob\", \
            b\"typeID\": 1386, b\"raceID\": 2, b\"bloodlineID\": 14, b\"ancestryID\": 64, \
            b\"schoolID\": 30, b\"careerID\": None, b\"careerSpecialityID\": None, \
            b\"gender\": False, b\"createDateTime\": 116444736000000000, \
            b\"corporationID\": 5, b\"corporationDateTime\": 116444736000000000, \
            b\"allianceID\": None, b\"warFactionID\": None, b\"age\": 0, b\"description\": \"\"})";

        assert_eq!(answer, expected);

        call.method = "GetPublicInfo3".to_string();

        let answer = match super::call(&call, &caller, &server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        };

        let row = "b\"lines\": [[0.0, b\"\", 116444736000000000, \"\", 5, None, 14]]})";
        assert!(answer.ends_with(row), "{answer}");
    }

    #[test]
    fn a_biography_is_saved() {
        let (server, caller) = bob_in_game();
        let biography = PyValue::PyUnicodeString("<b>Rower</b>, né Robert".to_string());

        let mut save = call_to("charMgr", "SetCharacterDescription");
        save.args = PyValue::PyTuple(vec![biography.clone()]);

        let mut load = call_to("charMgr", "GetCharacterDescription");
        load.args = PyValue::PyTuple(vec![PyValue::PyInteger(90_000_001)]);

        let empty = PyValue::PyUnicodeString(String::new());

        assert_eq!(super::call(&load, &caller, &server), Answer::Result(empty));

        assert_eq!(
            super::call(&save, &caller, &server),
            Answer::Result(PyValue::PyNone)
        );

        assert_eq!(
            super::call(&load, &caller, &server),
            Answer::Result(biography)
        );

        // Other players see it in the character's window
        for method in ["GetPublicInfo", "GetPublicInfo3"] {
            load.method = method.to_string();

            let answer = match super::call(&load, &caller, &server) {
                Answer::Result(answer) => answer.to_string(),
                other => panic!("expected a result, got {other:?}"),
            };

            assert!(answer.contains("Rower"), "{answer}");
        }
    }

    #[test]
    fn a_biography_has_a_longest_length() {
        let (server, caller) = bob_in_game();

        let mut call = call_to("charMgr", "SetCharacterDescription");
        let longest = "é".repeat(biography::MAX_LENGTH);
        let too_long = format!("{longest}é");

        call.args = PyValue::PyTuple(vec![PyValue::PyUnicodeString(longest)]);

        assert_eq!(
            super::call(&call, &caller, &server),
            Answer::Result(PyValue::PyNone)
        );

        call.args = PyValue::PyTuple(vec![PyValue::PyUnicodeString(too_long)]);

        assert_eq!(
            super::call(&call, &caller, &server),
            Answer::Refused("This biography is too long.".to_string())
        );
    }

    #[test]
    fn there_are_no_fights() {
        let fights = answer_in_game("charMgr", "GetRecentShipKillsAndLosses");
        assert_eq!(fights, "[]");
    }

    #[test]
    fn the_character_joined_their_first_corporation() {
        let answer = answer_in_game("charMgr", "GetPrivateInfoOnCorpChange");
        let start = "util.KeyVal({b\"corporationID\": 5, b\"corporationDateTime\": 1";

        assert!(answer.starts_with(start), "{answer}");
    }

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
