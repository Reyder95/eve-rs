//! What the map can color its solar systems by, such as the number of stations or recent kills.
//! Only the stations are real so far. The rest is empty until something happens in space.

use std::collections::BTreeMap;

use static_data::StaticData;
use wire::PyValue;

use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::{rowset, text};

/// Jumps or kills. What the values mean depends on which was asked for.
const HISTORY_COLUMNS: &[&str] = &["solarSystemID", "value1", "value2", "value3"];

const VISIT_COLUMNS: &[&str] = &["lastDateTime", "solarSystemID", "visits"];

const JOB_COLUMNS: &[&str] = &["solarSystemID", "noOfJobs"];

const MEMBER_COLUMNS: &[&str] = &["characterID", "locationID"];

const STANDING_COLUMNS: &[&str] = &["fromID", "rank"];

const WEATHER_COLUMNS: &[&str] = &["locationID", "sceneType"];

/// Answers for `dungeonInstanceCacheMgr`, `dynamicResourceCacheMgr`, `fwVictoryPointMgr`,
/// `insurgencySolarsystem`, `solarsystemInterferenceMgr`, `devIndexManager`, `planetMgr` and
/// `taleMgr`, and the parts of `map`, `structureDirectory` and `fwWarzoneSolarsystem` that the
/// map's filters use.
pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetStationCount" => Answer::Result(station_count(&server.game_data)),
        "GetHistory" => Answer::Result(rowset(HISTORY_COLUMNS, vec![])),
        "GetSolarSystemVisits" => Answer::Result(rowset(VISIT_COLUMNS, vec![])),
        "GetIndustryJobsOverLast24Hours" => Answer::Result(rowset(JOB_COLUMNS, vec![])),
        "GetIndustryCostModifier" => Answer::Result(PyValue::PyDict(vec![])),
        // Where the corporation's members are
        "GetMyExtraMapInfo" => Answer::Result(rowset(MEMBER_COLUMNS, vec![])),
        // The standings that decide which agents the character can use
        "GetMyExtraMapInfoAgents" => Answer::Result(rowset(STANDING_COLUMNS, vec![])),
        "GetAllRoamingWeatherSystems" => Answer::Result(rowset(WEATHER_COLUMNS, vec![])),

        // None is no complexes
        "GetDeadspaceComplexMap" => Answer::Result(PyValue::PyNone),
        "GetDeadspaceAgentsMap" => Answer::Result(PyValue::PyNone),

        // How the Triglavian invasion ended in each solar system
        "GetTriglavianMinorVictorySystems" => Answer::Result(PyValue::PyList(vec![])),
        "GetEdencomMinorVictorySystems" => Answer::Result(PyValue::PyList(vec![])),
        "GetEdencomFortressSystems" => Answer::Result(PyValue::PyList(vec![])),

        // Fleet beacons by solar system, then the solar systems with a beacon structure
        "GetBeaconCount" => Answer::Result(PyValue::PyDict(vec![])),
        "GetSolarSystemsWithBeacons" => Answer::Result(PyValue::PyList(vec![])),
        "GetJumpBridgesWithMyAccess" => Answer::Result(no_jump_bridges()),

        // Factional Warfare: who holds the solar systems in each warzone, and how contested they
        // are. The map can't load without the first one
        "GetAllWarzonesOccupationStates" => Answer::Result(PyValue::PyDict(vec![])),
        "GetAllWarzonesOccupationStatesUncached" => Answer::Result(PyValue::PyDict(vec![])),
        "GetAllVictoryPointStates" => Answer::Result(PyValue::PyDict(vec![])),

        // Pirate insurgencies happening now
        "GetAllVisibleCampaigns" => Answer::Result(PyValue::PyList(vec![])),
        "GetAllInterferenceBands" => Answer::Result(PyValue::PyDict(vec![])),

        // Solar systems held by alliances: how developed they are, and which changed hands
        "GetAllDevelopmentIndices" => Answer::Result(PyValue::PyList(vec![])),
        "GetRecentSovActivity" => Answer::Result(PyValue::PyList(vec![])),

        // The character's planetary colonies
        "GetPlanetsForChar" => Answer::Result(PyValue::PyList(vec![])),
        // What the colonies launched into space
        "GetMyLaunchesDetails" => Answer::Result(PyValue::PyList(vec![])),

        // Events, such as convoys
        "get_active_tales_by_template" => Answer::Result(PyValue::PyList(vec![])),
        "GetGlobalWorldEventTales" => Answer::Result(PyValue::PyList(vec![])),

        "GetDBSMapData" => Answer::Result(PyValue::PyDict(vec![])),
        "GetDynamicResourceSettings" => Answer::Result(bounty_settings()),

        // The sites in each solar system. The Agency window lists them too
        "GetSignatureInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetCombatAnomalyInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetCombatAnomaliesCount" => Answer::Result(PyValue::PyDict(vec![])),
        "GetOreAnomalyInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetOreAnomaliesCount" => Answer::Result(PyValue::PyDict(vec![])),
        "GetIceBeltInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetIceBeltsCount" => Answer::Result(PyValue::PyDict(vec![])),
        "GetBulwarkMiningSiteCounts" => Answer::Result(PyValue::PyDict(vec![])),
        "GetFactionWarfareInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetHomefrontSiteInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetPirateInsurgencyInstances" => Answer::Result(PyValue::PyDict(vec![])),
        "GetTriglavianSiteInstances" => Answer::Result(PyValue::PyDict(vec![])),
        _ => Answer::Unhandled,
    }
}

/// Each solar system that has stations, with how many.
fn station_count(game_data: &StaticData) -> PyValue {
    let mut counts = BTreeMap::new();

    for station in game_data.stations.values() {
        *counts.entry(station.solar_system_id).or_insert(0) += 1;
    }

    let mut systems = Vec::new();

    for (system_id, count) in counts {
        systems.push(PyValue::PyTuple(vec![
            PyValue::PyInteger(system_id),
            PyValue::PyInteger(count),
        ]));
    }

    PyValue::PyList(systems)
}

/// The pairs of structures that make a bridge, then the structures the character can use, then
/// the ones they can't. The map can't load without it.
fn no_jump_bridges() -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyList(vec![]),
        PyValue::PyList(vec![]),
        PyValue::PyList(vec![]),
    ])
}

/// The least and most of the usual bounties a solar system can pay, and what it settles at. 1 is
/// all of it.
fn bounty_settings() -> PyValue {
    PyValue::PyDict(vec![
        (text("minOutput"), PyValue::PyFloat(1.0)),
        (text("maxOutput"), PyValue::PyFloat(2.0)),
        (text("equilibriumValue"), PyValue::PyFloat(1.5)),
    ])
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn stations_are_counted_by_solar_system() {
        assert_eq!(answer_in_game("map", "GetStationCount"), "[(200, 1)]");
    }

    #[test]
    fn there_are_no_jump_bridges() {
        let bridges = answer_in_game("structureDirectory", "GetJumpBridgesWithMyAccess");

        assert_eq!(bridges, "([], [], [])");
    }

    #[test]
    fn nothing_has_happened_in_space() {
        let history = "eve.common.script.sys.rowset.Rowset({b\"header\": [b\"solarSystemID\", \
            b\"value1\", b\"value2\", b\"value3\"], b\"RowClass\": util.Row, b\"lines\": []})";

        let sites = answer_in_game("dungeonInstanceCacheMgr", "GetPirateInsurgencyInstances");
        let settings = answer_in_game("dynamicResourceCacheMgr", "GetDynamicResourceSettings");

        assert_eq!(answer_in_game("map", "GetHistory"), history);
        assert_eq!(answer_in_game("planetMgr", "GetMyLaunchesDetails"), "[]");
        assert_eq!(answer_in_game("taleMgr", "GetGlobalWorldEventTales"), "[]");

        let warzones = answer_in_game("fwWarzoneSolarsystem", "GetAllWarzonesOccupationStates");
        let insurgencies = answer_in_game("insurgencySolarsystem", "GetAllVisibleCampaigns");

        assert_eq!(warzones, "{}");
        assert_eq!(insurgencies, "[]");
        assert_eq!(sites, "{}");
        assert!(settings.contains("b\"maxOutput\": 2.0"), "{settings}");
    }
}
