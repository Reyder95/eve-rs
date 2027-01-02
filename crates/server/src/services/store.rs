//! The New Eden Store, which has nothing in it.
//!
//! The client takes an empty list for a store that's down, and shows an error. Each list has one
//! blank entry instead, which the client reads but never shows.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text;

/// Answers for `storeManager` and `FastCheckoutService`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client skips an offer without products
        "get_offers" => Answer::Result(PyValue::PyList(vec![PyValue::PyDict(vec![])])),
        // A category without a parent or categories of its own is a tag, and no offer has it
        "get_categories" => Answer::Result(PyValue::PyList(vec![blank_entry()])),
        "get_products" => Answer::Result(PyValue::PyList(vec![blank_entry()])),
        // Whether this is the store for China, an address to buy PLEX at instead of the usual one,
        // and whether to open it in the browser
        "GetTestingConfiguration" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyBool(false),
            PyValue::PyNone,
            PyValue::PyBool(false),
        ])),
        // PLEX for real money
        "GetOffersForUser" => {
            let offers = vec![(text("plex"), PyValue::PyList(vec![]))];
            Answer::Result(PyValue::PyDict(offers))
        }
        _ => Answer::Unhandled,
    }
}

fn blank_entry() -> PyValue {
    PyValue::PyDict(vec![
        (text("id"), PyValue::PyInteger(0)),
        (text("name"), text("")),
        (text("href"), text("")),
        (text("parent"), PyValue::PyNone),
    ])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn the_store_is_open_but_has_nothing() {
        let blank = "[{b\"id\": 0, b\"name\": b\"\", b\"href\": b\"\", b\"parent\": None}]";

        assert_eq!(answer_in_game("storeManager", "get_offers"), "[{}]");
        assert_eq!(answer_in_game("storeManager", "get_categories"), blank);
        assert_eq!(answer_in_game("storeManager", "get_products"), blank);
    }

    #[test]
    fn plex_is_not_for_sale() {
        let configuration = answer_in_game("FastCheckoutService", "GetTestingConfiguration");
        let offers = answer_in_game("FastCheckoutService", "GetOffersForUser");

        assert_eq!(configuration, "(False, None, False)");
        assert_eq!(offers, "{b\"plex\": []}");
    }
}
