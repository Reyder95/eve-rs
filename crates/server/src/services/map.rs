//! The map: the stations in it, and what changes about it while the server runs.

use static_data::{StaticData, Station};
use wire::{DbType, PyValue};

use crate::client::Server;
use crate::packet::Call;
use crate::services::character_details::{find_location, integer_or_none};
use crate::services::map_filters;
use crate::services::values::{
    empty_indexed_table, empty_table, integer_at, key_val, rowset, text,
};
use crate::services::{Answer, Caller};

const STATION_COLUMNS: &[&str] = &[
    "stationID",
    "solarSystemID",
    "operationID",
    "stationTypeID",
    "ownerID",
    "serviceMask",
    "constellationID",
    "regionID",
];

/// Which services a station has, one bit each. This is the recording's number, and every
/// station has the same one for now.
const STATION_SERVICES: i64 = 0x0011_7210;

const MODIFIED_SYSTEM_COLUMNS: &[(&str, DbType)] = &[
    ("solarSystemID", DbType::I4),
    ("security", DbType::R8),
    ("modifiedSecurity", DbType::R8),
];

/// Answers for `map`, `securityMgr`, `structureDirectory`, `dynamicBountyMgr`,
/// `fwWarzoneSolarsystem` and `RWManager`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetStationInfo" => Answer::Result(stations(&server.game_data)),
        // Solar systems whose security isn't their usual one. Nothing changes it yet
        "GetSecurityModifiedSystems" => Answer::Result(empty_table(MODIFIED_SYSTEM_COLUMNS)),
        "get_modified_systems" => {
            let table = empty_indexed_table(MODIFIED_SYSTEM_COLUMNS, "solarSystemID");
            Answer::Result(table)
        }
        // Structures are built by players, and there aren't any
        "GetMyDockableStructures" => Answer::Result(PyValue::PyList(vec![])),
        "GetMyCharacterStructures" => Answer::Result(PyValue::PyDict(vec![])),
        "GetMyCorporationStructures" => Answer::Result(PyValue::PyDict(vec![])),
        // The ones in a solar system. The client can't list what's in the system without it
        "GetStructureMapData" => Answer::Result(PyValue::PyList(vec![])),
        "GetStructureInfo" => Answer::Result(PyValue::PyNone),
        // Whether the solar system has Resource Wars sites
        "solarsystem_contains_rw_instances" => Answer::Result(PyValue::PyBool(false)),
        // How much of the usual bounties NPCs pay in the solar system, and whether that changes.
        // 1 is all of it
        "GetOutputForClientSolarSystem" => Answer::Result(PyValue::PyTuple(vec![
            PyValue::PyFloat(1.0),
            PyValue::PyBool(false),
        ])),
        "GetLocalOccupationState" => occupation(caller, server),
        // The incursions happening now. The Agency window can't open without it
        "GetIncursionGlobalReport" => Answer::Result(PyValue::PyList(vec![])),
        _ => map_filters::call(call, server),
    }
}

/// Every station in the game. The hangar can't load without it.
fn stations(game_data: &StaticData) -> PyValue {
    let mut ids = Vec::new();

    for id in game_data.stations.keys() {
        ids.push(*id);
    }

    ids.sort();

    let mut rows = Vec::new();

    for id in ids {
        rows.push(station_values(&game_data.stations[&id], game_data));
    }

    rowset(STATION_COLUMNS, rows)
}

/// One station: (station). None if it doesn't exist.
pub fn station(call: &Call, game_data: &StaticData) -> Answer {
    let Some(id) = integer_at(&call.args, 0) else {
        return Answer::Unhandled;
    };

    let Some(station) = game_data.stations.get(&id) else {
        return Answer::Result(PyValue::PyNone);
    };

    let values = station_values(station, game_data);
    let mut fields: Vec<_> = STATION_COLUMNS.iter().copied().zip(values).collect();

    fields.push(("stationName", text(&station.name)));
    Answer::Result(key_val(fields))
}

/// A value for each of the station columns.
fn station_values(station: &Station, game_data: &StaticData) -> Vec<PyValue> {
    let location = find_location(station.id, game_data);

    vec![
        PyValue::PyInteger(station.id),
        PyValue::PyInteger(station.solar_system_id),
        PyValue::PyInteger(station.operation_id),
        PyValue::PyInteger(station.type_id),
        PyValue::PyInteger(station.owner_id),
        PyValue::PyInteger(STATION_SERVICES),
        integer_or_none(location.constellation_id),
        integer_or_none(location.region_id),
    ]
}

/// The solar system the character is in, and who holds it in Factional Warfare. Nobody does yet.
fn occupation(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let location = find_location(character.station_id, &server.game_data);
    let system_id = integer_or_none(location.solar_system_id);

    Answer::Result(PyValue::PyTuple(vec![system_id, PyValue::PyNone]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to, game_data};

    #[test]
    fn one_station_has_its_place_and_name() {
        let ask = |args| {
            let call = Call {
                args: PyValue::PyTuple(args),
                ..call_to("stationSvc", "GetStation")
            };

            station(&call, &game_data())
        };

        let Answer::Result(found) = ask(vec![PyValue::PyInteger(2000)]) else {
            panic!("expected a result");
        };

        let found = found.to_string();
        assert!(found.starts_with("util.KeyVal({b\"stationID\": 2000, b\"solarSystemID\": 200, "));
        assert!(found.contains("b\"regionID\": 1, b\"stationName\": "));

        let missing = ask(vec![PyValue::PyInteger(1)]);
        assert_eq!(missing, Answer::Result(PyValue::PyNone));
        assert_eq!(ask(vec![]), Answer::Unhandled);
    }

    // Shaped like the recording's #213
    #[test]
    fn a_station_has_its_place_on_the_map() {
        let expected = "eve.common.script.sys.rowset.Rowset({b\"header\": [b\"stationID\", \
            b\"solarSystemID\", b\"operationID\", b\"stationTypeID\", b\"ownerID\", \
            b\"serviceMask\", b\"constellationID\", b\"regionID\"], b\"RowClass\": util.Row, \
            b\"lines\": [[2000, 200, 6, 100, 5, 1143312, 20, 1]]})";

        assert_eq!(answer_in_game("map", "GetStationInfo"), expected);
    }

    // The recording's #123
    #[test]
    fn the_indexed_table_names_its_key_column() {
        let expected = "ObjectEx2(((carbon.common.script.sys.crowset.CIndexedRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"solarSystemID\", 3), \
            (b\"security\", 5), (b\"modifiedSecurity\", 5)),))), \
            b\"columnName\": b\"solarSystemID\"}))";

        assert_eq!(
            answer_in_game("securityMgr", "get_modified_systems"),
            expected
        );
    }

    #[test]
    fn nobody_holds_the_solar_system() {
        let occupation = answer_in_game("fwWarzoneSolarsystem", "GetLocalOccupationState");
        let structures = answer_in_game("structureDirectory", "GetMyDockableStructures");

        assert_eq!(occupation, "(200, None)");
        assert_eq!(structures, "[]");
    }

    #[test]
    fn there_are_no_incursions_or_resource_wars() {
        let sites = answer_in_game("RWManager", "solarsystem_contains_rw_instances");

        assert_eq!(answer_in_game("map", "GetIncursionGlobalReport"), "[]");
        assert_eq!(sites, "False");
    }

    #[test]
    fn there_are_no_structures() {
        let in_system = answer_in_game("structureDirectory", "GetStructureMapData");
        assert_eq!(in_system, "[]");

        for method in ["GetMyCharacterStructures", "GetMyCorporationStructures"] {
            assert_eq!(answer_in_game("structureDirectory", method), "{}");
        }
    }

    #[test]
    fn no_solar_systems_have_changed_security() {
        let answer = answer_in_game("map", "GetSecurityModifiedSystems");

        // The recording's #53
        let recorded = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
                        {b\"header\": ObjectEx1((blue.DBRowDescriptor, \
                        (((b\"solarSystemID\", 3), (b\"security\", 5), \
                        (b\"modifiedSecurity\", 5)),)))}))";

        assert_eq!(answer, recorded);
    }
}
