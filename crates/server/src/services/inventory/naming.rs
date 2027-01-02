//! The names players give their ships and containers.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::ships;
use crate::client::Server;
use crate::items;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::containers::is_container;
use crate::services::inventory::places::{Problem, find_item, is_ship, refusal, refused, type_of};
use crate::services::values::{integer_at, text, text_at};

/// In characters. The client's window for it has the same limit.
const LONGEST_NAME: usize = 100;

/// Renames a ship or container: (the item, its new name).
pub fn set_label(call: &Call, character: &Character, server: &Server) -> Answer {
    let id = match integer_at(&call.args, 0) {
        Some(id) => id,
        None => return Answer::Unhandled,
    };

    let name = match text_at(&call.args, 1) {
        Some(name) => name,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();

    match rename(&database, &server.game_data, character, id, &name) {
        Ok(name) => Answer::Renamed {
            result: PyValue::PyNone,
            names: vec![(id, name)],
            changes: Vec::new(),
        },
        Err(problem) => refusal(problem),
    }
}

/// Returns the name as it was saved.
fn rename(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    id: i64,
    name: &str,
) -> Result<String, Problem> {
    let item = find_item(database, character, id)?;
    let item_type = type_of(&item, game_data)?;

    if !item.assembled || !(is_ship(item_type, game_data) || is_container(item_type)) {
        return Err(refused(
            "Only assembled ships and containers can be renamed.",
        ));
    }

    let name = clean_name(name)?;

    if name.is_empty() {
        return Err(refused("A name can't be empty."));
    }

    items::rename(database, id, &name)?;
    Ok(name)
}

/// The name of an item that other items can be in. Without one of its own, a container is called
/// after its type. None if the item doesn't exist.
pub fn find_name(
    database: &Connection,
    game_data: &StaticData,
    id: i64,
) -> rusqlite::Result<Option<String>> {
    let Some(item) = items::find(database, id)? else {
        return Ok(None);
    };

    match game_data.types.get(&item.type_id) {
        Some(item_type) if is_container(item_type) => {
            let name = items::find_name(database, id)?;
            Ok(Some(name.unwrap_or_else(|| item_type.name.clone())))
        }
        _ => ships::find_name(database, game_data, id),
    }
}

/// The name without line breaks, or spaces around it. It can be empty.
pub fn clean_name(name: &str) -> Result<String, Problem> {
    let name = name.replace(['\r', '\n'], " ").trim().to_string();

    if name.chars().count() > LONGEST_NAME {
        let reason = format!("A name can't be longer than {LONGEST_NAME} characters.");
        return Err(Problem::Refused(reason));
    }

    Ok(name)
}

/// The arguments of the `OnCfgDataChanged` that tells the client about a name.
pub fn name_notice(id: i64, name: &str) -> PyValue {
    let values = PyValue::PyList(location_values(id, name));

    PyValue::PyTuple(vec![text("evelocations"), values])
}

/// An item's name the way the client keeps it, as a place. Items don't say which solar system
/// they're in, or where.
pub fn location_values(id: i64, name: &str) -> Vec<PyValue> {
    vec![
        PyValue::PyInteger(id),
        PyValue::PyUnicodeString(name.to_string()),
        PyValue::PyNone,
        PyValue::PyFloat(0.0),
        PyValue::PyFloat(0.0),
        PyValue::PyFloat(0.0),
        // For names that are translated
        PyValue::PyNone,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::HANGAR_FLAG;
    use crate::services::inventory::containers::tests::bob_with_crate;
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, ask, bob, bob_with_rope, number, refused_with,
    };
    use crate::services::tests::call_to;

    fn rename_call(id: i64, name: &str) -> Call {
        let name = PyValue::PyUnicodeString(name.to_string());

        Call {
            args: PyValue::PyTuple(vec![number(id), name]),
            ..call_to("invbroker", "SetLabel")
        }
    }

    fn saved_name(server: &Server, id: i64) -> String {
        let database = server.lock_database();
        let name = find_name(&database, &server.game_data, id).unwrap();

        name.unwrap()
    }

    #[test]
    fn a_ship_keeps_its_new_name() {
        let (server, caller, _) = bob_with_rope(1);
        assert_eq!(saved_name(&server, SHIP_ID), "Bob's Dinghy");

        let answer = ask(&rename_call(SHIP_ID, " Søren's\nboat "), &caller, &server);

        let expected = Answer::Renamed {
            result: PyValue::PyNone,
            names: vec![(SHIP_ID, "Søren's boat".to_string())],
            changes: vec![],
        };

        assert_eq!(answer, expected);
        assert_eq!(saved_name(&server, SHIP_ID), "Søren's boat");
    }

    #[test]
    fn a_container_is_called_after_its_type_until_it_is_renamed() {
        let (server, caller, _, crate_id) = bob_with_crate(1);
        assert_eq!(saved_name(&server, crate_id), "Crate");

        ask(&rename_call(crate_id, "Spare Rope"), &caller, &server);
        assert_eq!(saved_name(&server, crate_id), "Spare Rope");
    }

    #[test]
    fn a_packaged_ship_loses_its_name() {
        let (server, caller, _) = bob_with_rope(1);
        ask(&rename_call(SHIP_ID, "Boaty"), &caller, &server);

        let database = server.lock_database();
        let ship = items::find(&database, SHIP_ID).unwrap().unwrap();

        items::repackage(&database, &ship).unwrap();
        assert_eq!(items::find_name(&database, SHIP_ID).unwrap(), None);
    }

    #[test]
    fn some_names_are_refused() {
        let (server, caller, rope) = bob_with_rope(1);
        let ann = bob(&caller).id + 1;

        let someone_elses =
            items::create_assembled(&server.lock_database(), 100, ann, STATION_ID, HANGAR_FLAG)
                .unwrap();

        let longest = "é".repeat(LONGEST_NAME);
        let too_long = "é".repeat(LONGEST_NAME + 1);

        let cases = [
            (
                rope.id,
                "Ropey",
                "Only assembled ships and containers can be renamed.",
            ),
            (someone_elses, "Mine", "This item belongs to someone else."),
            (SHIP_ID, " \n ", "A name can't be empty."),
            (
                SHIP_ID,
                &too_long,
                "A name can't be longer than 100 characters.",
            ),
        ];

        for (id, name, reason) in cases {
            let answer = ask(&rename_call(id, name), &caller, &server);

            assert_eq!(answer, refused_with(reason));
        }

        assert_eq!(saved_name(&server, SHIP_ID), "Bob's Dinghy");

        ask(&rename_call(SHIP_ID, &longest), &caller, &server);
        assert_eq!(saved_name(&server, SHIP_ID), longest);
    }

    #[test]
    fn the_client_is_told_the_name_as_a_place() {
        let notice = name_notice(SHIP_ID, "Boaty").to_string();
        let expected = "(b\"evelocations\", [1000000000001, \"Boaty\", None, 0.0, 0.0, 0.0, None])";

        assert_eq!(notice, expected);
    }
}
