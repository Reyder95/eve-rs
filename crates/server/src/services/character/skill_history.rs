//! What happened to the character's skills: the history, and the skills that finished training since
//! the character was last played.

use std::collections::BTreeMap;

use static_data::StaticData;
use wire::{DbType, PyValue};

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::characters::training::history::{self, Event};
use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::fitting::ammo_info::Notice;
use crate::services::values::{integer_at, key_val, table};
use crate::services::{Answer, Caller};

const COLUMNS: &[(&str, DbType)] = &[
    ("logDate", DbType::FileTime),
    ("eventTypeID", DbType::I2),
    ("skillTypeID", DbType::I4),
    ("relativePoints", DbType::I4),
    ("absolutePoints", DbType::I4),
];

/// The most rows the client asks for.
const MOST_ROWS: i64 = 50;

/// The newest events, as many as the client asks for.
pub fn rows(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let limit = match integer_at(&call.args, 0) {
        Some(limit) => limit.clamp(0, MOST_ROWS),
        None => MOST_ROWS,
    };

    let events = match history::newest(&server.lock_database(), character.id, limit) {
        Ok(events) => events,
        Err(error) => return couldnt_load(character, &error),
    };

    let mut rows = Vec::new();

    for event in events {
        rows.push(vec![
            PyValue::PyInteger(clock::from_unix_seconds(event.happened_at)),
            PyValue::PyInteger(event.event),
            PyValue::PyInteger(event.type_id),
            PyValue::PyInteger(event.end_points - event.start_points),
            PyValue::PyInteger(event.end_points),
        ]);
    }

    Answer::Result(table(COLUMNS, rows))
}

/// The points each skill gained since the character was last played. The Ship Tree marks the ships
/// they unlocked.
pub fn recent_gains(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let trained = history::trained_since(&server.lock_database(), character.id, character.left_at);

    let events = match trained {
        Ok(events) => events,
        Err(error) => return couldnt_load(character, &error),
    };

    let mut gains: BTreeMap<i64, i64> = BTreeMap::new();

    for event in events {
        *gains.entry(event.type_id).or_default() += event.end_points - event.start_points;
    }

    let mut rows = Vec::new();

    for (type_id, points) in gains {
        rows.push(PyValue::PyTuple(vec![
            PyValue::PyInteger(type_id),
            PyValue::PyInteger(points),
        ]));
    }

    Answer::Result(PyValue::PyList(rows))
}

fn couldnt_load(character: &Character, error: &rusqlite::Error) -> Answer {
    println!(
        "Couldn't load the skill history of {}: {error}",
        character.name
    );

    Answer::Refused("The server couldn't load your skill history.".to_string())
}

/// Shown after entering the game, when skills finished while the character wasn't played. None if
/// there aren't any.
pub fn trained_while_away(events: &[Event], game_data: &StaticData) -> Option<Notice> {
    if events.is_empty() {
        return None;
    }

    // The level each skill had before, and the one it has now
    let mut levels: BTreeMap<i64, (i64, i64)> = BTreeMap::new();

    for event in events {
        let skill = levels
            .entry(event.type_id)
            .or_insert((event.level - 1, event.level));

        skill.1 = event.level;
    }

    let mut skills = Vec::new();

    for (type_id, (before, after)) in levels {
        let rank = skills::rank(type_id, game_data);

        let skill = key_val(vec![
            ("currentLevel", PyValue::PyInteger(before)),
            ("skillRank", PyValue::PyInteger(rank)),
            ("skillLevel", PyValue::PyInteger(after)),
        ]);

        skills.push((PyValue::PyInteger(type_id), skill));
    }

    // With True, the client also says when the skill queue is empty
    let args = PyValue::PyTuple(vec![PyValue::PyDict(skills), PyValue::PyBool(true)]);

    Some(("OnLogonSkillsTrained", args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::characters::training;
    use crate::services::tests::{bob_in_game, call_to, game_data};

    /// Bob trained Sailing to level 2, and ended at 1500 and 3830.
    fn trained_bob() -> (Server, Caller) {
        let (server, mut caller) = bob_in_game();
        let id = caller.character.as_ref().unwrap().id;
        let wanted = [(103, 1), (103, 2)];

        {
            let database = server.lock_database();

            training::save(&database, id, &wanted, true, 1.0, 1000, &game_data()).unwrap();
            training::finish(&database, id, 5000).unwrap();
            saved::set_left(&database, id, 1000).unwrap();

            caller.character = saved::find(&database, id).unwrap();
        }

        (server, caller)
    }

    fn history_call(limit: i64) -> Call {
        Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(limit)]),
            ..call_to("skillMgr2", "GetSkillHistory")
        }
    }

    fn result(answer: Answer) -> PyValue {
        match answer {
            Answer::Result(result) => result,
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn the_history_has_the_newest_first() {
        let (server, caller) = trained_bob();
        let table = result(rows(&history_call(10), &caller, &server));

        assert_eq!(wire::decode(&wire::encode(&table)).unwrap(), table);

        let found = match table {
            PyValue::PyObjectEx { list, .. } => list,
            other => panic!("expected a table, got {other:?}"),
        };

        let mut values = Vec::new();

        for row in &found {
            match row {
                PyValue::PyPackedRow { values: row, .. } => {
                    values.push(PyValue::PyTuple(row.clone()).to_string());
                }
                other => panic!("expected a row, got {other:?}"),
            }
        }

        assert_eq!(
            values,
            [
                "(116444774300000000, 37, 103, 1165, 1415)",
                "(116444751000000000, 37, 103, 250, 250)"
            ]
        );
    }

    #[test]
    fn the_client_decides_how_many_rows_it_gets() {
        let (server, caller) = trained_bob();

        for (limit, expected) in [(1, 1), (0, 0), (-1, 0), (1000, 2)] {
            match result(rows(&history_call(limit), &caller, &server)) {
                PyValue::PyObjectEx { list, .. } => assert_eq!(list.len(), expected, "{limit}"),
                other => panic!("expected a table, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_gains_are_added_up_for_each_skill() {
        let (server, mut caller) = trained_bob();

        let gains = result(recent_gains(&caller, &server));
        assert_eq!(gains.to_string(), "[(103, 1415)]");

        // Nothing since the last one ended
        caller.character.as_mut().unwrap().left_at = 3830;

        let gains = result(recent_gains(&caller, &server));
        assert_eq!(gains.to_string(), "[]");
    }

    #[test]
    fn the_notice_has_the_levels_before_and_after() {
        let (server, caller) = trained_bob();
        let id = caller.character.as_ref().unwrap().id;
        let events = history::trained_since(&server.lock_database(), id, 0).unwrap();

        let (name, args) = trained_while_away(&events, &server.game_data).unwrap();

        assert_eq!(name, "OnLogonSkillsTrained");

        assert_eq!(
            args.to_string(),
            "({103: util.KeyVal({b\"currentLevel\": 0, b\"skillRank\": 1, b\"skillLevel\": 2})}, \
             True)"
        );

        assert!(trained_while_away(&[], &server.game_data).is_none());
    }
}
