//! The character's skill queue.

use dogma::Levels;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::training::{self, Entry, Problem, Training};
use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::character::skills::skill_entries;
use crate::services::fitting::ammo_info::Notice;
use crate::services::skill_bonuses;
use crate::services::subscription::can_train_several;
use crate::services::values::{argument, entries, integer_at, key_val, named};
use crate::services::{Answer, Caller};

/// The queue, then the skill points that aren't in a skill.
pub fn queue_and_free_points(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    match training::queue(&server.lock_database(), character.id) {
        Ok(queue) => Answer::Result(PyValue::PyTuple(vec![
            queue_rows(&queue),
            PyValue::PyInteger(0),
        ])),
        Err(error) => {
            println!(
                "Couldn't load the skill queue of {}: {error}",
                character.name
            );

            Answer::Refused("The server couldn't load your skill queue.".to_string())
        }
    }
}

/// Replaces the queue: a dict with a (skill, level) for each position. It's saved without training
/// when `activate` is False.
pub fn save(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let queue = match argument(&call.args, 0) {
        Some(queue) => queue,
        None => return Answer::Unhandled,
    };

    let wanted = match read_queue(queue) {
        Some(wanted) => wanted,
        None => return Answer::Unhandled,
    };

    let active = named(&call.kwargs, "activate") != Some(&PyValue::PyBool(false));

    let now = clock::unix_seconds();
    let database = server.lock_database();

    if active && !wanted.is_empty() && !can_train_several(caller, &server.config) {
        let taken = training::another_is_training(&database, caller.account_id, character.id, now);

        match taken {
            Ok(false) => (),
            Ok(true) => {
                let reason = "Another character on this account is already training.";
                return Answer::Refused(reason.to_string());
            }
            Err(error) => return changed(Err(Problem::Database(error)), character),
        }
    }

    let saved = training::save(
        &database,
        character.id,
        &wanted,
        active,
        training::speed(caller.omega, &server.config),
        now,
        &server.game_data,
    );

    changed(saved, character)
}

pub fn pause(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let now = clock::unix_seconds();
    let paused = training::pause(&server.lock_database(), character.id, now);

    changed(paused.map_err(Problem::Database), character)
}

fn changed(result: Result<Training, Problem>, character: &Character) -> Answer {
    match result {
        Ok(training) => Answer::Trained {
            result: PyValue::PyNone,
            training,
        },
        Err(Problem::Refused(reason)) => Answer::Refused(reason.to_string()),
        Err(Problem::Database(error)) => {
            println!(
                "Couldn't change the skill queue of {}: {error}",
                character.name
            );

            Answer::Refused("The server couldn't save your skill queue.".to_string())
        }
    }
}

/// Each skill and level, in the order of their positions.
fn read_queue(value: &PyValue) -> Option<Vec<(i64, i64)>> {
    let mut rows = Vec::new();

    for (position, skill) in entries(value) {
        let position = match position {
            PyValue::PyInteger(position) => *position,
            _ => return None,
        };

        let type_id = integer_at(skill, 0)?;
        let level = integer_at(skill, 1)?;

        rows.push((position, type_id, level));
    }

    rows.sort();

    let mut wanted = Vec::new();

    for (_, type_id, level) in rows {
        wanted.push((type_id, level));
    }

    Some(wanted)
}

fn queue_rows(queue: &[Entry]) -> PyValue {
    let mut rows = Vec::new();

    for (position, entry) in queue.iter().enumerate() {
        let (start, end) = match entry.times {
            Some(times) => (time(times.start), time(times.end)),
            None => (PyValue::PyNone, PyValue::PyNone),
        };

        rows.push(key_val(vec![
            ("queuePosition", PyValue::PyInteger(position as i64)),
            ("trainingStartTime", start),
            ("trainingEndTime", end),
            ("trainingTypeID", PyValue::PyInteger(entry.type_id)),
            ("trainingToLevel", PyValue::PyInteger(entry.level)),
            ("trainingStartSP", PyValue::PyInteger(entry.start_points)),
            (
                "trainingDestinationSP",
                PyValue::PyInteger(entry.end_points),
            ),
        ]));
    }

    PyValue::PyList(rows)
}

fn time(seconds: i64) -> PyValue {
    PyValue::PyInteger(clock::from_unix_seconds(seconds))
}

/// What the client has to know about: the skills that changed, what they do if any of them has a
/// new level, and the queue. The skills come first, since the client takes the levels it has out
/// of the queue.
pub fn notices(
    training: &Training,
    character: &Character,
    levels: &Levels,
    game_data: &StaticData,
) -> Vec<Notice> {
    let mut notices = Vec::new();
    let now = PyValue::PyInteger(clock::now());

    let mut skills = training.finished.clone();
    skills.extend(training.stopped.clone());

    if !skills.is_empty() {
        // The skills, another event for the client to run, and when this was
        let args = vec![
            skill_entries(character.id, &skills, game_data),
            PyValue::PyNone,
            now.clone(),
        ];

        notices.push(("OnServerSkillsChanged", PyValue::PyTuple(args)));
    }

    if !training.finished.is_empty() {
        // The client only takes a newer version than the one it has, and the time always is. The
        // lists are encoded separately
        let lists = skill_bonuses::lists(character, levels, game_data);
        let lists = PyValue::PyString(wire::encode(&PyValue::PyTuple(lists)));
        let bonuses = PyValue::PyTuple(vec![now, lists]);

        notices.push(("OnServerBrainUpdated", PyValue::PyTuple(vec![bonuses])));
    }

    let queue = PyValue::PyTuple(vec![queue_rows(&training.queue)]);
    notices.push(("OnNewSkillQueueSaved", queue));

    if is_paused(&training.queue) {
        notices.push(("OnSkillQueuePausedServer", PyValue::PyTuple(vec![])));
    }

    notices
}

fn is_paused(queue: &[Entry]) -> bool {
    match queue.first() {
        Some(first) => first.times.is_none(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::services::tests::{ACCOUNT_ID, bob_in_game, call_to, create_character};

    fn number(number: i64) -> PyValue {
        PyValue::PyInteger(number)
    }

    /// Sailing 2 is second, but first in the dict.
    fn save_call(active: bool) -> Call {
        let mut rows = Vec::new();

        for (position, level) in [(1, 2), (0, 1)] {
            let skill = PyValue::PyTuple(vec![number(103), number(level)]);
            rows.push((number(position), skill));
        }

        Call {
            args: PyValue::PyTuple(vec![PyValue::PyDict(rows)]),
            kwargs: PyValue::PyDict(vec![(
                crate::services::values::text("activate"),
                PyValue::PyBool(active),
            )]),
            ..call_to("skillMgr2", "SaveNewQueue")
        }
    }

    fn trained(answer: Answer) -> Training {
        match answer {
            Answer::Trained { training, .. } => training,
            other => panic!("expected the queue, got {other:?}"),
        }
    }

    #[test]
    fn the_saved_queue_is_the_one_the_client_gets() {
        let (server, caller) = bob_in_game();
        let training = trained(save(&save_call(true), &caller, &server));

        assert_eq!(training.queue[0].level, 1);
        assert_eq!(training.queue[1].level, 2);

        let answer = match queue_and_free_points(&caller, &server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        };

        let start = clock::from_unix_seconds(training.queue[0].times.unwrap().start);
        let end = start + 500 * 10_000_000;

        let first = format!(
            "([util.KeyVal({{b\"queuePosition\": 0, b\"trainingStartTime\": {start}, \
             b\"trainingEndTime\": {end}, b\"trainingTypeID\": 103, b\"trainingToLevel\": 1, \
             b\"trainingStartSP\": 0, b\"trainingDestinationSP\": 250}}), "
        );

        assert!(answer.starts_with(&first), "{answer}");
        assert!(answer.ends_with("], 0)"), "{answer}");
    }

    #[test]
    fn the_client_is_told_what_changed() {
        let (server, caller) = bob_in_game();
        let character = caller.character.as_ref().unwrap();

        let names = |training: &Training| {
            let levels = Levels::new();
            let mut names = Vec::new();

            for (name, args) in notices(training, character, &levels, &server.game_data) {
                assert_eq!(wire::decode(&wire::encode(&args)).unwrap(), args);
                names.push(name);
            }

            names
        };

        let saved = trained(save(&save_call(true), &caller, &server));
        assert_eq!(names(&saved), ["OnNewSkillQueueSaved"]);

        let later = clock::unix_seconds() + 600;
        let finished = training::finish(&server.lock_database(), character.id, later).unwrap();

        assert_eq!(
            names(&finished),
            [
                "OnServerSkillsChanged",
                "OnServerBrainUpdated",
                "OnNewSkillQueueSaved"
            ]
        );

        let paused = trained(pause(&caller, &server));

        assert_eq!(
            names(&paused),
            [
                "OnServerSkillsChanged",
                "OnNewSkillQueueSaved",
                "OnSkillQueuePausedServer"
            ]
        );
    }

    #[test]
    fn a_second_character_only_trains_when_several_can() {
        let (mut server, bob) = bob_in_game();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Alice");
        let character = saved::find(&server.lock_database(), id).unwrap();

        let alice = Caller {
            character,
            ..bob.clone()
        };

        server.config.skills.mct_enabled_for_omega = false;
        trained(save(&save_call(true), &bob, &server));

        // Bob can still change his queue, and Alice can save one for later
        trained(save(&save_call(true), &bob, &server));
        trained(save(&save_call(false), &alice, &server));

        let refused = "Another character on this account is already training.".to_string();
        let answer = save(&save_call(true), &alice, &server);
        assert_eq!(answer, Answer::Refused(refused));

        server.config.skills.mct_enabled_for_omega = true;
        let training = trained(save(&save_call(true), &alice, &server));
        assert!(!is_paused(&training.queue));

        // Once Bob stops, Alice doesn't need the setting
        server.config.skills.mct_enabled_for_omega = false;
        trained(pause(&bob, &server));
        trained(save(&save_call(true), &alice, &server));
    }

    #[test]
    fn a_queue_can_be_saved_without_training() {
        let (server, caller) = bob_in_game();
        let training = trained(save(&save_call(false), &caller, &server));

        assert_eq!(training.queue.len(), 2);
        assert!(is_paused(&training.queue));
    }
}
