//! What a corporation is like, for its Show Info window. The client has the names, descriptions
//! and headquarters of NPC corporations itself.

use static_data::Corporation;
use wire::PyValue;

use crate::client::Server;
use crate::packet::Call;
use crate::services::character_details::integer_or_none;
use crate::services::values::{integer_at, key_val, text};
use crate::services::{Answer, Caller};

/// The owner named "EVE System". The client can't show a corporation without a CEO and a founder.
const EVE_SYSTEM: i64 = 1;

/// Names the corporation gave its hangars and wallets, then the parts of its logo. None is the
/// usual name. NPC corporations have a picture for a logo.
const UNSET_FIELDS: &[&str] = &[
    "division1",
    "division2",
    "division3",
    "division4",
    "division5",
    "division6",
    "division7",
    "walletDivision1",
    "walletDivision2",
    "walletDivision3",
    "walletDivision4",
    "walletDivision5",
    "walletDivision6",
    "walletDivision7",
    "shape1",
    "shape2",
    "shape3",
    "color1",
    "color2",
    "color3",
    "typeface",
];

/// The answer to `GetPublicInfo`.
pub fn public_info(call: &Call, server: &Server) -> Answer {
    match asked_about(call, server) {
        Some(corporation) => Answer::Result(key_val(fields(corporation))),
        None => Answer::Unhandled,
    }
}

/// The answer to `GetCorporations`, which is about one corporation despite its name.
pub fn corporation_row(call: &Call, server: &Server) -> Answer {
    match asked_about(call, server) {
        Some(corporation) => Answer::Result(row(fields(corporation))),
        None => Answer::Unhandled,
    }
}

/// The same for the character's own corporation.
pub fn own_corporation_row(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    match server.game_data.corporations.get(&character.corporation_id) {
        Some(corporation) => Answer::Result(row(fields(corporation))),
        None => Answer::Unhandled,
    }
}

/// The solar systems where the corporation has stations.
pub fn station_systems(call: &Call, server: &Server) -> Answer {
    let corporation_id = match integer_at(&call.args, 0) {
        Some(corporation_id) => corporation_id,
        None => return Answer::Unhandled,
    };

    let mut system_ids = Vec::new();

    for station in server.game_data.stations.values() {
        if station.owner_id == corporation_id {
            system_ids.push(station.solar_system_id);
        }
    }

    system_ids.sort();
    system_ids.dedup();

    let mut systems = Vec::new();

    for id in system_ids {
        systems.push(key_val(vec![("solarSystemID", PyValue::PyInteger(id))]));
    }

    Answer::Result(PyValue::PyList(systems))
}

fn asked_about<'a>(call: &Call, server: &'a Server) -> Option<&'a Corporation> {
    match integer_at(&call.args, 0) {
        Some(corporation_id) => server.game_data.corporations.get(&corporation_id),
        None => None,
    }
}

fn fields(corporation: &Corporation) -> Vec<(&'static str, PyValue)> {
    let name = PyValue::PyUnicodeString(corporation.name.clone());
    let ticker = PyValue::PyUnicodeString(corporation.ticker.clone());
    let ceo_id = corporation.ceo_id.unwrap_or(EVE_SYSTEM);

    let mut fields = vec![
        ("corporationID", PyValue::PyInteger(corporation.id)),
        ("corporationName", name),
        ("ticker", ticker.clone()),
        ("tickerName", ticker),
        ("ceoID", PyValue::PyInteger(ceo_id)),
        ("creatorID", PyValue::PyInteger(EVE_SYSTEM)),
        ("allianceID", PyValue::PyNone),
        ("factionID", integer_or_none(corporation.faction_id)),
        ("warFactionID", PyValue::PyNone),
        ("description", text("")),
        ("url", text("")),
        ("stationID", integer_or_none(corporation.headquarters_id)),
        ("deleted", PyValue::PyInteger(i64::from(corporation.closed))),
        ("taxRate", PyValue::PyFloat(corporation.tax_rate)),
        ("loyaltyPointTaxRate", PyValue::PyFloat(0.0)),
        ("friendlyFire", PyValue::PyInteger(0)),
        ("memberCount", PyValue::PyInteger(0)),
        // No limit
        ("memberLimit", PyValue::PyInteger(-1)),
        ("shares", PyValue::PyInteger(corporation.shares)),
        // Whether other corporations can declare war on it, and whether players can ask to join
        ("allowWar", PyValue::PyInteger(0)),
        ("applicationsEnabled", PyValue::PyInteger(0)),
        ("isRecruiting", PyValue::PyInteger(0)),
        ("allowedMemberRaceIDs", PyValue::PyNone),
    ];

    for name in UNSET_FIELDS {
        fields.push((name, PyValue::PyNone));
    }

    fields
}

/// One row of an older table on its own: the column names, then the values.
fn row(fields: Vec<(&str, PyValue)>) -> PyValue {
    let mut names = Vec::new();
    let mut values = Vec::new();

    for (name, value) in fields {
        names.push(text(name));
        values.push(value);
    }

    let class = PyValue::PyToken("carbon.common.script.sys.row.Row".to_string());
    let contents = PyValue::PyTuple(vec![PyValue::PyList(names), PyValue::PyList(values)]);

    PyValue::PyObjectEx {
        is_ex2: true,
        header: Box::new(PyValue::PyTuple(vec![
            PyValue::PyTuple(vec![class]),
            contents,
        ])),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    fn ask_about(service: &str, method: &str, corporation_id: i64) -> Answer {
        let (server, caller) = bob_in_game();
        let mut call = call_to(service, method);
        call.args = PyValue::PyTuple(vec![PyValue::PyInteger(corporation_id)]);

        services::call(&call, &caller, &server)
    }

    fn result(answer: Answer) -> String {
        match answer {
            Answer::Result(answer) => {
                assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
                answer.to_string()
            }
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn a_corporation_has_public_info() {
        let info = result(ask_about("corpmgr", "GetPublicInfo", 5));

        let start = "util.KeyVal({b\"corporationID\": 5, b\"corporationName\": \"Boat Club\", \
            b\"ticker\": \"BOAT\", b\"tickerName\": \"BOAT\", b\"ceoID\": 1, b\"creatorID\": 1, ";

        assert!(info.starts_with(start), "{info}");
        assert!(info.contains("b\"taxRate\": 0.25"), "{info}");
        assert!(info.contains("b\"shares\": 1000"), "{info}");
    }

    #[test]
    fn a_row_has_a_value_for_each_column() {
        let row = result(ask_about("corpmgr", "GetCorporations", 5));
        let start = "ObjectEx2(((carbon.common.script.sys.row.Row,), \
            ([b\"corporationID\", b\"corporationName\", ";

        assert!(row.starts_with(start), "{row}");
        assert!(row.contains("[5, \"Boat Club\", \"BOAT\", "), "{row}");
        assert_eq!(answer_in_game("corpRegistry", "GetCorporation"), row);
    }

    #[test]
    fn unknown_corporations_are_unhandled() {
        let info = ask_about("corpmgr", "GetPublicInfo", 6);
        let row = ask_about("corpmgr", "GetCorporations", 6);

        assert_eq!(info, Answer::Unhandled);
        assert_eq!(row, Answer::Unhandled);
    }

    #[test]
    fn a_corporation_has_stations_in_solar_systems() {
        let method = "GetStationSolarSystemsByOwner";
        let systems = "[util.KeyVal({b\"solarSystemID\": 200})]";

        assert_eq!(result(ask_about("config", method, 5)), systems);
        assert_eq!(result(ask_about("config", method, 6)), "[]");
    }
}
