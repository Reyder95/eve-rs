//! The character's corporation: its members, offices and wars.

use wire::{DbType, PyValue};

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{empty_table, set, text};

const OFFICE_COLUMNS: &[(&str, DbType)] = &[
    ("leaseID", DbType::I8),
    ("stationID", DbType::I8),
    ("rentorID", DbType::I4),
    ("startDate", DbType::FileTime),
    ("rentalPeriod", DbType::I2),
    ("rentalPrice", DbType::Currency),
    ("billID", DbType::I4),
    ("dueDate", DbType::FileTime),
    ("officeID", DbType::I8),
    ("stationTypeID", DbType::I4),
    ("solarsystemID", DbType::I8),
];

/// Answers for `corpRegistry`, `officeManager`, `warRegistry` and `itemLocking`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        // The names of the corporation's members. An NPC corporation doesn't list its members
        // yet
        "GetEveOwners" => Answer::Result(PyValue::PyList(vec![])),
        "GetAggressionSettings" => Answer::Result(aggression_settings()),
        "GetMyCorporationsOffices" => Answer::Result(empty_table(OFFICE_COLUMNS)),
        "GetWars" => Answer::Result(PyValue::PyDict(vec![])),
        // To join other corporations
        "GetMyApplications" => Answer::Result(PyValue::PyDict(vec![])),
        // The items the corporation has locked in a station, by their IDs. The client looks in
        // here before it moves any item, and None stops the move
        "GetItemsByLocation" => Answer::Result(PyValue::PyDict(vec![])),
        "GetLockedItemLocations" => Answer::Result(set(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Whether members can attack each other. These values are the recording's, which is also an NPC
/// corporation.
fn aggression_settings() -> PyValue {
    let fields = vec![
        (text("_enableAfter"), PyValue::PyNone),
        (text("_disableAfter"), PyValue::PyInteger(0)),
    ];

    PyValue::PyObject {
        name: "crimewatch.corp_aggression.settings.AggressionSettings".to_string(),
        args: Box::new(PyValue::PyDict(fields)),
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    // The recording's #114
    #[test]
    fn the_aggression_settings_are_the_recordings() {
        assert_eq!(
            answer_in_game("corpRegistry", "GetAggressionSettings"),
            "crimewatch.corp_aggression.settings.AggressionSettings(\
             {b\"_enableAfter\": None, b\"_disableAfter\": 0})"
        );
    }

    #[test]
    fn no_items_are_locked() {
        let locations = answer_in_game("itemLocking", "GetLockedItemLocations");

        assert_eq!(answer_in_game("itemLocking", "GetItemsByLocation"), "{}");
        assert_eq!(locations, "ObjectEx1((__builtin__.set, ([],)))");
    }

    // The recording's #144
    #[test]
    fn there_are_no_offices_or_wars() {
        let offices = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"leaseID\", 20), \
            (b\"stationID\", 20), (b\"rentorID\", 3), (b\"startDate\", 64), \
            (b\"rentalPeriod\", 2), (b\"rentalPrice\", 6), (b\"billID\", 3), \
            (b\"dueDate\", 64), (b\"officeID\", 20), (b\"stationTypeID\", 3), \
            (b\"solarsystemID\", 20)),)))}))";

        assert_eq!(
            answer_in_game("officeManager", "GetMyCorporationsOffices"),
            offices
        );

        assert_eq!(answer_in_game("warRegistry", "GetWars"), "{}");
    }
}
