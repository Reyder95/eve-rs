//! The market. Nothing can be bought or sold yet, so it has no orders and no price history.

use static_data::{ItemType, StaticData};
use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{argument, columns, elements, empty_table, rowset};
use crate::services::wallet::no_escrow;

const ORDER_COLUMNS: &[(&str, DbType)] = &[
    ("price", DbType::R8),
    ("volRemaining", DbType::I4),
    ("typeID", DbType::I4),
    ("range", DbType::I4),
    ("orderID", DbType::I8),
    ("volEntered", DbType::I4),
    ("minVolume", DbType::I4),
    ("bid", DbType::I4),
    ("issueDate", DbType::FileTime),
    ("duration", DbType::I4),
    ("stationID", DbType::I8),
    ("regionID", DbType::I4),
    ("solarSystemID", DbType::I4),
    ("constellationID", DbType::I4),
    ("jumps", DbType::I4),
];

const OWN_ORDER_COLUMNS: &[&str] = &[
    "orderID",
    "typeID",
    "charID",
    "regionID",
    "stationID",
    "range",
    "bid",
    "price",
    "volEntered",
    "volRemaining",
    "issueDate",
    "minVolume",
    "contraband",
    "duration",
    "isCorp",
    "solarSystemID",
    "escrow",
    "constellationID",
    "keyID",
    "orderState",
    "lastStateChange",
];

const HISTORY_COLUMNS: &[(&str, DbType)] = &[
    ("historyDate", DbType::FileTime),
    ("lowPrice", DbType::R8),
    ("highPrice", DbType::R8),
    ("avgPrice", DbType::R8),
    ("volume", DbType::I8),
    ("orders", DbType::I4),
];

const PRICE_COLUMNS: &[(&str, DbType)] =
    &[("adjustedPrice", DbType::R8), ("averagePrice", DbType::R8)];

/// Answers for `marketProxy`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The best price of each type for sale, in the station, solar system or region
        "GetStationAsks" => Answer::Result(PyValue::PyDict(vec![])),
        "GetSystemAsks" => Answer::Result(PyValue::PyDict(vec![])),
        "GetRegionBest" => Answer::Result(PyValue::PyDict(vec![])),

        "GetOrders" => Answer::Result(orders()),
        "GetPlexOrders" => Answer::Result(orders()),

        // Older days, and today
        "GetOldPriceHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        "GetNewPriceHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        "GetPlexOldPriceHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        "GetPlexNewPriceHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        "GetHistoryForManyTypeIDs" => Answer::Result(histories(call)),
        "GetPlexHistory" => Answer::Result(PyValue::PyDict(vec![])),

        "GetCharOrders" => Answer::Result(rowset(OWN_ORDER_COLUMNS, vec![])),
        "GetCorporationOrders" => Answer::Result(rowset(OWN_ORDER_COLUMNS, vec![])),
        "GetMarketOrderHistory" => Answer::Result(rowset(OWN_ORDER_COLUMNS, vec![])),
        "CharGetTransactions" => Answer::Result(PyValue::PyList(vec![])),
        "GetCharEscrow" => Answer::Result(no_escrow()),
        _ => Answer::Unhandled,
    }
}

/// What one of a type usually costs, in ISK. It's the base price, since nothing has been sold yet.
/// None for types without one.
pub fn average_price(item_type: &ItemType) -> Option<f64> {
    (item_type.published && item_type.base_price > 0.0).then(|| item_type.unit_price())
}

/// The price of every type that has one, by its ID. The client works out the cost of industry jobs
/// from the adjusted price, and shows the average one. There are thousands, and the client gets
/// them while it loads the station, so they're rows. Objects take it much longer to unpack.
pub fn average_prices(game_data: &StaticData) -> PyValue {
    let mut prices: Vec<(i64, f64)> = game_data
        .types
        .values()
        .filter_map(|item_type| Some((item_type.id, average_price(item_type)?)))
        .collect();

    prices.sort_by_key(|(type_id, _)| *type_id);

    let columns = columns(PRICE_COLUMNS);

    let prices = prices.into_iter().map(|(type_id, price)| {
        let row = PyValue::PyPackedRow {
            columns: columns.clone(),
            virtual_columns: Vec::new(),
            values: vec![PyValue::PyFloat(price), PyValue::PyFloat(price)],
        };

        (PyValue::PyInteger(type_id), row)
    });

    PyValue::PyDict(prices.collect())
}

/// The orders for one type: what's for sale, then what people want to buy.
fn orders() -> PyValue {
    PyValue::PyTuple(vec![empty_table(ORDER_COLUMNS), empty_table(ORDER_COLUMNS)])
}

/// The price history of several types: (types). The client asks for each one left out.
fn histories(call: &Call) -> PyValue {
    let types = argument(&call.args, 0).map_or(&[][..], elements);
    let mut histories = Vec::new();

    for type_id in types {
        let history = PyValue::PyTuple(vec![
            empty_table(HISTORY_COLUMNS),
            empty_table(HISTORY_COLUMNS),
        ]);

        histories.push((type_id.clone(), history));
    }

    PyValue::PyDict(histories)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to, game_data};
    use crate::services::values::{entries, set};

    #[test]
    fn only_published_types_with_a_base_price_have_a_price() {
        let mut game_data = game_data();
        game_data.types.get_mut(&101).unwrap().base_price = 0.0;
        game_data.types.get_mut(&102).unwrap().published = false;

        let row = |price| PyValue::PyPackedRow {
            columns: columns(PRICE_COLUMNS),
            virtual_columns: Vec::new(),
            values: vec![PyValue::PyFloat(price), PyValue::PyFloat(price)],
        };

        let expected = PyValue::PyDict(vec![
            (PyValue::PyInteger(100), row(250.0)),
            (PyValue::PyInteger(103), row(2.0)),
        ]);

        let prices = average_prices(&game_data);
        assert_eq!(prices, expected);
        assert_eq!(wire::decode(&wire::encode(&prices)).unwrap(), prices);
    }

    #[test]
    fn a_price_is_for_one_item_and_not_a_portion() {
        let mut game_data = game_data();
        let rope = game_data.types.get_mut(&101).unwrap();
        rope.base_price = 1000.0;
        rope.portion_size = 100;

        assert_eq!(average_price(rope), Some(10.0));
    }

    #[test]
    fn nothing_is_for_sale() {
        let orders = answer_in_game("marketProxy", "GetOrders");
        let own_orders = answer_in_game("marketProxy", "GetCharOrders");

        assert_eq!(answer_in_game("marketProxy", "GetRegionBest"), "{}");
        assert_eq!(orders.matches("(b\"volRemaining\", 3)").count(), 2);
        assert!(own_orders.contains("b\"lines\": []"));
    }

    #[test]
    fn every_type_has_an_empty_history() {
        let types = set(vec![PyValue::PyInteger(34), PyValue::PyInteger(35)]);

        let call = Call {
            args: PyValue::PyTuple(vec![types]),
            ..call_to("marketProxy", "GetHistoryForManyTypeIDs")
        };

        let Answer::Result(answer) = super::call(&call) else {
            panic!("expected a result");
        };

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);

        let histories = entries(&answer);
        assert_eq!(histories.len(), 2);
        assert_eq!(histories[0].0, PyValue::PyInteger(34));
        assert!(histories[1].1.to_string().contains("historyDate"));
    }

    #[test]
    fn a_history_request_without_types_gets_nothing() {
        let history = answer_in_game("marketProxy", "GetHistoryForManyTypeIDs");

        assert_eq!(history, "{}");
    }
}
