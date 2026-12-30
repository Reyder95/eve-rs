//! What changes about the map while the server runs.

use wire::DbType;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::empty_table;

const MODIFIED_SYSTEM_COLUMNS: &[(&str, DbType)] = &[
    ("solarSystemID", DbType::I4),
    ("security", DbType::R8),
    ("modifiedSecurity", DbType::R8),
];

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // Solar systems whose security isn't their usual one. Nothing changes it yet
        "GetSecurityModifiedSystems" => Answer::Result(empty_table(MODIFIED_SYSTEM_COLUMNS)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;

    #[test]
    fn no_solar_systems_have_changed_security() {
        let call = call_to("map", "GetSecurityModifiedSystems");

        let answer = match super::call(&call) {
            Answer::Result(answer) => answer,
            other => panic!("expected a table, got {other:?}"),
        };

        // The recording's #53
        let recorded = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
                        {b\"header\": ObjectEx1((blue.DBRowDescriptor, \
                        (((b\"solarSystemID\", 3), (b\"security\", 5), \
                        (b\"modifiedSecurity\", 5)),)))}))";

        assert_eq!(answer.to_string(), recorded);
        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
    }
}
