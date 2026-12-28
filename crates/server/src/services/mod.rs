//! The services the client calls once it's logged in, found by name.

mod alert;
mod campaigns;
mod char_unbound;
mod configuration;
mod invbroker;
mod machonet;
mod raffle;
mod subscription;
mod tutorial;
mod values;

use wire::PyValue;

use crate::packet::Call;

#[derive(Debug, PartialEq)]
pub enum Answer {
    Result(PyValue),
    /// The server doesn't have this service or method yet.
    Unhandled,
}

/// The account a call comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Caller {
    pub account_name: String,
    /// When the account was made, in EVE time.
    pub created: i64,
    /// Omega, or Alpha with its limits.
    pub omega: bool,
}

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.service.as_str() {
        "machoNet" => machonet::call(call),
        "charUnboundMgr" => char_unbound::call(call, caller),
        "config" => configuration::call(call),
        "invbroker" => invbroker::call(call),
        "alert" => alert::call(call),
        "raffleProxy" => raffle::call(call),
        "subscriptionMgr" => subscription::call(call, caller),
        "loginCampaignManager" => campaigns::call(call),
        "seasonalLoginCampaignManager" => campaigns::call(call),
        "air_npe" => tutorial::call(call),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn caller() -> Caller {
        Caller {
            account_name: "Scarlet".to_string(),
            created: 134_400_000_000_000_000,
            omega: true,
        }
    }

    pub fn call_to(service: &str, method: &str) -> Call {
        Call {
            service: service.to_string(),
            method: method.to_string(),
            args: PyValue::PyTuple(vec![]),
            kwargs: PyValue::PyDict(vec![]),
        }
    }

    #[test]
    fn unknown_services_are_unhandled() {
        let call = call_to("jumpTimers", "GetTimers");

        assert_eq!(super::call(&call, &caller()), Answer::Unhandled);
    }

    #[test]
    fn calls_find_their_service() {
        let call = call_to("charUnboundMgr", "GetCharacterSelectionData");

        assert_ne!(super::call(&call, &caller()), Answer::Unhandled);
    }
}
