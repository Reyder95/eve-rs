//! How the client sees loaded ammo.
//!
//! It isn't an item there, but a part of the ship. Its ID is (ship, flag of the slot, type), and
//! how much there is of it is an attribute.

use static_data::{Attributes, StaticData};
use wire::{DbType, PyValue};

use crate::clock;
use crate::items::{Change, Item, TRASH_LOCATION};
use crate::services::dogma::type_attributes;
use crate::services::fitting::ammo::is_loaded;
use crate::services::values::{columns, key_val, text};

const QUANTITY: i64 = 805;

const COLUMNS: &[(&str, DbType)] = &[
    ("instanceID", DbType::I8),
    ("flagID", DbType::I2),
    ("typeID", DbType::I4),
    ("quantity", DbType::I4),
];

/// The client's ID for this ammo.
pub fn key(ammo: &Item) -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyInteger(ammo.location_id),
        PyValue::PyInteger(ammo.flag_id),
        PyValue::PyInteger(ammo.type_id),
    ])
}

/// How much there is, for the state of the ship.
pub fn quantity_row(ammo: &Item) -> PyValue {
    PyValue::PyPackedRow {
        columns: columns(COLUMNS),
        virtual_columns: Vec::new(),
        values: vec![
            PyValue::PyInteger(ammo.location_id),
            PyValue::PyInteger(ammo.flag_id),
            PyValue::PyInteger(ammo.type_id),
            PyValue::PyInteger(ammo.quantity),
        ],
    }
}

/// Its stats, shaped like those of a module.
pub fn info(ammo: &Item, attributes: &Attributes) -> PyValue {
    let now = PyValue::PyInteger(clock::now());
    let mut values = Vec::new();

    for (id, value) in attributes {
        if *id != QUANTITY {
            values.push((PyValue::PyInteger(*id), PyValue::PyFloat(*value)));
        }
    }

    values.push((
        PyValue::PyInteger(QUANTITY),
        PyValue::PyInteger(ammo.quantity),
    ));

    key_val(vec![
        ("itemID", key(ammo)),
        ("invItem", PyValue::PyNone),
        ("activeEffects", PyValue::PyDict(vec![])),
        ("time", now.clone()),
        ("attributes", PyValue::PyDict(values)),
        ("wallclockTime", now),
    ])
}

/// The changes the client is told about as items. Ammo disappears when it's loaded, and is a new
/// item when it's unloaded.
pub fn item_changes(changes: &[Change]) -> Vec<Change> {
    let mut seen = Vec::new();

    for change in changes {
        let before = change.before.clone().filter(|item| !is_loaded(item));

        if !is_loaded(&change.after) {
            seen.push(Change {
                before,
                after: change.after.clone(),
            });

            continue;
        }

        if let Some(before) = before {
            let after = Item {
                location_id: TRASH_LOCATION,
                ..before.clone()
            };

            seen.push(Change {
                before: Some(before),
                after,
            });
        }
    }

    seen
}

/// A notification: its name and its arguments.
pub type Notice = (&'static str, PyValue);

/// What tells the client about ammo that left the slots of the ship the character is in. The
/// client doesn't show the ammo in other ships.
pub fn unloaded_notices(changes: &[Change], ship_id: Option<i64>) -> Vec<Notice> {
    let mut notices = Vec::new();

    for change in changes {
        let (before, after) = loaded_in(change, ship_id);

        let before = match before {
            Some(before) => before,
            None => continue,
        };

        let still_there = match after {
            Some(after) => key(after) == key(before),
            None => false,
        };

        if !still_there {
            notices.push(quantity_notice(before, 0, before.quantity));
        }
    }

    notices
}

/// What tells the client about ammo that was added to the slots of the ship the character is in.
pub fn loaded_notices(
    changes: &[Change],
    ship_id: Option<i64>,
    game_data: &StaticData,
) -> Vec<Notice> {
    let mut notices = Vec::new();

    for change in changes {
        let (before, after) = loaded_in(change, ship_id);

        let after = match after {
            Some(after) => after,
            None => continue,
        };

        let same = before.filter(|before| key(before) == key(after));

        let old_quantity = match same {
            Some(before) => before.quantity,
            None => 0,
        };

        if old_quantity == after.quantity {
            continue;
        }

        // The client has to know its stats before its quantity can change. It works out what the
        // ship and skills change about them by itself
        if old_quantity == 0 {
            let ship = PyValue::PyInteger(after.location_id);
            let attributes = type_attributes(after.type_id, game_data);
            let args = PyValue::PyTuple(vec![ship, info(after, &attributes)]);

            notices.push(("OnGodmaPrimeItem", args));
        }

        notices.push(quantity_notice(after, after.quantity, old_quantity));
    }

    notices
}

/// The item before and after the change, each only if it was loaded in this ship.
fn loaded_in(change: &Change, ship_id: Option<i64>) -> (Option<&Item>, Option<&Item>) {
    let in_ship = |item: &&Item| Some(item.location_id) == ship_id && is_loaded(item);

    let before = change.before.as_ref().filter(in_ship);
    let after = Some(&change.after).filter(in_ship);

    (before, after)
}

/// The change: (its name, the owner, the ammo, the attribute, when, the new value, the old value,
/// None).
fn quantity_notice(ammo: &Item, new: i64, old: i64) -> Notice {
    let change = PyValue::PyTuple(vec![
        text("OnModuleAttributeChange"),
        PyValue::PyInteger(ammo.owner_id),
        key(ammo),
        PyValue::PyInteger(QUANTITY),
        PyValue::PyInteger(clock::now()),
        PyValue::PyInteger(new),
        PyValue::PyInteger(old),
        PyValue::PyNone,
    ]);

    let args = PyValue::PyTuple(vec![PyValue::PyList(vec![change])]);

    ("OnModuleAttributeChanges", args)
}
