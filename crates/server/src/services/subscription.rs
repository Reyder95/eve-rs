//! Alpha or Omega.

use wire::PyValue;

use crate::packet::Call;
use crate::services::{Answer, Caller};

const ALPHA: i64 = 0;
const OMEGA: i64 = 1;

/// 2100-01-01 on EVE's clock: an Omega account is subscribed for good.
const SUBSCRIPTION_END: i64 = 157_469_184_000_000_000;

pub fn call(call: &Call, caller: &Caller) -> Answer {
    match call.method.as_str() {
        "GetSubscriptionTime" => Answer::Result(subscription_end(caller)),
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

/// An Alpha account has no subscription, which the client reads None as.
pub fn subscription_end(caller: &Caller) -> PyValue {
    if caller.omega {
        PyValue::PyInteger(SUBSCRIPTION_END)
    } else {
        PyValue::PyNone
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

        let call = call_to("subscriptionMgr", "GetSubscriptionTime");

        assert_eq!(
            super::call(&call, &caller()),
            Answer::Result(PyValue::PyInteger(157_469_184_000_000_000))
        );

        assert_eq!(super::call(&call, &alpha), Answer::Result(PyValue::PyNone));
    }
}
