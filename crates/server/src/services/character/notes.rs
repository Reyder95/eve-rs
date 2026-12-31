//! The Notes tab of the Show Info window. Part of `charMgr`.

use wire::PyValue;

use crate::characters::notes;
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::{integer_at, text_at};
use crate::services::{Answer, Caller};

/// The character's note about something, by its ID. After None or an error, the client doesn't
/// save what the player writes.
pub fn note(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let subject_id = match integer_at(&call.args, 0) {
        Some(subject_id) => subject_id,
        None => return Answer::Unhandled,
    };

    match notes::find(&server.lock_database(), character.id, subject_id) {
        Ok(note) => Answer::Result(PyValue::PyUnicodeString(note)),
        Err(error) => {
            println!("Couldn't load a note of {}: {error}", character.name);
            Answer::Refused("The server couldn't load this note.".to_string())
        }
    }
}

/// The client saves the note when the player closes the window.
pub fn save_note(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let subject_id = match integer_at(&call.args, 0) {
        Some(subject_id) => subject_id,
        None => return Answer::Unhandled,
    };

    let note = match text_at(&call.args, 1) {
        Some(note) => note,
        None => return Answer::Unhandled,
    };

    if note.chars().count() > notes::MAX_LENGTH {
        return Answer::Refused("This note is too long.".to_string());
    }

    match notes::save(&server.lock_database(), character.id, subject_id, &note) {
        Ok(()) => Answer::Result(PyValue::PyNone),
        Err(error) => {
            println!("Couldn't save a note of {}: {error}", character.name);
            Answer::Refused("The server couldn't save this note.".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};

    const STATION_ID: i64 = 2000;

    fn call_with(method: &str, args: Vec<PyValue>) -> Call {
        Call {
            args: PyValue::PyTuple(args),
            ..call_to("charMgr", method)
        }
    }

    #[test]
    fn a_note_is_saved() {
        let (server, caller) = bob_in_game();
        let station = PyValue::PyInteger(STATION_ID);
        let note = PyValue::PyUnicodeString("Crêpes on Sundays".to_string());

        let load = call_with("GetNote", vec![station.clone()]);
        let save = call_with("SetNote", vec![station, note.clone()]);

        // Empty text, not None, or the client wouldn't save the first note
        assert_eq!(
            crate::services::call(&load, &caller, &server),
            Answer::Result(PyValue::PyUnicodeString(String::new()))
        );

        assert_eq!(
            crate::services::call(&save, &caller, &server),
            Answer::Result(PyValue::PyNone)
        );

        assert_eq!(
            crate::services::call(&load, &caller, &server),
            Answer::Result(note)
        );
    }

    #[test]
    fn a_note_that_is_too_long_is_refused() {
        let (server, caller) = bob_in_game();
        let note = "é".repeat(notes::MAX_LENGTH + 1);

        let args = vec![
            PyValue::PyInteger(STATION_ID),
            PyValue::PyUnicodeString(note),
        ];

        assert_eq!(
            save_note(&call_with("SetNote", args), &caller, &server),
            Answer::Refused("This note is too long.".to_string())
        );
    }
}
