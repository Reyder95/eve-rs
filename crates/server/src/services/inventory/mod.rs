//! Inventory: what items are and where they are.

pub mod containers;
pub mod moving;
pub mod naming;
pub mod places;
pub mod rows;
pub mod stacking;
pub mod trash;

mod bays;
mod parking;
mod repackaging;

use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::fitting::ammo::is_loaded;
use crate::services::fitting::slots::has_effect;
use crate::services::inventory::rows::{item_descriptor, item_row};
use crate::services::values::{integer_at, integer_named, named, set};
use crate::services::{Answer, Caller, dogma, fitting};

/// The client's number for the hangar of the station the character is in.
pub const HANGAR: i64 = 10004;

/// The attribute for how many turrets fit on a ship, and the effect every turret has.
const TURRET_SLOTS: i64 = 102;
const TURRET: i64 = 42;

/// Answers for `invbroker` and `repackagingSvc`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    // The client asks for this one before a character is picked
    if call.method == "GetItemDescriptor" {
        return Answer::Result(item_descriptor());
    }

    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    match call.method.as_str() {
        "GetInventory" => open_container(call, character),
        "GetInventoryFromId" => open_place(call, character, server),
        "List" => list(call, character, server),
        "ListByFlags" => list_by_flags(call, character, server),
        "GetContainerContents" => contents(call, character, server),
        "GetSelfInvItem" => place_itself(call, character, server),
        "GetAvailableTurretSlots" => turret_slots(call, character, server),
        "Add" => moving::add(call, character, server),
        "MultiAdd" => moving::multi_add(call, character, server),
        "MultiMerge" => stacking::multi_merge(call, character, server),
        "StackAll" => stacking::stack_all(call, character, server),
        "SplitStack" => stacking::split_stack(call, character, server),
        "FitFitting" => fitting::applying::fit_fitting(call, character, server),
        "StripFitting" => fitting::strip_fitting(call, character, server),
        "DestroyFitting" => fitting::destroy_rig(call, character, server),
        "SetLabel" => naming::set_label(call, character, server),
        "TrashItems" => trash::trash_items(call, character, server),
        "RepackageItems" => repackaging::repackage_items(call, character, server),
        "DepositPlexToVault" => Answer::Refused("The PLEX Vault isn't available yet.".to_string()),
        _ => containers::call(call, character, server),
    }
}

/// Opens an inventory by the client's number for it. Only the hangar exists so far.
fn open_container(call: &Call, character: &Character) -> Answer {
    match integer_at(&call.args, 0) {
        Some(HANGAR) => Answer::Inventory(character.station_id),
        _ => Answer::Unhandled,
    }
}

/// Opens the inventory of the character, their station, or an item of theirs such as a ship.
fn open_place(call: &Call, character: &Character, server: &Server) -> Answer {
    let id = match integer_at(&call.args, 0) {
        Some(id) => id,
        None => return Answer::Unhandled,
    };

    if id == character.id || id == character.station_id {
        return Answer::Inventory(id);
    }

    match items::find(&server.lock_database(), id) {
        Ok(Some(item)) => {
            if item.owner_id == character.id {
                Answer::Inventory(id)
            } else {
                Answer::Refused("This item belongs to someone else.".to_string())
            }
        }
        Ok(None) => Answer::Refused("This item doesn't exist.".to_string()),
        Err(error) => couldnt_load(id, error),
    }
}

/// The character's items in the bound inventory. The client can ask for only the ones with one
/// flag, such as what's in the cargo hold.
fn list(call: &Call, character: &Character, server: &Server) -> Answer {
    let place_id = match call.inventory {
        Some(place_id) => place_id,
        None => return Answer::Unhandled,
    };

    let items = match items::in_location(&server.lock_database(), place_id, character.id) {
        Ok(items) => items,
        Err(error) => return couldnt_load(place_id, error),
    };

    let flag = integer_named(&call.kwargs, "flag");
    let mut rows = Vec::new();

    for item in &items {
        // To the client, loaded ammo isn't an item
        if is_loaded(item) {
            continue;
        }

        if flag.is_none() || flag == Some(item.flag_id) {
            rows.push(item_row(item, &server.game_data));
        }
    }

    Answer::Result(set(rows))
}

/// The character's items with any of these flags. The client asks for a ship's module slots and
/// drone bay this way.
fn list_by_flags(call: &Call, character: &Character, server: &Server) -> Answer {
    let place_id = match call.inventory {
        Some(place_id) => place_id,
        None => return Answer::Unhandled,
    };

    let flags = match named(&call.kwargs, "flags") {
        Some(PyValue::PyList(flags)) => flags,
        _ => return Answer::Unhandled,
    };

    let items = match items::in_location(&server.lock_database(), place_id, character.id) {
        Ok(items) => items,
        Err(error) => return couldnt_load(place_id, error),
    };

    let mut rows = Vec::new();

    for item in &items {
        if flags.contains(&PyValue::PyInteger(item.flag_id)) && !is_loaded(item) {
            rows.push(item_row(item, &server.game_data));
        }
    }

    Answer::Result(PyValue::PyList(rows))
}

/// For the View Contents window: (ship, station).
fn contents(call: &Call, character: &Character, server: &Server) -> Answer {
    match integer_at(&call.args, 0) {
        Some(ship_id) => items_in(ship_id, character, server),
        None => Answer::Unhandled,
    }
}

/// Everything of the character's in a ship. Unlike the other lists, this one shows loaded ammo.
pub fn items_in(ship_id: i64, character: &Character, server: &Server) -> Answer {
    match items::in_location(&server.lock_database(), ship_id, character.id) {
        Ok(items) => {
            let rows = items.iter().map(|item| item_row(item, &server.game_data));
            Answer::Result(PyValue::PyList(rows.collect()))
        }
        Err(error) => couldnt_load(ship_id, error),
    }
}

/// The ship or station the bound inventory belongs to, as an item.
fn place_itself(call: &Call, character: &Character, server: &Server) -> Answer {
    let place_id = match call.inventory {
        Some(place_id) => place_id,
        None => return Answer::Unhandled,
    };

    if let Some(station) = server.game_data.stations.get(&place_id) {
        // Stations are in themselves, like in the recording
        let item = Item {
            id: station.id,
            type_id: station.type_id,
            owner_id: station.owner_id,
            location_id: station.id,
            flag_id: 0,
            quantity: 1,
            assembled: false,
        };

        return Answer::Result(item_row(&item, &server.game_data));
    }

    match items::find(&server.lock_database(), place_id) {
        Ok(Some(item)) => {
            if item.owner_id == character.id {
                Answer::Result(item_row(&item, &server.game_data))
            } else {
                Answer::Refused("This item belongs to someone else.".to_string())
            }
        }
        Ok(None) => Answer::Unhandled,
        Err(error) => couldnt_load(place_id, error),
    }
}

/// How many more turrets fit on the ship.
fn turret_slots(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = match call.inventory {
        Some(ship_id) => ship_id,
        None => return Answer::Unhandled,
    };

    let database = server.lock_database();

    let ship = match items::find(&database, ship_id) {
        Ok(Some(ship)) => ship,
        Ok(None) => return Answer::Unhandled,
        Err(error) => return couldnt_load(ship_id, error),
    };

    if ship.owner_id != character.id {
        return Answer::Refused("This item belongs to someone else.".to_string());
    }

    let modules = match fitting::modules(&database, &ship) {
        Ok(modules) => modules,
        Err(error) => return couldnt_load(ship_id, error),
    };

    let attributes = dogma::type_attributes(ship.type_id, &server.game_data);
    let mut slots = dogma::value(&attributes, TURRET_SLOTS) as i64;

    for module in &modules {
        if has_effect(module.item.type_id, TURRET, &server.game_data) {
            slots -= 1;
        }
    }

    Answer::Result(PyValue::PyInteger(slots))
}

pub fn couldnt_load(id: i64, error: rusqlite::Error) -> Answer {
    println!("Couldn't load the items of {id}: {error}");
    Answer::Refused("The server couldn't load these items.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{
        ACCOUNT_ID, bob_in_game, call_to, caller, create_character, server,
    };
    use crate::services::values::text;

    const STATION_ID: i64 = 2000;
    const SHIP_ID: i64 = 1_000_000_000_001;

    /// The way the recording's #223 shows a ship.
    const SHIP_ROW: &str = "Row(itemID=1000000000001, typeID=100, ownerID=90000001, \
        locationID=2000, flagID=4, quantity=-1, groupID=10, categoryID=6, customInfo=b\"\")";

    fn open(method: &str, id: i64) -> Answer {
        let (server, caller) = bob_in_game();

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(id), PyValue::PyNone]),
            ..call_to("invbroker", method)
        };

        super::call(&call, &caller, &server)
    }

    fn ask(method: &str, place_id: i64, flag: PyValue) -> String {
        let (server, caller) = bob_in_game();

        let call = Call {
            kwargs: PyValue::PyDict(vec![(text("flag"), flag)]),
            inventory: Some(place_id),
            ..call_to("invbroker", method)
        };

        match super::call(&call, &caller, &server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn the_hangar_is_the_stations_inventory() {
        assert_eq!(open("GetInventory", 10004), Answer::Inventory(STATION_ID));
        assert_eq!(open("GetInventory", 10001), Answer::Unhandled);
    }

    #[test]
    fn a_ship_has_an_inventory() {
        let missing = Answer::Refused("This item doesn't exist.".to_string());

        assert_eq!(
            open("GetInventoryFromId", SHIP_ID),
            Answer::Inventory(SHIP_ID)
        );

        assert_eq!(open("GetInventoryFromId", SHIP_ID + 1), missing);
    }

    #[test]
    fn the_ship_of_another_player_cannot_be_opened() {
        let (server, caller) = bob_in_game();
        create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        let anns_ship = SHIP_ID + 1;

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(anns_ship)]),
            ..call_to("invbroker", "GetInventoryFromId")
        };

        let refused = Answer::Refused("This item belongs to someone else.".to_string());

        assert_eq!(super::call(&call, &caller, &server), refused);
    }

    #[test]
    fn the_hangar_lists_the_ship() {
        let ships = format!("ObjectEx1((__builtin__.set, ([{SHIP_ROW}],)))");
        let nothing = "ObjectEx1((__builtin__.set, ([],)))";

        assert_eq!(ask("List", STATION_ID, PyValue::PyNone), ships);
        assert_eq!(ask("List", STATION_ID, PyValue::PyInteger(4)), ships);
        assert_eq!(ask("List", STATION_ID, PyValue::PyInteger(5)), nothing);
        assert_eq!(ask("List", SHIP_ID, PyValue::PyNone), nothing);
    }

    #[test]
    fn items_are_listed_by_their_flags() {
        let (server, caller) = bob_in_game();

        let cases = [
            (vec![27, 4], format!("[{SHIP_ROW}]")),
            (vec![27, 87], "[]".to_string()),
        ];

        for (flags, expected) in cases {
            let mut list = Vec::new();

            for flag in flags {
                list.push(PyValue::PyInteger(flag));
            }

            let call = Call {
                kwargs: PyValue::PyDict(vec![(text("flags"), PyValue::PyList(list))]),
                inventory: Some(STATION_ID),
                ..call_to("invbroker", "ListByFlags")
            };

            match super::call(&call, &caller, &server) {
                Answer::Result(answer) => assert_eq!(answer.to_string(), expected),
                other => panic!("expected a result, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_contents_of_a_ship_can_be_viewed() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        let view = || {
            let args = vec![PyValue::PyInteger(SHIP_ID), PyValue::PyInteger(STATION_ID)];

            let call = Call {
                args: PyValue::PyTuple(args),
                ..call_to("invbroker", "GetContainerContents")
            };

            match super::call(&call, &caller, &server) {
                Answer::Result(PyValue::PyList(rows)) => rows.len(),
                other => panic!("expected a list, got {other:?}"),
            }
        };

        assert_eq!(view(), 0);

        for owner in [bob, ann] {
            let flag = items::CARGO_FLAG;
            items::create_stack(&server.lock_database(), 101, owner, SHIP_ID, flag, 1).unwrap();
        }

        assert_eq!(view(), 1);
    }

    #[test]
    fn turrets_fit_on_the_ship() {
        let slots = ask("GetAvailableTurretSlots", SHIP_ID, PyValue::PyNone);

        assert_eq!(slots, "2");
    }

    #[test]
    fn a_place_is_an_item_too() {
        // Shaped like the recording's #226
        let station = "Row(itemID=2000, typeID=100, ownerID=5, locationID=2000, flagID=0, \
            quantity=1, groupID=10, categoryID=6, customInfo=b\"\")";

        assert_eq!(ask("GetSelfInvItem", SHIP_ID, PyValue::PyNone), SHIP_ROW);
        assert_eq!(ask("GetSelfInvItem", STATION_ID, PyValue::PyNone), station);
    }

    #[test]
    fn the_item_descriptor_matches_the_recording() {
        let call = call_to("invbroker", "GetItemDescriptor");

        let answer = match super::call(&call, &caller(), &server()) {
            Answer::Result(answer) => answer,
            other => panic!("expected the item descriptor, got {other:?}"),
        };

        let recorded = "ObjectEx1((blue.DBRowDescriptor, (((b\"itemID\", 20), \
                        (b\"typeID\", 3), (b\"ownerID\", 3), (b\"locationID\", 20), \
                        (b\"flagID\", 2), (b\"quantity\", 3), (b\"groupID\", 3), \
                        (b\"categoryID\", 3), (b\"customInfo\", 129)),), \
                        [(b\"stacksize\", eve.common.script.sys.eveCfg.StackSize), \
                        (b\"singleton\", eve.common.script.sys.eveCfg.Singleton)]))";

        assert_eq!(answer.to_string(), recorded);
    }
}
