//! Inventory: what items are and where they are.

use static_data::StaticData;
use wire::{DbType, PyValue, VirtualColumn, descriptor_with_virtual_columns};

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::character_details::integer_or_none;
use crate::services::values::{columns, integer_at, integer_named, set, text};
use crate::services::{Answer, Caller, dogma};

/// The client's number for the hangar of the station the character is in.
const HANGAR: i64 = 10004;

/// The attribute for how many turrets fit on a ship.
const TURRET_SLOTS: i64 = 102;

/// The quantity the client expects for an assembled item.
const ASSEMBLED: i64 = -1;

/// The columns of an item, as the client reads them in every inventory.
const ITEM_COLUMNS: &[(&str, DbType)] = &[
    ("itemID", DbType::I8),
    ("typeID", DbType::I4),
    ("ownerID", DbType::I4),
    ("locationID", DbType::I8),
    ("flagID", DbType::I2),
    ("quantity", DbType::I4),
    ("groupID", DbType::I4),
    ("categoryID", DbType::I4),
    ("customInfo", DbType::Str),
];

const ITEM_VIRTUAL_COLUMNS: &[(&str, &str)] = &[
    ("stacksize", "eve.common.script.sys.eveCfg.StackSize"),
    ("singleton", "eve.common.script.sys.eveCfg.Singleton"),
];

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
        "GetSelfInvItem" => place_itself(call, character, server),
        "GetAvailableTurretSlots" => turret_slots(call, character, server),
        _ => Answer::Unhandled,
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
        if flag.is_none() || flag == Some(item.flag_id) {
            rows.push(item_row(item, &server.game_data));
        }
    }

    Answer::Result(set(rows))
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

/// How many more turrets fit on the ship. Nothing can be fitted yet, so it's all of them.
fn turret_slots(call: &Call, character: &Character, server: &Server) -> Answer {
    let ship_id = match call.inventory {
        Some(ship_id) => ship_id,
        None => return Answer::Unhandled,
    };

    let ship = match items::find(&server.lock_database(), ship_id) {
        Ok(Some(ship)) => ship,
        Ok(None) => return Answer::Unhandled,
        Err(error) => return couldnt_load(ship_id, error),
    };

    if ship.owner_id != character.id {
        return Answer::Refused("This item belongs to someone else.".to_string());
    }

    let attributes = dogma::type_attributes(ship.type_id, &server.game_data);
    let slots = dogma::value(&attributes, TURRET_SLOTS);

    Answer::Result(PyValue::PyInteger(slots as i64))
}

fn couldnt_load(id: i64, error: rusqlite::Error) -> Answer {
    println!("Couldn't load the items of {id}: {error}");
    Answer::Refused("The server couldn't load these items.".to_string())
}

pub fn item_row(item: &Item, game_data: &StaticData) -> PyValue {
    let mut group_id = None;
    let mut category_id = None;

    if let Some(item_type) = game_data.types.get(&item.type_id) {
        group_id = Some(item_type.group_id);

        if let Some(group) = game_data.groups.get(&item_type.group_id) {
            category_id = Some(group.category_id);
        }
    }

    let quantity = if item.assembled {
        ASSEMBLED
    } else {
        item.quantity
    };

    PyValue::PyPackedRow {
        columns: columns(ITEM_COLUMNS),
        virtual_columns: virtual_columns(),
        values: vec![
            PyValue::PyInteger(item.id),
            PyValue::PyInteger(item.type_id),
            PyValue::PyInteger(item.owner_id),
            PyValue::PyInteger(item.location_id),
            PyValue::PyInteger(item.flag_id),
            PyValue::PyInteger(quantity),
            integer_or_none(group_id),
            integer_or_none(category_id),
            text(""),
        ],
    }
}

fn item_descriptor() -> PyValue {
    descriptor_with_virtual_columns(&columns(ITEM_COLUMNS), &virtual_columns())
}

fn virtual_columns() -> Vec<VirtualColumn> {
    let mut out = Vec::new();

    for (name, function) in ITEM_VIRTUAL_COLUMNS {
        out.push(VirtualColumn {
            name: name.to_string(),
            function: function.to_string(),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{
        ACCOUNT_ID, bob_in_game, call_to, caller, create_character, server,
    };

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
