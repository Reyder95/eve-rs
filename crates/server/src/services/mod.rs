//! The services the client calls once it's logged in, found by name.

mod machonet;

use wire::PyValue;

use crate::packet::Call;

#[derive(Debug, PartialEq)]
pub enum Answer {
    Result(PyValue),
    /// The server doesn't have this service or method yet.
    Unhandled,
}

pub fn call(call: &Call) -> Answer {
    match call.service.as_str() {
        "machoNet" => machonet::call(call),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_services_are_unhandled() {
        let call = Call {
            service: "config".to_string(),
            method: "GetBlackListedPlanets".to_string(),
            args: PyValue::PyTuple(vec![]),
            kwargs: PyValue::PyDict(vec![]),
        };

        assert_eq!(super::call(&call), Answer::Unhandled);
    }
}
