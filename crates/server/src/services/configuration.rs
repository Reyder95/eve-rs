//! The `config` service: lists of game data the client keeps for the whole session.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::set;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // Planets the client won't offer for planetary production. None until static data
        "GetBlackListedPlanets" => Answer::Result(set(vec![])),
        "GetOldStationData" => Answer::Result(PyValue::PyList(vec![])),
        // Prices by item type. The client shows no estimate for a type that isn't here, and
        // there are none until static data brings each type's base price
        "GetAverageMarketPrices" => Answer::Result(PyValue::PyDict(vec![])),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    fn config_call(method: &str) -> Answer {
        super::call(&call_to("config", method))
    }

    #[test]
    fn no_planets_are_blacklisted() {
        assert_eq!(
            config_call("GetBlackListedPlanets"),
            Answer::Result(set(vec![]))
        );
    }

    #[test]
    fn there_is_no_old_station_data() {
        let expected = Answer::Result(PyValue::PyList(vec![]));

        assert_eq!(config_call("GetOldStationData"), expected);
    }

    #[test]
    fn there_are_no_market_prices() {
        let expected = Answer::Result(PyValue::PyDict(vec![]));

        assert_eq!(config_call("GetAverageMarketPrices"), expected);
    }
}
