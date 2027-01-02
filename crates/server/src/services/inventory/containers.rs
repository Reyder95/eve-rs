//! Containers: items that other items can be put in, in the hangar or in a ship.

use rusqlite::Connection;
use static_data::{ItemType, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, CONTAINER_FLAG, Change, HANGAR_FLAG, UNLOCKED_FLAG};
use crate::packet::Call;
use crate::services::Answer;
use crate::services::inventory::places::{Problem, find_item, refusal, refused, type_of};
use crate::services::values::integer_at;

const CARGO_CONTAINERS: i64 = 12;
const SECURE_CONTAINERS: i64 = 340;
const AUDIT_LOG_CONTAINERS: i64 = 448;
const FREIGHT_CONTAINERS: i64 = 649;

pub fn is_container(item_type: &ItemType) -> bool {
    matches!(
        item_type.group_id,
        CARGO_CONTAINERS | SECURE_CONTAINERS | AUDIT_LOG_CONTAINERS | FREIGHT_CONTAINERS
    )
}

/// The flag that items get in this type of container.
pub fn contents_flag(container_type: &ItemType) -> i64 {
    if container_type.group_id == AUDIT_LOG_CONTAINERS {
        UNLOCKED_FLAG
    } else {
        CONTAINER_FLAG
    }
}

/// Answers for the calls that are only about containers.
pub fn call(call: &Call, character: &Character, server: &Server) -> Answer {
    match call.method.as_str() {
        "AssembleCargoContainer" => assemble_container(call, character, server),
        // Which of these containers can't be opened. The client asks each time one changes.
        "ValidateItemListCanBeOpened" => Answer::Result(PyValue::PyList(Vec::new())),
        // What an audit log container needs its password for, and whether it locks new items
        "ALSCConfigGet" => Answer::Result(PyValue::PyInteger(0)),
        "HasExistingPasswordSet" | "SetPassword" | "RetrievePassword" => {
            Answer::Refused("Container passwords aren't available yet.".to_string())
        }
        "ALSCConfigSet" => Answer::Refused("Container settings can't be changed yet.".to_string()),
        "ALSCLockItems" | "ALSCUnlockItems" => {
            Answer::Refused("Items in containers can't be locked yet.".to_string())
        }
        "ALSCLogGet" => Answer::Refused("Container logs aren't available yet.".to_string()),
        _ => Answer::Unhandled,
    }
}

/// Assembles one container: (the container or a stack of them). The client doesn't read the answer.
fn assemble_container(call: &Call, character: &Character, server: &Server) -> Answer {
    let Some(id) = integer_at(&call.args, 0) else {
        return Answer::Unhandled;
    };

    let mut database = server.lock_database();

    match assemble(&mut database, &server.game_data, character, id) {
        // The client may still know the container by the name it had before it was packaged
        Ok((name, changes)) => Answer::Renamed {
            result: PyValue::PyNone,
            names: vec![name],
            changes,
        },
        Err(problem) => refusal(problem),
    }
}

/// Returns the container's ID and name, and what changed.
fn assemble(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    id: i64,
) -> Result<((i64, String), Vec<Change>), Problem> {
    let transaction = database.transaction()?;
    let item = find_item(&transaction, character, id)?;
    let item_type = type_of(&item, game_data)?;

    if !is_container(item_type) {
        return Err(refused("This isn't a container."));
    }

    if item.assembled {
        return Err(refused("This container is already assembled."));
    }

    if item.location_id != character.station_id || item.flag_id != HANGAR_FLAG {
        return Err(refused("Containers can only be assembled in the hangar."));
    }

    let mut changes = Vec::new();
    let container_id = items::assemble_one(&transaction, &item, &mut changes)?;

    transaction.commit()?;
    Ok(((container_id, item_type.name.clone()), changes))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, Item};
    use crate::services::Caller;
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, add_call, ask, bob, bob_with_rope, changes, give_rope, number,
        refused_with, saved,
    };
    use crate::services::tests::{ACCOUNT_ID, call_to, create_character};

    pub const CRATE: i64 = 110;
    const AUDITED_CRATE: i64 = 111;

    /// Bob with some rope and an assembled crate in the hangar. A crate has room for two ropes. It
    /// takes up 1 m³ itself, or 0.1 when it's packaged.
    pub fn bob_with_crate(ropes: i64) -> (Server, Caller, Item, i64) {
        let (mut server, caller, rope) = bob_with_rope(ropes);

        for (id, group_id, name) in [
            (CRATE, SECURE_CONTAINERS, "Crate"),
            (AUDITED_CRATE, AUDIT_LOG_CONTAINERS, "Audited Crate"),
        ] {
            let item_type = ItemType {
                id,
                group_id,
                name: name.to_string(),
                volume: 1.0,
                packaged_volume: 0.1,
                capacity: 1.0,
                ..server.game_data.types[&rope.type_id].clone()
            };

            server.game_data.types.insert(id, item_type);
        }

        let id = give_crate(&server, bob(&caller).id, CRATE, STATION_ID, HANGAR_FLAG);
        (server, caller, rope, id)
    }

    fn give_crate(server: &Server, owner: i64, type_id: i64, place: i64, flag: i64) -> i64 {
        items::create_assembled(&server.lock_database(), type_id, owner, place, flag).unwrap()
    }

    fn packaged(server: &Server, owner: i64, place: i64, flag: i64, quantity: i64) -> Item {
        items::create_stack(&server.lock_database(), CRATE, owner, place, flag, quantity).unwrap()
    }

    fn put(server: &Server, caller: &Caller, place: i64, item: i64, quantity: i64) -> Answer {
        ask(
            &add_call(place, item, quantity, PyValue::PyNone),
            caller,
            server,
        )
    }

    fn assemble_call(id: i64) -> Call {
        let args = vec![number(id), PyValue::PyNone, PyValue::PyFloat(0.0)];

        Call {
            args: PyValue::PyTuple(args),
            ..call_to("invbroker", "AssembleCargoContainer")
        }
    }

    #[test]
    fn a_container_comes_off_a_stack() {
        let (server, caller, _, _) = bob_with_crate(1);
        let stack = packaged(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, 3);

        let Answer::Renamed { names, changes, .. } =
            ask(&assemble_call(stack.id), &caller, &server)
        else {
            panic!("expected a container with its name");
        };

        let assembled = &changes[1].after;

        assert_eq!(names, vec![(assembled.id, "Crate".to_string())]);
        assert_eq!(saved(&server, stack.id).quantity, 2);
        assert!(saved(&server, assembled.id).assembled);
    }

    #[test]
    fn every_container_can_be_opened() {
        let (server, caller, _, _) = bob_with_crate(1);
        let call = call_to("invbroker", "ValidateItemListCanBeOpened");

        assert_eq!(
            ask(&call, &caller, &server),
            Answer::Result(PyValue::PyList(Vec::new()))
        );
    }

    #[test]
    fn some_items_cannot_be_assembled() {
        let (server, caller, rope, crate_id) = bob_with_crate(1);
        let owner = bob(&caller).id;
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");
        let in_cargo = packaged(&server, owner, SHIP_ID, CARGO_FLAG, 1);
        let anns = packaged(&server, ann, STATION_ID, HANGAR_FLAG, 1);

        let cases = [
            (rope.id, "This isn't a container."),
            (crate_id, "This container is already assembled."),
            (
                in_cargo.id,
                "Containers can only be assembled in the hangar.",
            ),
            (anns.id, "This item belongs to someone else."),
            (-1, "This item doesn't exist."),
        ];

        for (id, reason) in cases {
            let answer = ask(&assemble_call(id), &caller, &server);
            assert_eq!(answer, refused_with(reason));
        }

        let empty = call_to("invbroker", "AssembleCargoContainer");
        assert_eq!(ask(&empty, &caller, &server), Answer::Unhandled);
    }

    #[test]
    fn items_go_in_until_the_container_is_full_and_come_out() {
        let (server, caller, rope, crate_id) = bob_with_crate(10);

        let inside = changes(put(&server, &caller, crate_id, rope.id, 2));
        let inside = &inside[1].after;

        assert_eq!(
            (inside.location_id, inside.flag_id),
            (crate_id, CONTAINER_FLAG)
        );

        let no_space = Answer::NoSpace {
            available: 0.0,
            volume: 0.5,
        };

        assert_eq!(put(&server, &caller, crate_id, rope.id, 1), no_space);

        changes(put(&server, &caller, STATION_ID, inside.id, 2));
        assert_eq!(saved(&server, inside.id).location_id, STATION_ID);
    }

    #[test]
    fn a_full_container_has_exactly_no_room_left() {
        let (mut server, caller, rope, crate_id) = bob_with_crate(10);
        let types = &mut server.game_data.types;

        // 0.3 - 3 * 0.1 isn't exactly 0
        types.get_mut(&CRATE).unwrap().capacity = 0.3;
        types.get_mut(&rope.type_id).unwrap().packaged_volume = 0.1;

        changes(put(&server, &caller, crate_id, rope.id, 3));

        let no_space = Answer::NoSpace {
            available: 0.0,
            volume: 0.1,
        };

        assert_eq!(put(&server, &caller, crate_id, rope.id, 1), no_space);
    }

    #[test]
    fn a_container_in_a_ship_can_be_used() {
        let (server, caller, rope, crate_id) = bob_with_crate(10);

        changes(put(&server, &caller, SHIP_ID, crate_id, 1));

        let inside = changes(put(&server, &caller, crate_id, rope.id, 2));
        let inside = &inside[1].after;

        // The full crate still takes up 1 of the hold's 1.5 m³
        changes(put(&server, &caller, SHIP_ID, rope.id, 1));

        let no_space = Answer::NoSpace {
            available: 0.0,
            volume: 0.5,
        };

        assert_eq!(put(&server, &caller, SHIP_ID, rope.id, 1), no_space);

        changes(put(&server, &caller, STATION_ID, inside.id, 1));
        assert_eq!(saved(&server, inside.id).quantity, 1);
    }

    #[test]
    fn a_container_somewhere_else_is_out_of_reach() {
        let (server, caller, rope, _) = bob_with_crate(1);
        let owner = bob(&caller).id;
        let far = give_crate(&server, owner, CRATE, 2001, HANGAR_FLAG);
        let inside = give_rope(&server, owner, far, CONTAINER_FLAG, 1);

        let refused = refused_with("This item is somewhere else.");

        assert_eq!(put(&server, &caller, far, rope.id, 1), refused);
        assert_eq!(put(&server, &caller, STATION_ID, inside.id, 1), refused);
    }

    #[test]
    fn some_items_stay_out_of_containers() {
        let (server, caller, rope, crate_id) = bob_with_crate(1);
        let owner = bob(&caller).id;
        let other = give_crate(&server, owner, CRATE, STATION_ID, HANGAR_FLAG);
        let stack = packaged(&server, owner, STATION_ID, HANGAR_FLAG, 1);

        let ship = give_crate(&server, owner, 100, STATION_ID, HANGAR_FLAG);
        let nested = "Containers can't be put in other containers.";

        let cases = [
            (crate_id, crate_id, nested),
            (crate_id, other, nested),
            (crate_id, stack.id, nested),
            (crate_id, ship, "An assembled ship can't be put there."),
            (
                stack.id,
                rope.id,
                "This container has to be assembled first.",
            ),
        ];

        for (place, item, reason) in cases {
            let answer = put(&server, &caller, place, item, 1);
            assert_eq!(answer, refused_with(reason));
        }
    }

    #[test]
    fn audit_log_containers_hold_unlocked_items() {
        let (server, caller, rope, _) = bob_with_crate(1);
        let owner = bob(&caller).id;
        let audited = give_crate(&server, owner, AUDITED_CRATE, STATION_ID, HANGAR_FLAG);

        changes(put(&server, &caller, audited, rope.id, 1));
        assert_eq!(saved(&server, rope.id).flag_id, UNLOCKED_FLAG);

        let settings = Call {
            inventory: Some(audited),
            ..call_to("invbroker", "ALSCConfigGet")
        };

        assert_eq!(
            ask(&settings, &caller, &server),
            Answer::Result(PyValue::PyInteger(0))
        );
    }

    #[test]
    fn stacks_in_a_container_are_put_together() {
        let (server, caller, _, crate_id) = bob_with_crate(1);
        let owner = bob(&caller).id;
        let first = give_rope(&server, owner, crate_id, CONTAINER_FLAG, 1);
        give_rope(&server, owner, crate_id, CONTAINER_FLAG, 1);

        let call = Call {
            inventory: Some(crate_id),
            ..call_to("invbroker", "StackAll")
        };

        assert_eq!(changes(ask(&call, &caller, &server)).len(), 2);
        assert_eq!(saved(&server, first.id).quantity, 2);
    }
}
