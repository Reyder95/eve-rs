//! What characters look like.

use wire::PyValue;

use crate::characters::saved;
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::integer_at;

pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetPaperDollData" => appearance(call, server),
        _ => Answer::Unhandled,
    }
}

/// The client gets back what it sent when the character was made.
fn appearance(call: &Call, server: &Server) -> Answer {
    let character_id = match integer_at(&call.args, 0) {
        Some(character_id) => character_id,
        None => return Answer::Unhandled,
    };

    let encoded = match saved::find_appearance(&server.lock_database(), character_id) {
        Ok(Some(encoded)) => encoded,
        Ok(None) => return Answer::Result(PyValue::PyNone),
        Err(error) => {
            println!("Couldn't load the appearance of character {character_id}: {error}");
            return Answer::Result(PyValue::PyNone);
        }
    };

    match wire::decode(&encoded) {
        Ok(appearance) => Answer::Result(appearance),
        Err(error) => {
            println!("Couldn't read the appearance of character {character_id}: {error:?}");
            Answer::Result(PyValue::PyNone)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};
    use crate::services::values::{key_val, text};

    #[test]
    fn the_appearance_is_what_the_client_sent() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.unwrap();
        let sent = key_val(vec![("colors", PyValue::PyList(vec![text("red")]))]);

        server
            .lock_database()
            .execute(
                "UPDATE characters SET appearance = ?1 WHERE id = ?2",
                (wire::encode(&sent), bob.id),
            )
            .unwrap();

        let mut call = call_to("paperDollServer", "GetPaperDollData");
        call.args = PyValue::PyTuple(vec![PyValue::PyInteger(bob.id)]);
        assert_eq!(super::call(&call, &server), Answer::Result(sent));

        // Nobody has this ID
        call.args = PyValue::PyTuple(vec![PyValue::PyInteger(1)]);
        assert_eq!(super::call(&call, &server), Answer::Result(PyValue::PyNone));
    }
}
