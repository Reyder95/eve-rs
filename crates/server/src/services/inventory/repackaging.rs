//! Packaging assembled items, so they can be stacked again.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Change, HANGAR_FLAG};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::containers::is_container;
use crate::services::inventory::places::{Problem, changed, find_item, refused, type_of};
use crate::services::inventory::trash::remove_contents;
use crate::services::values::{argument, integer_at, named};

/// The client's name for the question about losing what's inside. `signed_function` has its text.
const LOSE_CONTENTS: &str = "ConfirmRepackageSomethingWithUpgrades";

/// Packages the items: (a dict of stations, each with a list of (item, where it is)). The client
/// adds `destroyable` once the player has agreed to lose what's inside.
pub fn repackage_items(call: &Call, character: &Character, server: &Server) -> Answer {
    let ids = match ids_by_station(&call.args) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    let agreed = named(&call.kwargs, "destroyable") == Some(&PyValue::PyBool(true));
    let mut database = server.lock_database();

    if !agreed {
        match loses_contents(&database, &server.game_data, character, &ids) {
            Ok(true) => return Answer::Question(LOSE_CONTENTS),
            Ok(false) => {}
            Err(problem) => return changed(Err(problem)),
        }
    }

    changed(repackage(&mut database, &server.game_data, character, &ids))
}

/// The IDs of all the items, whichever station they're listed under. None if the arguments
/// aren't what the client normally sends.
fn ids_by_station(args: &PyValue) -> Option<Vec<i64>> {
    let stations = match argument(args, 0) {
        Some(PyValue::PyDict(stations)) => stations,
        _ => return None,
    };

    let mut ids = Vec::new();

    for (_, items) in stations {
        let items = match items {
            PyValue::PyList(items) => items,
            _ => return None,
        };

        for item in items {
            let id = integer_at(item, 0)?;
            ids.push(id);
        }
    }

    Some(ids)
}

/// Whether there's something inside any of the items, apart from containers.
fn loses_contents(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ids: &[i64],
) -> Result<bool, Problem> {
    for id in ids {
        let item = find_item(database, character, *id)?;

        if is_container(type_of(&item, game_data)?) {
            continue;
        }

        let contents = items::in_location(database, item.id, character.id)?;

        if !contents.is_empty() {
            return Ok(true);
        }
    }

    Ok(false)
}

/// What's in a container goes to the hangar, and what's inside the other items is destroyed. When
/// one of them can't be packaged, none of them are.
fn repackage(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ids: &[i64],
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let mut changes = Vec::new();

    for id in ids {
        if Some(*id) == character.ship_id {
            return Err(refused("The ship you're in can't be repackaged."));
        }

        let item = find_item(&transaction, character, *id)?;

        if !item.assembled {
            return Err(refused("This item is already packaged."));
        }

        if item.location_id != character.station_id || item.flag_id != HANGAR_FLAG {
            return Err(refused("Items can only be repackaged in the hangar."));
        }

        if is_container(type_of(&item, game_data)?) {
            for content in items::in_location(&transaction, item.id, character.id)? {
                let station_id = character.station_id;
                let moved =
                    items::change_location(&transaction, &content, station_id, HANGAR_FLAG)?;

                changes.push(moved);
            }
        } else {
            remove_contents(&transaction, character, item.id, &mut changes)?;
        }

        changes.push(items::repackage(&transaction, &item)?);
    }

    transaction.commit()?;
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, CONTAINER_FLAG};
    use crate::services::inventory::containers::tests::bob_with_crate;
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, ask, bob, bob_with_rope, changes, give_rope, number, refused_with,
        saved,
    };
    use crate::services::tests::call_to;
    use crate::services::values::text;

    fn repackage_call(ids: &[i64], agreed: bool) -> Call {
        let mut list = Vec::new();

        for id in ids {
            list.push(PyValue::PyTuple(vec![number(*id), number(STATION_ID)]));
        }

        let stations = PyValue::PyDict(vec![(number(STATION_ID), PyValue::PyList(list))]);
        let mut kwargs = Vec::new();

        if agreed {
            kwargs.push((text("destroyable"), PyValue::PyBool(true)));
        }

        Call {
            args: PyValue::PyTuple(vec![stations]),
            kwargs: PyValue::PyDict(kwargs),
            ..call_to("repackagingSvc", "RepackageItems")
        }
    }

    fn give_ship(server: &Server, owner: i64, place: i64, flag: i64) -> i64 {
        items::create_assembled(&server.lock_database(), 100, owner, place, flag).unwrap()
    }

    #[test]
    fn an_empty_ship_is_packaged_without_asking() {
        let (server, caller, _) = bob_with_rope(1);
        let ship = give_ship(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG);

        let changes = changes(ask(&repackage_call(&[ship], false), &caller, &server));

        assert_eq!(changes.len(), 1);
        assert!(!saved(&server, ship).assembled);
        assert_eq!(changes[0].after, saved(&server, ship));
    }

    #[test]
    fn what_is_inside_is_only_destroyed_after_asking() {
        let (server, caller, _) = bob_with_rope(1);
        let owner = bob(&caller).id;
        let ship = give_ship(&server, owner, STATION_ID, HANGAR_FLAG);
        let inner_ship = give_ship(&server, owner, ship, CARGO_FLAG);

        let cargo = give_rope(&server, owner, ship, CARGO_FLAG, 2);
        let inner_cargo = give_rope(&server, owner, inner_ship, CARGO_FLAG, 1);

        let answer = ask(&repackage_call(&[ship], false), &caller, &server);

        assert_eq!(answer, Answer::Question(LOSE_CONTENTS));
        assert!(saved(&server, ship).assembled);
        assert_eq!(saved(&server, cargo.id), cargo);

        let changes = changes(ask(&repackage_call(&[ship], true), &caller, &server));
        assert_eq!(changes.len(), 4);
        assert!(!saved(&server, ship).assembled);

        for id in [inner_ship, cargo.id, inner_cargo.id] {
            assert_eq!(items::find(&server.lock_database(), id).unwrap(), None);
        }
    }

    #[test]
    fn what_is_in_a_container_goes_to_the_hangar() {
        let (server, caller, _, crate_id) = bob_with_crate(1);
        let inside = give_rope(&server, bob(&caller).id, crate_id, CONTAINER_FLAG, 2);

        let answer = ask(&repackage_call(&[crate_id], false), &caller, &server);
        assert_eq!(changes(answer).len(), 2);
        assert!(!saved(&server, crate_id).assembled);

        let inside = saved(&server, inside.id);
        assert_eq!(
            (inside.location_id, inside.flag_id, inside.quantity),
            (STATION_ID, HANGAR_FLAG, 2)
        );
    }

    #[test]
    fn some_items_cannot_be_repackaged() {
        let (server, caller, rope) = bob_with_rope(1);
        let owner = bob(&caller).id;
        let ship = give_ship(&server, owner, STATION_ID, HANGAR_FLAG);
        let in_cargo = give_ship(&server, owner, SHIP_ID, CARGO_FLAG);

        let cases = [
            (SHIP_ID, "The ship you're in can't be repackaged."),
            (rope.id, "This item is already packaged."),
            (in_cargo, "Items can only be repackaged in the hangar."),
        ];

        for (id, reason) in cases {
            let answer = ask(&repackage_call(&[ship, id], true), &caller, &server);

            assert_eq!(answer, refused_with(reason));
        }

        assert!(saved(&server, ship).assembled);
    }
}
