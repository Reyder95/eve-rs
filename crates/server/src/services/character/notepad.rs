//! The Notepad's notes and folders. Part of `charMgr`.
//!
//! Each entry has a label that starts with its kind: `N:` and the name of a note, or `S:` and the
//! name of a setting. The folders are in the setting `Folders`. The client splits a long setting
//! over several entries with the same label.

use wire::PyValue;

use crate::characters::notepad;
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::{integer_at, key_val, text_at};
use crate::services::{Answer, Caller};

/// In characters. The client's settings are split at this length, and its notes are shorter.
const MAX_TEXT: usize = 6_000;

/// In characters. The client's names for notes have up to 80.
const MAX_LABEL: usize = 100;

/// One entry that starts with anything else can stop the client's Notepad from loading.
const KINDS: [&str; 3] = ["N:", "S:", "I:"];

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    let answer = match call.method.as_str() {
        "GetOwnerNoteLabels" => labels(character.id, server),
        "GetOwnerNote" => entry(call, character.id, server),
        "AddOwnerNote" => add(call, character.id, server),
        "EditOwnerNote" => edit(call, character.id, server),
        "RemoveOwnerNote" => remove(call, character.id, server),
        _ => Ok(Answer::Unhandled),
    };

    answer.unwrap_or_else(|error| {
        println!("{} failed for {}: {error}", call.method, character.name);
        refused("The server couldn't load or save your notes.")
    })
}

fn refused(reason: &str) -> Answer {
    Answer::Refused(reason.to_string())
}

fn labels(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let labels = notepad::labels(&server.lock_database(), character_id)?;

    let rows = labels.into_iter().map(|(id, label)| {
        key_val(vec![
            ("noteID", PyValue::PyInteger(id)),
            ("label", PyValue::PyUnicodeString(label)),
        ])
    });

    Ok(Answer::Result(PyValue::PyList(rows.collect())))
}

/// One entry: (ID). The client reads it from a list.
fn entry(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    let Some(entry) = notepad::find(&server.lock_database(), character_id, id)? else {
        return Ok(refused("This note doesn't exist."));
    };

    let row = key_val(vec![
        ("noteID", PyValue::PyInteger(id)),
        ("label", PyValue::PyUnicodeString(entry.label)),
        ("note", PyValue::PyUnicodeString(entry.text)),
    ]);

    Ok(Answer::Result(PyValue::PyList(vec![row])))
}

/// A new entry: (label, text). The answer is its ID.
fn add(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let (Some(label), Some(text)) = (text_at(&call.args, 0), text_at(&call.args, 1)) else {
        return Ok(Answer::Unhandled);
    };

    if let Some(reason) = problem(&label, &text) {
        return Ok(refused(reason));
    }

    let id = notepad::add(&server.lock_database(), character_id, &label, &text)?;

    Ok(match id {
        Some(id) => Answer::Result(PyValue::PyInteger(id)),
        None => refused("Your Notepad is full. Delete some notes first."),
    })
}

/// Changes an entry: (ID, label, text). Renaming a note comes without the text.
fn edit(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let (Some(id), Some(label)) = (integer_at(&call.args, 0), text_at(&call.args, 1)) else {
        return Ok(Answer::Unhandled);
    };

    let text = text_at(&call.args, 2);

    if let Some(reason) = problem(&label, text.as_deref().unwrap_or("")) {
        return Ok(refused(reason));
    }

    let database = server.lock_database();

    if notepad::edit(&database, character_id, id, &label, text.as_deref())? {
        Ok(Answer::Result(PyValue::PyNone))
    } else {
        Ok(refused("This note doesn't exist."))
    }
}

/// Deletes an entry: (ID).
fn remove(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    notepad::remove(&server.lock_database(), character_id, id)?;
    Ok(Answer::Result(PyValue::PyNone))
}

/// Why an entry can't be saved, if it can't.
fn problem(label: &str, text: &str) -> Option<&'static str> {
    if !KINDS.iter().any(|kind| label.starts_with(kind)) {
        return Some("This isn't a note.");
    }

    if label.chars().count() > MAX_LABEL {
        return Some("This name is too long.");
    }

    (text.chars().count() > MAX_TEXT).then_some("This note is too long.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};

    fn words(text: &str) -> PyValue {
        PyValue::PyUnicodeString(text.to_string())
    }

    fn ask(method: &str, args: Vec<PyValue>, caller: &Caller, server: &Server) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("charMgr", method)
        };

        crate::services::call(&call, caller, server)
    }

    fn shown(answer: Answer) -> String {
        match answer {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn a_note_is_written_renamed_and_deleted() {
        let (server, caller) = bob_in_game();
        let ask = |method, args| ask(method, args, &caller, &server);

        let added = ask("AddOwnerNote", vec![words("N:Boats"), words("<br>")]);
        assert_eq!(added, Answer::Result(PyValue::PyInteger(1)));

        let id = PyValue::PyInteger(1);
        let none = Answer::Result(PyValue::PyNone);

        let written = vec![id.clone(), words("N:Boats"), words("Crêpes")];
        assert_eq!(ask("EditOwnerNote", written), none);

        // Without a text, which stays
        let renamed = vec![id.clone(), words("N:Food")];
        assert_eq!(ask("EditOwnerNote", renamed), none);

        assert_eq!(
            shown(ask("GetOwnerNoteLabels", vec![])),
            "[util.KeyVal({b\"noteID\": 1, b\"label\": \"N:Food\"})]"
        );

        assert_eq!(
            shown(ask("GetOwnerNote", vec![id.clone()])),
            "[util.KeyVal({b\"noteID\": 1, b\"label\": \"N:Food\", b\"note\": \"Crêpes\"})]"
        );

        assert_eq!(ask("RemoveOwnerNote", vec![id.clone()]), none);
        assert_eq!(shown(ask("GetOwnerNoteLabels", vec![])), "[]");

        let missing = refused("This note doesn't exist.");
        assert_eq!(ask("GetOwnerNote", vec![id.clone()]), missing);
        assert_eq!(ask("EditOwnerNote", vec![id, words("N:Food")]), missing);
    }

    #[test]
    fn a_long_folder_list_keeps_its_order() {
        let (server, caller) = bob_in_game();
        let ask = |method, args| ask(method, args, &caller, &server);

        for part in ["a".repeat(MAX_TEXT), "b".to_string()] {
            let answer = ask("AddOwnerNote", vec![words("S:Folders"), words(&part)]);
            assert!(matches!(answer, Answer::Result(_)), "{answer:?}");
        }

        let labels = shown(ask("GetOwnerNoteLabels", vec![]));
        assert!(labels.find("b\"noteID\": 1,") < labels.find("b\"noteID\": 2,"));
    }

    #[test]
    fn what_the_client_could_not_read_back_is_refused() {
        let (server, caller) = bob_in_game();
        let ask = |method, args| ask(method, args, &caller, &server);

        let refusals = [
            (String::new(), 0, "This isn't a note."),
            ("N".to_string(), 0, "This isn't a note."),
            (
                format!("N:{}", "é".repeat(MAX_LABEL)),
                0,
                "This name is too long.",
            ),
            (
                "N:Boats".to_string(),
                MAX_TEXT + 1,
                "This note is too long.",
            ),
        ];

        for (label, length, reason) in refusals {
            let args = vec![words(&label), words(&"é".repeat(length))];
            assert_eq!(ask("AddOwnerNote", args), refused(reason));
        }

        assert_eq!(ask("AddOwnerNote", vec![]), Answer::Unhandled);
        assert_eq!(shown(ask("GetOwnerNoteLabels", vec![])), "[]");
    }
}
