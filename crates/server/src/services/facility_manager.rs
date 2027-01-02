//! The `facilityManager` service, for the places where industry jobs can run. Every station is one.

use static_data::{StaticData, Station};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::client::Server;
use crate::items::{self, HANGAR_FLAG};
use crate::packet::Call;
use crate::services::character_details::find_location;
use crate::services::inventory::containers::is_container;
use crate::services::inventory::couldnt_load;
use crate::services::values::{argument, elements, instance, integer_at, key_val, text};
use crate::services::{Answer, Caller};

/// The client's numbers for the jobs a station can run: manufacturing, time research, material
/// research, copying and invention.
const ACTIVITIES: [i64; 5] = [1, 3, 4, 5, 8];

/// The share of a job's value that NPC stations take.
const STATION_TAX: f64 = 0.0025;

/// How much of a job's value it costs in a solar system without much industry. Without a number,
/// the client charges the whole value.
const SYSTEM_COST: f64 = 0.0014;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetFacilities" => in_region(caller, server),
        "GetFacilitiesByID" => by_id(call, server),
        "GetFacility" => one(call, server),
        "GetFacilityLocations" => locations(call, caller, server),
        "GetMaxActivityModifiers" => Answer::Result(activity_modifiers()),
        _ => Answer::Unhandled,
    }
}

/// The stations in the character's region.
fn in_region(caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    let game_data = &server.game_data;
    let region_id = find_location(character.station_id, game_data).region_id;

    let mut stations: Vec<&Station> = game_data
        .stations
        .values()
        .filter(|station| find_location(station.id, game_data).region_id == region_id)
        .collect();

    stations.sort_by_key(|station| station.id);

    let facilities = stations.into_iter().map(facility).collect();
    Answer::Result(PyValue::PyList(facilities))
}

/// These stations, without the ones that don't exist: (stations).
fn by_id(call: &Call, server: &Server) -> Answer {
    let Some(ids) = argument(&call.args, 0) else {
        return Answer::Unhandled;
    };

    let facilities = elements(ids)
        .iter()
        .filter_map(|id| find(id, &server.game_data))
        .map(facility)
        .collect();

    Answer::Result(PyValue::PyList(facilities))
}

/// One station: (station).
fn one(call: &Call, server: &Server) -> Answer {
    let station = argument(&call.args, 0).and_then(|id| find(id, &server.game_data));

    match station {
        Some(station) => Answer::Result(facility(station)),
        None => Answer::Refused("This facility doesn't exist.".to_string()),
    }
}

fn find<'a>(id: &PyValue, game_data: &'a StaticData) -> Option<&'a Station> {
    match id {
        PyValue::PyInteger(id) => game_data.stations.get(id),
        _ => None,
    }
}

fn facility(station: &Station) -> PyValue {
    let costs = ACTIVITIES.map(|id| (PyValue::PyInteger(id), PyValue::PyFloat(SYSTEM_COST)));

    let modifiers = PyValue::PyDict(vec![
        (text("faction"), PyValue::PyFloat(1.0)),
        (text("system"), PyValue::PyDict(costs.to_vec())),
    ]);

    // What the station changes about the time, the materials and the cost, then the only
    // categories, groups and types it can make. Without any, it can make everything
    let unchanged = PyValue::PyTuple(vec![PyValue::PyList(vec![]); 6]);
    let activities = ACTIVITIES.map(|id| (PyValue::PyInteger(id), unchanged.clone()));

    key_val(vec![
        ("facilityID", PyValue::PyInteger(station.id)),
        ("typeID", PyValue::PyInteger(station.type_id)),
        ("ownerID", PyValue::PyInteger(station.owner_id)),
        ("tax", PyValue::PyFloat(STATION_TAX)),
        ("solarSystemID", PyValue::PyInteger(station.solar_system_id)),
        ("online", PyValue::PyBool(true)),
        // Only structures have these two
        ("serviceAccess", PyValue::PyDict(vec![])),
        ("rigModifiers", PyValue::PyDict(vec![])),
        ("sccTaxModifier", PyValue::PyFloat(1.0)),
        ("globalModifiers", modifiers),
        ("activities", PyValue::PyDict(activities.to_vec())),
    ])
}

/// Where a job in a station can take its materials from and put its product: (station, owner). That's
/// the character's hangar and the containers in it.
fn locations(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(station_id), Some(owner_id)) = (
        &caller.character,
        integer_at(&call.args, 0),
        integer_at(&call.args, 1),
    ) else {
        return Answer::Unhandled;
    };

    let station = server.game_data.stations.get(&station_id);

    let Some(station) = station.filter(|_| owner_id == character.id) else {
        return Answer::Result(PyValue::PyList(vec![]));
    };

    let items = match items::in_location(&server.lock_database(), station.id, character.id) {
        Ok(items) => items,
        Err(error) => return couldnt_load(station.id, error),
    };

    let mut locations = vec![location(station.id, station.type_id, station, character)];

    for item in items {
        let item_type = server.game_data.types.get(&item.type_id);

        if item.assembled && item_type.is_some_and(is_container) {
            locations.push(location(item.id, item.type_id, station, character));
        }
    }

    Answer::Result(PyValue::PyList(locations))
}

/// The hangar of the station, or a container in it.
fn location(id: i64, type_id: i64, station: &Station, character: &Character) -> PyValue {
    let fields = vec![
        (text("itemID"), PyValue::PyInteger(id)),
        (text("typeID"), PyValue::PyInteger(type_id)),
        (text("ownerID"), PyValue::PyInteger(character.id)),
        (text("flagID"), PyValue::PyInteger(HANGAR_FLAG)),
        (
            text("solarSystemID"),
            PyValue::PyInteger(station.solar_system_id),
        ),
        (text("canView"), PyValue::PyBool(true)),
        (text("canTake"), PyValue::PyBool(true)),
    ];

    instance("industry.Location", vec![], fields)
}

/// The highest cost of each kind of job in any solar system, which the client compares the others
/// to. It fails if there are none.
fn activity_modifiers() -> PyValue {
    let highest = ACTIVITIES.map(|id| (PyValue::PyInteger(id), PyValue::PyFloat(1.0)));
    PyValue::PyDict(highest.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::inventory::containers::tests::bob_with_crate;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    fn ask(method: &str, args: Vec<PyValue>) -> Answer {
        let (server, caller) = bob_in_game();

        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("facilityManager", method)
        };

        super::call(&call, &caller, &server)
    }

    #[test]
    fn stations_in_the_region_are_facilities() {
        let facilities = answer_in_game("facilityManager", "GetFacilities");

        assert!(facilities.contains("b\"facilityID\": 2000, b\"typeID\": 100"));
        assert!(facilities.contains("b\"solarSystemID\": 200"));
        assert!(facilities.contains("8: ([], [], [], [], [], [])"));
    }

    #[test]
    fn stations_in_other_regions_are_left_out() {
        let (mut server, caller) = bob_in_game();
        let elsewhere = Station {
            id: 2001,
            solar_system_id: 999,
            ..server.game_data.stations[&2000].clone()
        };

        server.game_data.stations.insert(2001, elsewhere);

        let Answer::Result(facilities) = in_region(&caller, &server) else {
            panic!("expected a result");
        };

        assert_eq!(elements(&facilities).len(), 1);
    }

    #[test]
    fn facilities_are_found_by_id() {
        let Answer::Result(station) = ask("GetFacility", vec![PyValue::PyInteger(2000)]) else {
            panic!("expected a result");
        };

        let ids = [2000, 7].map(PyValue::PyInteger).to_vec();
        let found = ask("GetFacilitiesByID", vec![PyValue::PyList(ids)]);

        assert_eq!(found, Answer::Result(PyValue::PyList(vec![station])));
    }

    #[test]
    fn unknown_facilities_are_refused() {
        for args in [vec![], vec![PyValue::PyNone], vec![PyValue::PyInteger(7)]] {
            let answer = ask("GetFacility", args);
            assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
        }
    }

    #[test]
    fn materials_come_from_the_hangar() {
        let (_, caller) = bob_in_game();
        let bob = PyValue::PyInteger(caller.character.unwrap().id);
        let station = PyValue::PyInteger(2000);

        let Answer::Result(places) = ask("GetFacilityLocations", vec![station.clone(), bob]) else {
            panic!("expected a result");
        };

        assert_eq!(wire::decode(&wire::encode(&places)).unwrap(), places);

        let places = places.to_string();
        assert!(places.contains("b\"itemID\": 2000, b\"typeID\": 100"));
        assert!(places.contains("b\"flagID\": 4"));

        let others = ask(
            "GetFacilityLocations",
            vec![station, PyValue::PyInteger(999)],
        );

        assert_eq!(others, Answer::Result(PyValue::PyList(vec![])));
    }

    #[test]
    fn materials_can_come_from_a_container() {
        let (server, caller, _, crate_id) = bob_with_crate(1);
        let bob = caller.character.as_ref().unwrap().id;

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(2000), PyValue::PyInteger(bob)]),
            ..call_to("facilityManager", "GetFacilityLocations")
        };

        let Answer::Result(places) = super::call(&call, &caller, &server) else {
            panic!("expected a result");
        };

        // The hangar and the crate, but not the ship or the rope
        assert_eq!(elements(&places).len(), 2);
        assert!(
            places
                .to_string()
                .contains(&format!("b\"itemID\": {crate_id}"))
        );
    }

    #[test]
    fn every_activity_has_a_highest_cost() {
        assert_eq!(
            answer_in_game("facilityManager", "GetMaxActivityModifiers"),
            "{1: 1.0, 3: 1.0, 4: 1.0, 5: 1.0, 8: 1.0}"
        );
    }
}
