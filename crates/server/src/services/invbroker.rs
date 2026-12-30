//! Inventory: what items are and where they are.

use wire::{Column, DbType, PyValue, descriptor_with_virtual_columns};

use crate::packet::Call;
use crate::services::Answer;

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

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetItemDescriptor" => Answer::Result(item_descriptor()),
        _ => Answer::Unhandled,
    }
}

fn item_descriptor() -> PyValue {
    let mut columns = Vec::new();

    for (name, db_type) in ITEM_COLUMNS {
        columns.push(Column {
            name: name.to_string(),
            db_type: *db_type,
        });
    }

    descriptor_with_virtual_columns(&columns, ITEM_VIRTUAL_COLUMNS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn the_item_descriptor_matches_the_recording() {
        let call = call_to("invbroker", "GetItemDescriptor");

        let answer = match super::call(&call) {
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
