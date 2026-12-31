//! Saving, changing and deleting the character's fittings. Corporations can't have any yet.

use static_data::StaticData;
use wire::PyValue;

use crate::characters::fittings::{self, Fitting, FittingItem, SavedFitting};
use crate::characters::saved::Character;
use crate::client::Server;
use crate::clock;
use crate::items::LARGEST_STACK;
use crate::packet::Call;
use crate::services::inventory::places::{Problem, is_ship, item_ids, refusal, refused};
use crate::services::values::{
    argument, entries, integer_at, integer_named, key_val, named, text_at, text_named,
};
use crate::services::{Answer, Caller};

/// The client has the same limits. The lengths are in characters.
const MOST_FITTINGS: usize = 500;
const MOST_ITEMS: usize = 255;
const NAME_LENGTH: usize = 50;
const DESCRIPTION_LENGTH: usize = 500;

/// Answers for `charFittingMgr` and `corpFittingMgr`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let result = match call.method.as_str() {
        "GetFittings" => all(call, character, server),
        "GetCommunityFittings" => Ok(Answer::Result(PyValue::PyDict(vec![]))),
        "SaveFitting" => save(call, character, server),
        "SaveManyFittings" => save_many(call, character, server),
        "UpdateFitting" => replace(call, character, server),
        "UpdateNameAndDescription" => rename(call, character, server),
        "DeleteFitting" => delete(call, character, server),
        "DeleteManyFittings" => delete_many(call, character, server),
        _ => Ok(Answer::Unhandled),
    };

    match result {
        Ok(answer) => answer,
        Err(Problem::Database(error)) => {
            println!("Couldn't use the fittings of {}: {error}", character.name);
            Answer::Refused("The server couldn't save or load your fittings.".to_string())
        }
        Err(problem) => refusal(problem),
    }
}

/// The fittings of the character or their corporation, by their IDs: (owner).
fn all(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let mut rows = Vec::new();

    if integer_at(&call.args, 0) == Some(character.id) {
        for saved in fittings::for_owner(&server.lock_database(), character.id)? {
            let row = fitting_row(character.id, &saved);
            rows.push((PyValue::PyInteger(saved.id), row));
        }
    }

    Ok(Answer::Result(PyValue::PyDict(rows)))
}

/// Saves a new fitting: (owner, fitting). The answer is its ID. The client loads its fittings again
/// when it's told about one it doesn't have.
fn save(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let value = match argument(&call.args, 1) {
        Some(value) => value,
        None => return Ok(Answer::Unhandled),
    };

    check_owner(call, 0, character)?;

    let fitting = read_fitting(value, &server.game_data)?;
    let mut database = server.lock_database();
    let transaction = database.transaction()?;

    if fittings::count(&transaction, character.id)? >= MOST_FITTINGS {
        return Err(too_many());
    }

    let id = fittings::save(&transaction, character.id, &fitting)?;
    transaction.commit()?;

    let args = vec![PyValue::PyInteger(character.id), PyValue::PyInteger(id)];

    Ok(Answer::Notified {
        result: PyValue::PyInteger(id),
        name: "OnFittingAdded",
        args: PyValue::PyTuple(args),
    })
}

/// Saves imported fittings: (owner, the fittings by an ID the client made up). The answer has the
/// real ID of each one.
fn save_many(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let values = match argument(&call.args, 1) {
        Some(values) => entries(values),
        None => return Ok(Answer::Unhandled),
    };

    check_owner(call, 0, character)?;

    let mut database = server.lock_database();
    let transaction = database.transaction()?;

    if fittings::count(&transaction, character.id)? + values.len() > MOST_FITTINGS {
        return Err(too_many());
    }

    let mut ids = Vec::new();

    for (client_id, value) in values {
        let fitting = read_fitting(value, &server.game_data)?;
        let id = fittings::save(&transaction, character.id, &fitting)?;

        ids.push(key_val(vec![
            ("tempFittingID", client_id.clone()),
            ("realFittingID", PyValue::PyInteger(id)),
        ]));
    }

    transaction.commit()?;
    Ok(Answer::Result(PyValue::PyList(ids)))
}

/// Saves over a fitting: (owner, fitting), with `fittingID` by name. The answer is the ID.
fn replace(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let id = integer_named(&call.kwargs, "fittingID");
    let value = argument(&call.args, 1);

    let (id, value) = match (id, value) {
        (Some(id), Some(value)) => (id, value),
        _ => return Ok(Answer::Unhandled),
    };

    check_owner(call, 0, character)?;

    let fitting = read_fitting(value, &server.game_data)?;
    let mut database = server.lock_database();
    let transaction = database.transaction()?;

    if !fittings::replace(&transaction, character.id, id, &fitting)? {
        return Err(not_found());
    }

    transaction.commit()?;
    Ok(Answer::Result(PyValue::PyInteger(id)))
}

/// Renames a fitting: (fitting, owner, name, description).
fn rename(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let id = integer_at(&call.args, 0);
    let name = text_at(&call.args, 2);

    let (id, name) = match (id, name) {
        (Some(id), Some(name)) => (id, name),
        _ => return Ok(Answer::Unhandled),
    };

    check_owner(call, 1, character)?;

    let name = read_name(&name)?;
    let description = text_at(&call.args, 3).unwrap_or_default();
    let description = shortened(&description, DESCRIPTION_LENGTH);
    let database = server.lock_database();

    if !fittings::rename(&database, character.id, id, &name, &description)? {
        return Err(not_found());
    }

    Ok(Answer::Result(PyValue::PyNone))
}

/// Deletes a fitting: (owner, fitting). The fitting window only updates its list once it's told
/// about it.
fn delete(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let id = match integer_at(&call.args, 1) {
        Some(id) => id,
        None => return Ok(Answer::Unhandled),
    };

    check_owner(call, 0, character)?;
    fittings::delete(&server.lock_database(), character.id, id)?;

    let args = vec![PyValue::PyInteger(character.id), PyValue::PyInteger(id)];

    Ok(Answer::Notified {
        result: PyValue::PyNone,
        name: "OnFittingDeleted",
        args: PyValue::PyTuple(args),
    })
}

/// Deletes fittings: (owner, list of fittings). The answer is the ones that were deleted. The
/// client only removes them once it's told about them.
fn delete_many(call: &Call, character: &Character, server: &Server) -> Result<Answer, Problem> {
    let ids = match item_ids(&call.args, 1) {
        Some(ids) => ids,
        None => return Ok(Answer::Unhandled),
    };

    check_owner(call, 0, character)?;

    let mut database = server.lock_database();
    let transaction = database.transaction()?;
    let mut deleted = Vec::new();

    for id in ids {
        if fittings::delete(&transaction, character.id, id)? {
            deleted.push(PyValue::PyInteger(id));
        }
    }

    transaction.commit()?;

    let deleted = PyValue::PyList(deleted);
    let args = vec![PyValue::PyInteger(character.id), deleted.clone()];

    Ok(Answer::Notified {
        result: deleted,
        name: "OnManyFittingsDeleted",
        args: PyValue::PyTuple(args),
    })
}

/// Whether the owner in the arguments is the character.
fn check_owner(call: &Call, index: usize, character: &Character) -> Result<(), Problem> {
    if integer_at(&call.args, index) == Some(character.id) {
        Ok(())
    } else {
        Err(refused("Corporation fittings aren't supported yet."))
    }
}

fn too_many() -> Problem {
    Problem::Refused(format!(
        "You can't have more than {MOST_FITTINGS} fittings."
    ))
}

fn not_found() -> Problem {
    refused("This fitting doesn't exist.")
}

fn read_fitting(value: &PyValue, game_data: &StaticData) -> Result<Fitting, Problem> {
    let name = text_named(value, "name").unwrap_or_default();
    let description = text_named(value, "description").unwrap_or_default();
    let ship_type_id = integer_named(value, "shipTypeID").unwrap_or_default();

    let is_for_ship = match game_data.types.get(&ship_type_id) {
        Some(item_type) => is_ship(item_type, game_data),
        None => false,
    };

    if !is_for_ship {
        return Err(refused("This fitting isn't for a ship."));
    }

    Ok(Fitting {
        name: read_name(&name)?,
        description: shortened(&description, DESCRIPTION_LENGTH),
        ship_type_id,
        items: read_items(value, game_data)?,
    })
}

fn read_name(name: &str) -> Result<String, Problem> {
    let name = shortened(name.trim(), NAME_LENGTH);

    if name.is_empty() {
        return Err(refused("The fitting needs a name."));
    }

    Ok(name)
}

fn shortened(text: &str, length: usize) -> String {
    text.chars().take(length).collect()
}

/// The client sends each item as (type, flag, quantity).
fn read_items(value: &PyValue, game_data: &StaticData) -> Result<Vec<FittingItem>, Problem> {
    let rows = match named(value, "fitData") {
        Some(PyValue::PyList(rows)) => rows,
        Some(PyValue::PyTuple(rows)) => rows,
        _ => return Err(refused("This fitting is empty.")),
    };

    if rows.is_empty() {
        return Err(refused("This fitting is empty."));
    }

    if rows.len() > MOST_ITEMS {
        return Err(refused("This fitting has too many items."));
    }

    let mut items = Vec::new();

    for row in rows {
        let type_id = integer_at(row, 0).unwrap_or_default();
        let flag_id = integer_at(row, 1).unwrap_or_default();
        let quantity = integer_at(row, 2).unwrap_or_default();

        let exists = game_data.types.contains_key(&type_id);

        if !exists || !(1..=LARGEST_STACK).contains(&quantity) {
            return Err(refused("This fitting has an item that isn't valid."));
        }

        items.push(FittingItem {
            type_id,
            flag_id,
            quantity,
        });
    }

    Ok(items)
}

fn fitting_row(owner_id: i64, saved: &SavedFitting) -> PyValue {
    let fitting = &saved.fitting;
    let saved_at = clock::from_unix_seconds(saved.saved_at);
    let mut items = Vec::new();

    for item in &fitting.items {
        items.push(PyValue::PyTuple(vec![
            PyValue::PyInteger(item.type_id),
            PyValue::PyInteger(item.flag_id),
            PyValue::PyInteger(item.quantity),
        ]));
    }

    key_val(vec![
        ("fittingID", PyValue::PyInteger(saved.id)),
        ("name", PyValue::PyUnicodeString(fitting.name.clone())),
        (
            "description",
            PyValue::PyUnicodeString(fitting.description.clone()),
        ),
        ("shipTypeID", PyValue::PyInteger(fitting.ship_type_id)),
        ("fitData", PyValue::PyList(items)),
        ("ownerID", PyValue::PyInteger(owner_id)),
        ("savedDate", PyValue::PyInteger(saved_at)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};
    use crate::services::values::text;

    const BOB: i64 = 90_000_001;
    const DINGHY: i64 = 100;
    const ROPE: i64 = 101;

    fn number(number: i64) -> PyValue {
        PyValue::PyInteger(number)
    }

    fn fitting(name: &str, ship_type_id: i64, quantity: i64) -> PyValue {
        let rope = PyValue::PyTuple(vec![number(ROPE), number(5), number(quantity)]);

        key_val(vec![
            ("name", text(name)),
            ("description", text("For pirates")),
            ("shipTypeID", number(ship_type_id)),
            ("fitData", PyValue::PyList(vec![rope])),
            ("ownerID", number(BOB)),
        ])
    }

    fn ask(server: &Server, caller: &Caller, method: &str, args: Vec<PyValue>) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("charFittingMgr", method)
        };

        crate::services::call(&call, caller, server)
    }

    fn names(server: &Server) -> Vec<String> {
        let mut names = Vec::new();

        for saved in fittings::for_owner(&server.lock_database(), BOB).unwrap() {
            names.push(saved.fitting.name);
        }

        names
    }

    #[test]
    fn a_saved_fitting_is_listed() {
        let (server, caller) = bob_in_game();
        let args = vec![number(BOB), fitting(" Pirate ", DINGHY, 3)];

        let expected = Answer::Notified {
            result: number(1),
            name: "OnFittingAdded",
            args: PyValue::PyTuple(vec![number(BOB), number(1)]),
        };

        assert_eq!(ask(&server, &caller, "SaveFitting", args), expected);

        let list = match ask(&server, &caller, "GetFittings", vec![number(BOB)]) {
            Answer::Result(list) => list.to_string(),
            other => panic!("expected fittings, got {other:?}"),
        };

        let expected = "{1: util.KeyVal({b\"fittingID\": 1, b\"name\": \"Pirate\", \
            b\"description\": \"For pirates\", b\"shipTypeID\": 100, \
            b\"fitData\": [(101, 5, 3)], b\"ownerID\": 90000001, b\"savedDate\": ";

        assert!(list.starts_with(expected), "{list}");

        // The corporation has none
        let list = ask(&server, &caller, "GetFittings", vec![number(5)]);
        assert_eq!(list, Answer::Result(PyValue::PyDict(vec![])));
    }

    #[test]
    fn some_fittings_cannot_be_saved() {
        let (server, caller) = bob_in_game();

        let cases = [
            (
                5,
                fitting("A", DINGHY, 1),
                "Corporation fittings aren't supported yet.",
            ),
            (BOB, fitting(" ", DINGHY, 1), "The fitting needs a name."),
            (BOB, fitting("A", ROPE, 1), "This fitting isn't for a ship."),
            (
                BOB,
                fitting("A", DINGHY, 0),
                "This fitting has an item that isn't valid.",
            ),
        ];

        for (owner, fitting, reason) in cases {
            let answer = ask(
                &server,
                &caller,
                "SaveFitting",
                vec![number(owner), fitting],
            );
            assert_eq!(answer, Answer::Refused(reason.to_string()));
        }

        assert_eq!(names(&server).len(), 0);
    }

    #[test]
    fn a_fitting_can_be_saved_over_and_renamed() {
        let (server, caller) = bob_in_game();
        let args = vec![number(BOB), fitting("First", DINGHY, 3)];
        ask(&server, &caller, "SaveFitting", args);

        let update = Call {
            args: PyValue::PyTuple(vec![number(BOB), fitting("Second", DINGHY, 1)]),
            kwargs: PyValue::PyDict(vec![(text("fittingID"), number(1))]),
            ..call_to("charFittingMgr", "UpdateFitting")
        };

        let updated = crate::services::call(&update, &caller, &server);

        assert_eq!(updated, Answer::Result(number(1)));
        assert_eq!(names(&server), ["Second"]);

        let args = vec![number(1), number(BOB), text("Third"), text("")];
        ask(&server, &caller, "UpdateNameAndDescription", args);
        assert_eq!(names(&server), ["Third"]);
    }

    #[test]
    fn many_fittings_are_saved_and_deleted_together() {
        let (server, caller) = bob_in_game();

        let imported = PyValue::PyDict(vec![
            (number(-1), fitting("First", DINGHY, 1)),
            (number(-2), fitting("Second", DINGHY, 1)),
            (number(-3), fitting("Third", DINGHY, 1)),
        ]);

        let args = vec![number(BOB), imported];

        let ids = match ask(&server, &caller, "SaveManyFittings", args) {
            Answer::Result(ids) => ids.to_string(),
            other => panic!("expected IDs, got {other:?}"),
        };

        let second = "util.KeyVal({b\"tempFittingID\": -2, b\"realFittingID\": 2})";
        assert!(ids.contains(second), "{ids}");

        let args = vec![number(BOB), number(2)];

        let expected = Answer::Notified {
            result: PyValue::PyNone,
            name: "OnFittingDeleted",
            args: PyValue::PyTuple(args.clone()),
        };

        assert_eq!(ask(&server, &caller, "DeleteFitting", args), expected);
        assert_eq!(names(&server), ["First", "Third"]);

        let ids = PyValue::PyList(vec![number(1), number(2), number(3)]);
        let deleted = PyValue::PyList(vec![number(1), number(3)]);

        let expected = Answer::Notified {
            result: deleted.clone(),
            name: "OnManyFittingsDeleted",
            args: PyValue::PyTuple(vec![number(BOB), deleted]),
        };

        let answer = ask(
            &server,
            &caller,
            "DeleteManyFittings",
            vec![number(BOB), ids],
        );

        assert_eq!(answer, expected);
        assert_eq!(names(&server).len(), 0);
    }
}
