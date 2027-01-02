//! How the client reads items: a row for each one, and the changes made to them.

use static_data::StaticData;
use wire::{DbType, PyValue, VirtualColumn, descriptor_with_virtual_columns};

use crate::items::{Change, Item};
use crate::services::character_details::integer_or_none;
use crate::services::values::{columns, text};

/// The quantity the client expects for an assembled item.
pub const ASSEMBLED: i64 = -1;

/// The client's numbers for the columns a change can be about.
const LOCATION_COLUMN: i64 = 3;
const FLAG_COLUMN: i64 = 4;
const STACK_SIZE_COLUMN: i64 = 9;
const ASSEMBLED_COLUMN: i64 = 10;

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

pub fn item_descriptor() -> PyValue {
    descriptor_with_virtual_columns(&columns(ITEM_COLUMNS), &virtual_columns())
}

/// The arguments of each `OnItemsChanged` that tells the client about these changes. One holds
/// every item with the same old values: (items, old values, None).
pub fn change_notices(changes: &[Change], game_data: &StaticData) -> Vec<PyValue> {
    let mut groups: Vec<(PyValue, Vec<PyValue>)> = Vec::new();

    for change in changes {
        let old_values = old_values(change);
        let row = item_row(&change.after, game_data);

        match groups.iter_mut().find(|(values, _)| *values == old_values) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((old_values, vec![row])),
        }
    }

    let mut notices = Vec::new();

    for (old_values, rows) in groups {
        let rows = PyValue::PyList(rows);
        notices.push(PyValue::PyTuple(vec![rows, old_values, PyValue::PyNone]));
    }

    notices
}

/// The columns that changed, each with what it was. A new item comes from location 0.
fn old_values(change: &Change) -> PyValue {
    let mut values = Vec::new();

    match &change.before {
        Some(before) => {
            let columns = [
                (
                    LOCATION_COLUMN,
                    before.location_id,
                    change.after.location_id,
                ),
                (FLAG_COLUMN, before.flag_id, change.after.flag_id),
                (STACK_SIZE_COLUMN, before.quantity, change.after.quantity),
                (
                    ASSEMBLED_COLUMN,
                    i64::from(before.assembled),
                    i64::from(change.after.assembled),
                ),
            ];

            for (column, old, new) in columns {
                if old != new {
                    values.push((PyValue::PyInteger(column), PyValue::PyInteger(old)));
                }
            }
        }
        None => {
            values.push((PyValue::PyInteger(LOCATION_COLUMN), PyValue::PyInteger(0)));
            values.push((PyValue::PyInteger(FLAG_COLUMN), PyValue::PyInteger(0)));
        }
    }

    PyValue::PyDict(values)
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
    use crate::services::tests::game_data;

    fn rope(id: i64, location_id: i64, flag_id: i64, quantity: i64) -> Item {
        Item {
            id,
            type_id: 101,
            owner_id: 1,
            location_id,
            flag_id,
            quantity,
            assembled: false,
        }
    }

    #[test]
    fn an_assembled_ship_was_packaged() {
        let packaged = Item {
            type_id: 100,
            ..rope(1, 2000, 4, 1)
        };

        let change = Change {
            before: Some(packaged.clone()),
            after: Item {
                assembled: true,
                ..packaged
            },
        };

        let notice = change_notices(&[change], &game_data())[0].to_string();

        assert!(notice.contains("quantity=-1, "), "{notice}");
        assert!(notice.ends_with("], {10: 0}, None)"), "{notice}");
    }

    #[test]
    fn items_with_the_same_change_are_together() {
        let changes = [
            Change {
                before: Some(rope(1, 2000, 4, 10)),
                after: rope(1, 7, 5, 10),
            },
            Change {
                before: Some(rope(2, 2000, 4, 10)),
                after: rope(2, 2000, 4, 6),
            },
            Change {
                before: Some(rope(3, 2000, 4, 90)),
                after: rope(3, 7, 5, 90),
            },
            Change {
                before: None,
                after: rope(4, 7, 5, 4),
            },
        ];

        let notices = change_notices(&changes, &game_data());
        let mut shown = Vec::new();

        for notice in &notices {
            shown.push(notice.to_string());
        }

        assert_eq!(shown.len(), 3);

        // Shaped like the recording's #296
        assert!(shown[0].starts_with("([Row(itemID=1, "), "{}", shown[0]);
        assert!(shown[0].contains("Row(itemID=3, "), "{}", shown[0]);
        assert!(
            shown[0].ends_with("], {3: 2000, 4: 4}, None)"),
            "{}",
            shown[0]
        );

        assert!(shown[1].contains("quantity=6, "), "{}", shown[1]);
        assert!(shown[1].ends_with("], {9: 10}, None)"), "{}", shown[1]);
        assert!(shown[2].ends_with("], {3: 0, 4: 0}, None)"), "{}", shown[2]);
    }
}
