//! Login reward campaigns, daily and seasonal. There are none yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    let service = call.service.as_str();
    let method = call.method.as_str();

    match (service, method) {
        ("loginCampaignManager", "get_client_campaign_state") => Answer::Result(PyValue::PyNone),
        ("seasonalLoginCampaignManager", "get_active_campaign") => {
            Answer::Result(no_seasonal_campaign())
        }
        _ => Answer::Unhandled,
    }
}

/// The campaign, when it ends, the hour it turns over, and the days left, all None.
fn no_seasonal_campaign() -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyNone,
        PyValue::PyNone,
        PyValue::PyNone,
        PyValue::PyNone,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn there_is_no_daily_campaign() {
        let call = call_to("loginCampaignManager", "get_client_campaign_state");

        assert_eq!(super::call(&call), Answer::Result(PyValue::PyNone));
    }

    #[test]
    fn there_is_no_seasonal_campaign() {
        let call = call_to("seasonalLoginCampaignManager", "get_active_campaign");

        let expected = PyValue::PyTuple(vec![PyValue::PyNone; 4]);

        assert_eq!(super::call(&call), Answer::Result(expected));
    }

    #[test]
    fn each_method_belongs_to_its_own_service() {
        let call = call_to("loginCampaignManager", "get_active_campaign");

        assert_eq!(super::call(&call), Answer::Unhandled);
    }
}
