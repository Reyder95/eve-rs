//! Alpha or Omega.

use config::ServerConfig;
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

/// Whether all of the account's characters can train at once, instead of one of them. The client
/// calls it Multiple Character Training.
pub fn can_train_several(caller: &Caller, config: &ServerConfig) -> bool {
    if caller.omega {
        config.skills.mct_enabled_for_omega
    } else {
        config.skills.mct_enabled_for_alpha
    }
}

/// The account's extra training slots: the number of each and when it ends. The first slot is
/// always there and isn't one of them.
pub fn training_slots(caller: &Caller, config: &ServerConfig) -> Vec<(i64, i64)> {
    if can_train_several(caller, config) {
        vec![(2, SUBSCRIPTION_END), (3, SUBSCRIPTION_END)]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{call_to, caller};

    #[test]
    fn the_training_slots_go_by_the_setting_for_the_clone_grade() {
        let alpha = Caller {
            omega: false,
            ..caller()
        };

        let mut config = ServerConfig::default();
        assert_eq!(training_slots(&caller(), &config).len(), 2);
        assert_eq!(training_slots(&alpha, &config), []);

        config.skills.mct_enabled_for_alpha = true;
        config.skills.mct_enabled_for_omega = false;
        assert_eq!(training_slots(&caller(), &config), []);
        assert_eq!(training_slots(&alpha, &config).len(), 2);
    }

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
