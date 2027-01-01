//! The account before a character is picked: what the character selection screen shows.

use rusqlite::Connection;
use wire::PyValue;

use crate::characters::creation::{self, Choices, Refused};
use crate::characters::saved::{self, Character};
use crate::characters::training::{self, history};
use crate::characters::{ships, wallet};
use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::character_details::selection_details;
use crate::services::subscription::{subscription_end, training_slots};
use crate::services::values::{argument, integer_at, integer_named, key_val, text, text_at};
use crate::services::{Answer, Caller};

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetCharacterSelectionData" => selection_data(caller, server),
        // Groups CCP sorts players into, to try things out on some of them
        "GetCohortsForUser" => Answer::Result(PyValue::PyList(vec![])),
        // Whether the account has gone from Omega to Alpha with more than an Alpha can have
        "GetCharOmegaDowngradeStatus" => Answer::Result(PyValue::PyBool(false)),
        // Why a character can't be played, such as being up for sale. None of them are locked
        "GetCharacterLockType" => Answer::Result(PyValue::PyNone),
        "ValidateNameEx" => validate_name(call, server),
        "CreateCharacterWithDoll" => create_character(call, caller, server),
        "SelectCharacterID" => select_character(call, caller, server),
        _ => Answer::Unhandled,
    }
}

/// The client sends the ID first from the selection screen, and by name right after the
/// character is created.
fn select_character(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let id = match integer_at(&call.args, 0) {
        Some(id) => Some(id),
        None => integer_named(&call.kwargs, "charID"),
    };

    let id = match id {
        Some(id) => id,
        None => return Answer::Unhandled,
    };

    if caller.character.is_some() {
        return Answer::Refused("A character is already in the game.".to_string());
    }

    // Only the account's own characters are looked at, so nobody can enter as someone else's
    let characters = match trained_characters(&server.lock_database(), caller.account_id) {
        Ok(characters) => characters,
        Err(error) => {
            println!("Couldn't load character {id}: {error}");
            return Answer::Refused("The server couldn't load this character.".to_string());
        }
    };

    for character in characters {
        if character.id == id {
            return Answer::Entered(character);
        }
    }

    Answer::Refused("This character isn't on your account.".to_string())
}

/// The account's characters, with the skills that finished while they weren't in the game.
fn trained_characters(database: &Connection, account_id: i64) -> rusqlite::Result<Vec<Character>> {
    training::finish_account(database, account_id, clock::unix_seconds())?;
    saved::for_account(database, account_id)
}

/// Whether a new character can have this name. The client asks while the player types it.
fn validate_name(call: &Call, server: &Server) -> Answer {
    let name = match text_at(&call.args, 0) {
        Some(name) => name,
        None => return Answer::Unhandled,
    };

    match creation::check_name(&server.lock_database(), &name) {
        Ok(check) => Answer::Result(PyValue::PyInteger(check.code())),
        Err(error) => {
            println!("Couldn't check the name {name}: {error}");
            Answer::Refused("The server couldn't check the name.".to_string())
        }
    }
}

/// Answers with the new character's ID.
fn create_character(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let choices = match read_choices(&call.args) {
        Some(choices) => choices,
        None => return Answer::Unhandled,
    };

    let created = creation::create(
        &server.lock_database(),
        &server.game_data,
        caller.account_id,
        server.config.account.starting_isk,
        &choices,
    );

    match created {
        Ok(id) => {
            println!(
                "Account {} created the character {} ({id})",
                caller.account_id, choices.name
            );

            Answer::Result(PyValue::PyInteger(id))
        }
        Err(refused) => {
            // The player is only told that it failed
            if let Refused::Database(error) = &refused {
                println!("Couldn't save the character {}: {error}", choices.name);
            }

            Answer::Refused(refused.to_string())
        }
    }
}

/// The arguments are (name, race, bloodline, gender, ancestry, appearance, portrait, school),
/// then two that were None in the recording.
fn read_choices(args: &PyValue) -> Option<Choices> {
    let name = text_at(args, 0)?;
    let race_id = integer_at(args, 1)?;
    let bloodline_id = integer_at(args, 2)?;
    let gender = integer_at(args, 3)?;
    let ancestry_id = integer_at(args, 4)?;
    let appearance = argument(args, 5)?;
    let portrait = argument(args, 6)?;
    let school_id = integer_at(args, 7)?;

    Some(Choices {
        name,
        race_id,
        bloodline_id,
        gender,
        ancestry_id,
        school_id,
        appearance: wire::encode(appearance),
        portrait: wire::encode(portrait),
    })
}

/// The account, its extra skill training slots, its characters, and their wars.
fn selection_data(caller: &Caller, server: &Server) -> Answer {
    let characters = match characters_details(caller.account_id, server) {
        Ok(characters) => characters,
        Err(error) => {
            println!(
                "Couldn't load the characters of account {}: {error}",
                caller.account_id
            );

            return Answer::Refused("The server couldn't load your characters.".to_string());
        }
    };

    let mut slots = Vec::new();

    for (_, end) in training_slots(caller, &server.config) {
        slots.push(key_val(vec![("trainingEnds", PyValue::PyInteger(end))]));
    }

    // Wars don't exist yet
    Answer::Result(PyValue::PyTuple(vec![
        PyValue::PyList(vec![account_details(caller)]),
        PyValue::PyTuple(slots),
        PyValue::PyList(characters),
        PyValue::PyList(vec![]),
    ]))
}

fn characters_details(account_id: i64, server: &Server) -> rusqlite::Result<Vec<PyValue>> {
    let database = server.lock_database();
    let mut characters = Vec::new();

    for character in trained_characters(&database, account_id)? {
        let ship_name = match character.ship_id {
            Some(ship_id) => ships::find_name(&database, &server.game_data, ship_id)?,
            None => None,
        };

        let ship_name = ship_name.unwrap_or_default();
        let balance = wallet::find_balance(&database, character.id)?;
        let queue = training::queue(&database, character.id)?;
        let finished = history::trained_since(&database, character.id, character.left_at)?;

        characters.push(selection_details(
            &character,
            &ship_name,
            balance,
            &queue,
            finished.len(),
            &server.game_data,
        ));
    }

    Ok(characters)
}

fn account_details(caller: &Caller) -> PyValue {
    key_val(vec![
        ("characterSlots", PyValue::PyInteger(creation::SLOTS)),
        ("userName", text(&caller.account_name)),
        ("creationDate", PyValue::PyInteger(caller.created)),
        ("subscriptionEndTime", subscription_end(caller)),
        ("maxCharacterSlots", PyValue::PyInteger(creation::SLOTS)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts;
    use crate::items;
    use crate::services::tests::{ACCOUNT_ID, call_to, caller, create_character, server};

    #[test]
    fn an_account_with_no_characters_looks_like_the_recording() {
        let call = call_to("charUnboundMgr", "GetCharacterSelectionData");

        let account = key_val(vec![
            ("characterSlots", PyValue::PyInteger(3)),
            ("userName", text("Scarlet")),
            ("creationDate", PyValue::PyInteger(134_400_000_000_000_000)),
            (
                "subscriptionEndTime",
                PyValue::PyInteger(157_469_184_000_000_000),
            ),
            ("maxCharacterSlots", PyValue::PyInteger(3)),
        ]);

        let end = PyValue::PyInteger(157_469_184_000_000_000);
        let slot = key_val(vec![("trainingEnds", end)]);

        let expected = PyValue::PyTuple(vec![
            PyValue::PyList(vec![account]),
            PyValue::PyTuple(vec![slot.clone(), slot]),
            PyValue::PyList(vec![]),
            PyValue::PyList(vec![]),
        ]);

        assert_eq!(
            super::call(&call, &caller(), &server()),
            Answer::Result(expected)
        );
    }

    #[test]
    fn a_created_character_is_in_the_list() {
        let server = server();
        call_with(&server, "CreateCharacterWithDoll", creation_args("Bob"));
        items::rename(&server.lock_database(), 1_000_000_000_001, "Boaty").unwrap();

        let data = match call_with(&server, "GetCharacterSelectionData", vec![]) {
            Answer::Result(PyValue::PyTuple(data)) => data,
            other => panic!("expected a tuple, got {other:?}"),
        };

        let saved = saved::for_account(&server.lock_database(), caller().account_id).unwrap();
        let bob = selection_details(&saved[0], "Boaty", 10_000_000, &[], 0, &server.game_data);

        assert_eq!(saved[0].name, "Bob");
        assert_eq!(data[2], PyValue::PyList(vec![bob]));
    }

    #[test]
    fn an_alpha_account_has_no_subscription_end() {
        let alpha = Caller {
            omega: false,
            ..caller()
        };

        let expected = key_val(vec![
            ("characterSlots", PyValue::PyInteger(3)),
            ("userName", text("Scarlet")),
            ("creationDate", PyValue::PyInteger(134_400_000_000_000_000)),
            ("subscriptionEndTime", PyValue::PyNone),
            ("maxCharacterSlots", PyValue::PyInteger(3)),
        ]);

        assert_eq!(account_details(&alpha), expected);
    }

    #[test]
    fn there_are_no_cohorts() {
        let call = call_to("charUnboundMgr", "GetCohortsForUser");

        let expected = Answer::Result(PyValue::PyList(vec![]));

        assert_eq!(super::call(&call, &caller(), &server()), expected);
    }

    fn call_with(server: &Server, method: &str, args: Vec<PyValue>) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("charUnboundMgr", method)
        };

        super::call(&call, &caller(), server)
    }

    fn validate(args: Vec<PyValue>) -> Answer {
        call_with(&server(), "ValidateNameEx", args)
    }

    /// In the recording's order.
    fn creation_args(name: &str) -> Vec<PyValue> {
        vec![
            PyValue::PyUnicodeString(name.to_string()),
            PyValue::PyInteger(2),
            PyValue::PyInteger(14),
            PyValue::PyInteger(0),
            PyValue::PyInteger(64),
            key_val(vec![("sculpts", PyValue::PyList(vec![]))]),
            key_val(vec![("backgroundID", PyValue::PyInteger(8))]),
            PyValue::PyInteger(30),
            PyValue::PyNone,
            PyValue::PyNone,
        ]
    }

    #[test]
    fn a_created_character_takes_its_name() {
        let server = server();
        let created = call_with(&server, "CreateCharacterWithDoll", creation_args("Bob"));
        let checked = call_with(&server, "ValidateNameEx", vec![text("bob")]);
        let again = call_with(&server, "CreateCharacterWithDoll", creation_args("bob"));

        assert_eq!(created, Answer::Result(PyValue::PyInteger(90_000_001)));
        assert_eq!(checked, Answer::Result(PyValue::PyInteger(-101)));

        assert_eq!(
            again,
            Answer::Refused("This name is already in use.".to_string())
        );
    }

    #[test]
    fn the_appearance_and_portrait_are_not_mixed_up() {
        let args = creation_args("Bob");
        let choices = read_choices(&PyValue::PyTuple(args.clone())).unwrap();

        assert_eq!(wire::decode(&choices.appearance).unwrap(), args[5]);
        assert_eq!(wire::decode(&choices.portrait).unwrap(), args[6]);
        assert_eq!(choices.school_id, 30);
    }

    #[test]
    fn creating_with_missing_arguments_is_unhandled() {
        let args = vec![text("Bob"), PyValue::PyInteger(2)];

        assert_eq!(
            call_with(&server(), "CreateCharacterWithDoll", args),
            Answer::Unhandled
        );
    }

    #[test]
    fn names_are_checked() {
        let unicode = PyValue::PyUnicodeString("Scarlet".to_string());

        assert_eq!(
            validate(vec![unicode]),
            Answer::Result(PyValue::PyInteger(1))
        );

        assert_eq!(
            validate(vec![text("Al")]),
            Answer::Result(PyValue::PyInteger(-1))
        );
    }

    #[test]
    fn a_name_that_is_not_text_is_unhandled() {
        assert_eq!(validate(vec![]), Answer::Unhandled);
        assert_eq!(validate(vec![PyValue::PyInteger(5)]), Answer::Unhandled);
    }

    #[test]
    fn a_character_is_picked_by_position_or_by_name() {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let bob = saved::find(&server.lock_database(), id).unwrap().unwrap();

        // From the selection screen
        let args = vec![
            PyValue::PyInteger(id),
            PyValue::PyNone,
            PyValue::PyBool(false),
        ];

        let by_position = call_with(&server, "SelectCharacterID", args);

        // Right after creating the character
        let kwargs = vec![
            (text("charID"), PyValue::PyInteger(id)),
            (text("secondChoiceID"), PyValue::PyNone),
            (text("skipTutorial"), PyValue::PyBool(true)),
        ];

        let call = Call {
            kwargs: PyValue::PyDict(kwargs),
            ..call_to("charUnboundMgr", "SelectCharacterID")
        };

        let by_name = super::call(&call, &caller(), &server);

        assert_eq!(by_position, Answer::Entered(bob.clone()));
        assert_eq!(by_name, Answer::Entered(bob));
    }

    #[test]
    fn a_character_on_another_account_cannot_be_picked() {
        let server = server();
        let other = accounts::create(&server.lock_database(), "Crimson", b"hash", true).unwrap();
        let ann = create_character(&server.lock_database(), other.id, "Ann");

        let answer = call_with(&server, "SelectCharacterID", vec![PyValue::PyInteger(ann)]);
        let refused = "This character isn't on your account.".to_string();

        assert_eq!(answer, Answer::Refused(refused));
    }

    #[test]
    fn other_methods_are_unhandled() {
        let call = call_to("charUnboundMgr", "GetValidRandomName");

        assert_eq!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }
}
