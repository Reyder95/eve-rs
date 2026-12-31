//! What characters look like.

use wire::PyValue;

use crate::characters::saved;
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{integer_at, text};

/// The client's class for how far one part of the face or body is shaped.
const SCULPT: &str = "eve.common.script.paperDoll.paperDollDefinitions.SculptingRow";

pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetPaperDollData" => appearance(call, server),
        _ => Answer::Unhandled,
    }
}

/// The client gets back what it sent when the character was made, with its sculpts filled in.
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
        Ok(mut appearance) => {
            fill_in_sculpts(&mut appearance);
            Answer::Result(appearance)
        }
        Err(error) => {
            println!("Couldn't read the appearance of character {character_id}: {error:?}");
            Answer::Result(PyValue::PyNone)
        }
    }
}

/// The client sends None for each direction a part wasn't moved in, but can only read numbers
/// back. A None there stops it from drawing the character.
fn fill_in_sculpts(appearance: &mut PyValue) {
    let fields = match appearance {
        PyValue::PyObject { args, .. } => args.as_mut(),
        _ => return,
    };

    let fields = match fields {
        PyValue::PyDict(fields) => fields,
        _ => return,
    };

    let sculpts_name = text("sculpts");

    for (name, value) in fields {
        if *name != sculpts_name {
            continue;
        }

        if let PyValue::PyList(sculpts) = value {
            for sculpt in sculpts {
                fill_in_sculpt(sculpt);
            }
        }
    }
}

/// A sculpt's header holds the class, the part's ID, then how far it moved up or down, left or
/// right, and forward or back.
fn fill_in_sculpt(sculpt: &mut PyValue) {
    let header = match sculpt {
        PyValue::PyObjectEx { header, .. } => header.as_mut(),
        _ => return,
    };

    let header = match header {
        PyValue::PyTuple(header) => header,
        _ => return,
    };

    let values = match header.first_mut() {
        Some(PyValue::PyTuple(values)) => values,
        _ => return,
    };

    if values.first() != Some(&PyValue::PyToken(SCULPT.to_string())) {
        return;
    }

    for value in values {
        if *value == PyValue::PyNone {
            *value = PyValue::PyFloat(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};
    use crate::services::values::key_val;

    /// One of the client's rows, as it sends them.
    fn row(class: &str, mut values: Vec<PyValue>) -> PyValue {
        values.insert(0, PyValue::PyToken(class.to_string()));

        PyValue::PyObjectEx {
            is_ex2: true,
            header: Box::new(PyValue::PyTuple(vec![PyValue::PyTuple(values)])),
            list: Vec::new(),
            dict: Vec::new(),
        }
    }

    #[test]
    fn sculpts_have_a_number_for_each_direction() {
        let part = PyValue::PyInteger(13);
        let moved = PyValue::PyFloat(0.042);
        let zero = PyValue::PyFloat(0.0);
        let modifier = row("Modifier", vec![PyValue::PyInteger(3), PyValue::PyNone]);

        let sent = vec![
            part.clone(),
            PyValue::PyNone,
            moved.clone(),
            PyValue::PyNone,
        ];
        let filled = vec![part, zero.clone(), moved, zero];

        let mut appearance = key_val(vec![
            ("modifiers", PyValue::PyList(vec![modifier.clone()])),
            ("sculpts", PyValue::PyList(vec![row(SCULPT, sent)])),
        ]);

        let expected = key_val(vec![
            ("modifiers", PyValue::PyList(vec![modifier])),
            ("sculpts", PyValue::PyList(vec![row(SCULPT, filled)])),
        ]);

        // Read back the way it's saved
        appearance = wire::decode(&wire::encode(&appearance)).unwrap();
        fill_in_sculpts(&mut appearance);

        assert_eq!(appearance, expected);
    }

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
