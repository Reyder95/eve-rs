//! The picture a client sends when a character is created. The client only does this because of the
//! signed function: normally it keeps the picture to itself.

use wire::PyValue;

use crate::characters::{portraits, saved};
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::{argument, integer_at};
use crate::services::{Answer, Caller};

/// In bytes. The client's own pictures are around 50,000.
const LARGEST_PICTURE: usize = 1_000_000;

/// What every JPEG starts with.
const JPEG_START: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// Answers for `photoUploadSvc`. The client is still creating the character, and an error would
/// stop that, so a picture that can't be saved only goes in the log.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    if call.method != "Upload" {
        return Answer::Unhandled;
    }

    match save(call, caller, server) {
        Ok(()) => {}
        Err(reason) => println!("Portrait discarded: {reason}"),
    }

    Answer::Result(PyValue::PyNone)
}

/// The arguments are (character ID, picture).
fn save(call: &Call, caller: &Caller, server: &Server) -> Result<(), String> {
    let character_id = match integer_at(&call.args, 0) {
        Some(character_id) => character_id,
        None => return Err("it doesn't say which character it's for".to_string()),
    };

    let picture = match argument(&call.args, 1) {
        Some(PyValue::PyString(picture)) => picture,
        Some(PyValue::PyBuffer(picture)) => picture,
        _ => return Err(format!("the one for {character_id} has no picture")),
    };

    if picture.len() > LARGEST_PICTURE {
        let size = picture.len();
        return Err(format!("{size} bytes is over {LARGEST_PICTURE}"));
    }

    if !picture.starts_with(&JPEG_START) {
        return Err(format!("the one for {character_id} isn't a JPEG"));
    }

    let database = server.lock_database();

    let characters = match saved::for_account(&database, caller.account_id) {
        Ok(characters) => characters,
        Err(error) => return Err(error.to_string()),
    };

    if !characters.iter().any(|owned| owned.id == character_id) {
        let account = &caller.account_name;
        return Err(format!("{character_id} isn't a character of {account}"));
    }

    match portraits::save(&database, character_id, picture) {
        Ok(()) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;
    use crate::services::tests::{bob_in_game, call_to, create_character};

    const PICTURE: [u8; 5] = [0xFF, 0xD8, 0xFF, 1, 2];

    fn upload(character_id: i64, picture: &[u8]) -> Call {
        let args = vec![
            PyValue::PyInteger(character_id),
            PyValue::PyString(picture.to_vec()),
        ];

        Call {
            args: PyValue::PyTuple(args),
            ..call_to("photoUploadSvc", "Upload")
        }
    }

    #[test]
    fn only_pictures_of_the_players_own_characters_are_saved() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;

        let someone = {
            let database = server.lock_database();
            let account = accounts::create(&database, "Someone", b"hash", true).unwrap();

            create_character(&database, account.id, "Ann")
        };

        let too_large = [&PICTURE[..], &vec![0; LARGEST_PICTURE]].concat();

        let uploads = [
            upload(bob, &PICTURE),
            upload(bob, b"not a picture"),
            upload(bob, &too_large),
            upload(someone, &PICTURE),
        ];

        for upload in &uploads {
            let answer = call(upload, &caller, &server);
            assert_eq!(answer, Answer::Result(PyValue::PyNone));
        }

        let database = server.lock_database();
        let bobs = portraits::find(&database, bob).unwrap();

        assert_eq!(bobs, Some(PICTURE.to_vec()));
        assert_eq!(portraits::find(&database, someone).unwrap(), None);
    }
}
