//! Destroying items.

use rusqlite::Connection;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Change};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::places::{Problem, changed, find_item, item_ids, refused};

/// Destroys the items: (list of items, where they are).
pub fn trash_items(call: &Call, character: &Character, server: &Server) -> Answer {
    let ids = match item_ids(&call.args, 0) {
        Some(ids) => ids,
        None => return Answer::Unhandled,
    };

    changed(trash(&mut server.lock_database(), character, &ids))
}

/// What's inside an item is destroyed with it. When one of them can't be, none of them are.
fn trash(
    database: &mut Connection,
    character: &Character,
    ids: &[i64],
) -> Result<Vec<Change>, Problem> {
    let transaction = database.transaction()?;
    let mut changes = Vec::new();

    for id in ids {
        if Some(*id) == character.ship_id {
            return Err(refused("The ship you're in can't be trashed."));
        }

        let item = find_item(&transaction, character, *id)?;

        remove_contents(&transaction, character, item.id, &mut changes)?;
        changes.push(items::remove(&transaction, &item)?);
    }

    transaction.commit()?;
    Ok(changes)
}

/// Destroys everything inside an item, along with what's inside those.
pub fn remove_contents(
    database: &Connection,
    character: &Character,
    item_id: i64,
    changes: &mut Vec<Change>,
) -> rusqlite::Result<()> {
    for content in items::in_location(database, item_id, character.id)? {
        remove_contents(database, character, content.id, changes)?;
        changes.push(items::remove(database, &content)?);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, ask, bob, bob_with_rope, changes, give_rope, number, refused_with,
        saved,
    };
    use crate::services::tests::call_to;
    use wire::PyValue;

    fn trash_call(ids: &[i64]) -> Call {
        let mut list = Vec::new();

        for id in ids {
            list.push(number(*id));
        }

        Call {
            args: PyValue::PyTuple(vec![PyValue::PyList(list), number(STATION_ID)]),
            ..call_to("invbroker", "TrashItems")
        }
    }

    #[test]
    fn trashed_items_are_gone_with_what_was_inside() {
        let (server, caller, rope) = bob_with_rope(10);
        let owner = bob(&caller).id;

        let spare_ship =
            items::create_assembled(&server.lock_database(), 100, owner, STATION_ID, HANGAR_FLAG)
                .unwrap();

        give_rope(&server, owner, spare_ship, CARGO_FLAG, 1);

        let call = trash_call(&[rope.id, spare_ship]);
        assert_eq!(changes(ask(&call, &caller, &server)).len(), 3);

        let database = server.lock_database();
        let left = items::in_location(&database, STATION_ID, owner).unwrap();

        // Only the ship that Bob is in
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, SHIP_ID);

        let inside = items::in_location(&database, spare_ship, owner).unwrap();
        assert_eq!(inside, vec![]);
    }

    #[test]
    fn the_ship_the_character_is_in_stays() {
        let (server, caller, rope) = bob_with_rope(10);
        let answer = ask(&trash_call(&[rope.id, SHIP_ID]), &caller, &server);

        let refused = refused_with("The ship you're in can't be trashed.");

        assert_eq!(answer, refused);
        assert_eq!(saved(&server, rope.id), rope);
    }
}
