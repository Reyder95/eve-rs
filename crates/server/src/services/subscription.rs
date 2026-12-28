//! Alpha or Omega.

use wire::PyValue;

use crate::packet::Call;
use crate::services::{Answer, Caller};

const ALPHA: i64 = 0;
const OMEGA: i64 = 1;

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.method.as_str() {
        "GetCloneGrade" => Answer::Result(clone_grade(caller)),
        _ => Answer::Unhandled,
    }
}

fn clone_grade(caller: &Caller) -> PyValue {
    if caller.omega {
        PyValue::PyInteger(OMEGA)
    } else {
        PyValue::PyInteger(ALPHA)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{call_to, caller};

    #[test]
    fn the_clone_grade_follows_the_account() {
        let call = call_to("subscriptionMgr", "GetCloneGrade");

        let alpha = Caller {
            omega: false,
            ..caller()
        };

        assert_eq!(
            super::call(&call, &caller()),
            Answer::Result(PyValue::PyInteger(1))
        );

        assert_eq!(
            super::call(&call, &alpha),
            Answer::Result(PyValue::PyInteger(0))
        );
    }
}
