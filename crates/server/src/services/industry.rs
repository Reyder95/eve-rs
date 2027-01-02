//! The Industry window's jobs. They can't be started yet, so there are none.

use std::collections::BTreeMap;

use wire::PyValue;

use crate::client::Server;
use crate::items;
use crate::packet::Call;
use crate::services::values::{argument, integer_named, named};
use crate::services::{Answer, Caller};

/// The number of the job that's open in the window. The client only has one open at a time.
const OPEN_JOB: i64 = 1;

/// Answers for `industryManager`, `industryMonitor` and `characterMiningLedger`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        // How many jobs are running, by the kind of job. The client asks again and again until it
        // gets a dict
        "GetJobCounts" => Answer::Result(PyValue::PyDict(vec![])),
        "GetJobsByOwner" => Answer::Result(PyValue::PyList(vec![])),
        "InstallJob" => Answer::Refused("Industry jobs aren't available yet.".to_string()),
        "ConnectJob" => open_job(call, caller, server),
        // The player closed a job that wasn't started. The client doesn't read the answer
        "DisconnectJob" => Answer::Result(PyValue::PyNone),
        // What the character has mined, for the Mining Ledger
        "GetCharacterLogs" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

/// The player opened a job that isn't started: (job). The answer is its number, and how many of each
/// type the character has where the materials come from.
fn open_job(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(job)) = (&caller.character, argument(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    // None while no place is selected
    let place = named(job, "inputLocation").and_then(|place| {
        let id = integer_named(place, "itemID")?;
        let flag_id = integer_named(place, "flagID")?;
        Some((id, flag_id))
    });

    let materials = match place {
        Some((id, flag_id)) => match materials(id, flag_id, character.id, server) {
            Ok(materials) => materials,
            Err(error) => {
                println!("Couldn't load the materials of {}: {error}", character.name);
                return Answer::Refused("The server couldn't load your materials.".to_string());
            }
        },
        None => BTreeMap::new(),
    };

    let materials = materials
        .into_iter()
        .map(|(type_id, count)| (PyValue::PyInteger(type_id), PyValue::PyInteger(count)))
        .collect();

    Answer::Result(PyValue::PyTuple(vec![
        PyValue::PyInteger(OPEN_JOB),
        PyValue::PyDict(materials),
    ]))
}

/// How many of each type the character has in one place. Assembled items can't be materials.
fn materials(
    location_id: i64,
    flag_id: i64,
    character_id: i64,
    server: &Server,
) -> rusqlite::Result<BTreeMap<i64, i64>> {
    let items = items::in_location(&server.lock_database(), location_id, character_id)?;
    let mut counts = BTreeMap::new();

    // For a container, the flag is where the container is
    let in_container = !server.game_data.stations.contains_key(&location_id);

    for item in items {
        if (in_container || item.flag_id == flag_id) && !item.assembled {
            *counts.entry(item.type_id).or_insert(0) += item.quantity;
        }
    }

    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, CONTAINER_FLAG, HANGAR_FLAG};
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};
    use crate::services::values::{instance, text};

    fn job(input_location: PyValue) -> Call {
        let job = PyValue::PyDict(vec![(text("inputLocation"), input_location)]);

        Call {
            args: PyValue::PyTuple(vec![job]),
            ..call_to("industryMonitor", "ConnectJob")
        }
    }

    fn answer(call: &Call, caller: &Caller, server: &Server) -> String {
        match super::call(call, caller, server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn there_are_no_jobs() {
        assert_eq!(answer_in_game("industryManager", "GetJobCounts"), "{}");
        assert_eq!(answer_in_game("industryManager", "GetJobsByOwner"), "[]");
        assert_eq!(answer_in_game("industryMonitor", "DisconnectJob"), "None");

        let mined = answer_in_game("characterMiningLedger", "GetCharacterLogs");
        assert_eq!(mined, "[]");
    }

    #[test]
    fn a_job_knows_its_materials() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;

        {
            let database = server.lock_database();

            for (owner, flag, count) in [
                (bob, HANGAR_FLAG, 30),
                (bob, HANGAR_FLAG, 12),
                (bob, CARGO_FLAG, 5),
                (999, HANGAR_FLAG, 7),
            ] {
                items::create_stack(&database, 101, owner, 2000, flag, count).unwrap();
            }

            items::create_assembled(&database, 101, bob, 2000, HANGAR_FLAG).unwrap();
        }

        let hangar = vec![
            (text("itemID"), PyValue::PyInteger(2000)),
            (text("flagID"), PyValue::PyInteger(HANGAR_FLAG)),
        ];

        let hangar = instance("industry.job.Location", vec![], hangar);

        assert_eq!(answer(&job(hangar), &caller, &server), "(1, {101: 42})");
    }

    #[test]
    fn a_job_can_use_what_is_in_a_container() {
        let (server, caller) = bob_in_game();
        let bob = caller.character.as_ref().unwrap().id;
        let container_id = 1_000_000_000_100;

        items::create_stack(
            &server.lock_database(),
            101,
            bob,
            container_id,
            CONTAINER_FLAG,
            6,
        )
        .unwrap();

        let container = vec![
            (text("itemID"), PyValue::PyInteger(container_id)),
            (text("flagID"), PyValue::PyInteger(HANGAR_FLAG)),
        ];

        let container = instance("industry.job.Location", vec![], container);

        assert_eq!(answer(&job(container), &caller, &server), "(1, {101: 6})");
    }

    #[test]
    fn a_job_without_a_place_has_no_materials() {
        let (server, caller) = bob_in_game();

        assert_eq!(answer(&job(PyValue::PyNone), &caller, &server), "(1, {})");

        let unreadable = job(PyValue::PyInteger(7));
        assert_eq!(answer(&unreadable, &caller, &server), "(1, {})");
    }
}
