//! HyperNet, where players raffle items off.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "AmIBanned" => Answer::Result(PyValue::PyBool(false)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn nobody_is_banned() {
        let call = call_to("raffleProxy", "AmIBanned");

        assert_eq!(super::call(&call), Answer::Result(PyValue::PyBool(false)));
    }
}
