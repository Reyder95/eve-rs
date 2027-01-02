//! Project Discovery, the science minigame. The server doesn't have it yet.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The client asks again and again until the answer isn't None
        "is_enabled" => Answer::Result(PyValue::PyBool(false)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn project_discovery_is_off() {
        let call = call_to("ProjectDiscovery", "is_enabled");

        assert_eq!(super::call(&call), Answer::Result(PyValue::PyBool(false)));
    }
}
