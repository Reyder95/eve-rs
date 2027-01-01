//! Giving a character skills without training them.

use rusqlite::Connection;
use static_data::StaticData;

use super::history::{self, Event, GIVEN};
use super::{Problem, Training, finish_ended, plan, queue, replace, schedule, untrained};
use crate::characters::skills::{self, Skill};

#[derive(Debug)]
pub struct Given {
    /// How many skills are new or have a higher level.
    pub count: usize,
    pub training: Training,
}

/// Gives the character these skills at this level. Skills that are at the level or above it stay
/// as they are. Levels the character has now leave the queue, and the others move up.
pub fn give(
    database: &Connection,
    character_id: i64,
    type_ids: &[i64],
    level: i64,
    speed: f64,
    now: i64,
    game_data: &StaticData,
) -> Result<Given, Problem> {
    let transaction = database.unchecked_transaction()?;
    let mut finished = finish_ended(&transaction, character_id, now)?;
    let before = queue(&transaction, character_id)?;
    let owned = skills::for_character(&transaction, character_id)?;
    let mut count = 0;

    for type_id in type_ids {
        let mut start_points = 0;

        if let Some(skill) = owned.iter().find(|skill| skill.type_id == *type_id) {
            if skill.level >= level {
                continue;
            }

            start_points = skill.points;
        }

        let skill = Skill {
            type_id: *type_id,
            level,
            points: skills::points_for(level, skills::rank(*type_id, game_data)),
        };

        let event = Event {
            event: GIVEN,
            type_id: *type_id,
            level,
            start_points,
            end_points: skill.points,
            happened_at: now,
        };

        skills::update(&transaction, character_id, &skill)?;
        history::add(&transaction, character_id, &event)?;

        finished.retain(|finished| finished.type_id != *type_id);
        finished.push(skill);
        count += 1;
    }

    let mut wanted = Vec::new();

    for entry in &before {
        wanted.push((entry.type_id, entry.level));
    }

    let left = untrained(&transaction, character_id, &wanted)?;
    let skills = skills::for_character(&transaction, character_id)?;
    let mut entries = plan(&skills, &left, game_data)?;

    let training = before.first().filter(|first| first.times.is_some());

    // A paused queue stays paused
    if let Some(first) = training {
        let mut current = None;

        // The skill that's training goes on as it was, unless it was given
        if left.first() == wanted.first() {
            current = Some(first.clone());
        }

        schedule(&mut entries, current, speed, now, game_data)?;
    }

    replace(&transaction, character_id, &entries)?;
    transaction.commit()?;

    Ok(Given {
        count,
        training: Training {
            finished,
            stopped: None,
            queue: entries,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::training;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    // Bob has Rowing at level 3, which has rank 2, and Sailing at level 0
    const ROWING: i64 = 102;
    const SAILING: i64 = 103;

    fn bob() -> (Connection, i64) {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        (database, id)
    }

    fn save(database: &Connection, id: i64, wanted: &[(i64, i64)], active: bool) {
        training::save(database, id, wanted, active, 1.0, 1000, &game_data()).unwrap();
    }

    fn give_at(database: &Connection, id: i64, type_ids: &[i64], level: i64, now: i64) -> Given {
        give(database, id, type_ids, level, 1.0, now, &game_data()).unwrap()
    }

    /// The skill, level, start and end of each entry.
    fn rows(given: &Given) -> Vec<(i64, i64, i64, i64)> {
        let mut rows = Vec::new();

        for entry in &given.training.queue {
            let times = entry.times.unwrap();
            rows.push((entry.type_id, entry.level, times.start, times.end));
        }

        rows
    }

    #[test]
    fn a_given_skill_is_saved_and_in_the_history() {
        let (database, id) = bob();
        let given = give_at(&database, id, &[ROWING], 5, 1000);

        let rowing = Skill {
            type_id: ROWING,
            level: 5,
            points: 512_000,
        };

        assert_eq!(given.count, 1);
        assert_eq!(given.training.finished, std::slice::from_ref(&rowing));

        let saved = skills::for_character(&database, id).unwrap();
        assert!(saved.contains(&rowing));

        let event = Event {
            event: GIVEN,
            type_id: ROWING,
            level: 5,
            start_points: 16_000,
            end_points: 512_000,
            happened_at: 1000,
        };

        assert_eq!(history::newest(&database, id, 10).unwrap(), [event]);

        // Not one of the skills that finished training
        assert_eq!(history::trained_since(&database, id, 0).unwrap(), []);
    }

    #[test]
    fn a_skill_the_character_does_not_have_is_added() {
        let (database, id) = bob();

        let delete = "DELETE FROM skills WHERE type_id = ?1";
        database.execute(delete, [SAILING]).unwrap();

        assert_eq!(give_at(&database, id, &[SAILING], 0, 1000).count, 1);

        let levels = skills::levels(&database, id).unwrap();
        assert_eq!(levels.get(&SAILING), Some(&0));
    }

    #[test]
    fn levels_never_go_down() {
        let (database, id) = bob();
        let given = give_at(&database, id, &[ROWING, SAILING], 2, 1000);

        assert_eq!(given.count, 1);

        let levels = skills::levels(&database, id).unwrap();
        assert_eq!(levels.get(&ROWING), Some(&3));
        assert_eq!(levels.get(&SAILING), Some(&2));
    }

    #[test]
    fn given_levels_leave_the_queue() {
        let (database, id) = bob();
        save(
            &database,
            id,
            &[(SAILING, 1), (SAILING, 2), (ROWING, 4)],
            true,
        );

        let given = give_at(&database, id, &[SAILING], 2, 1100);
        let rows = rows(&given);

        // Rowing starts now, and trains for as long as before
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].0, rows[0].1, rows[0].2), (ROWING, 4, 1100));
        assert_eq!(
            training::queue(&database, id).unwrap(),
            given.training.queue
        );

        let levels = skills::levels(&database, id).unwrap();
        assert_eq!(levels.get(&SAILING), Some(&2));
    }

    #[test]
    fn another_skill_goes_on_training() {
        let (database, id) = bob();
        save(&database, id, &[(SAILING, 1), (ROWING, 4)], true);

        let given = give_at(&database, id, &[ROWING], 4, 1100);

        assert_eq!(rows(&given), [(SAILING, 1, 1000, 1500)]);
    }

    #[test]
    fn a_paused_queue_stays_paused() {
        let (database, id) = bob();
        save(&database, id, &[(SAILING, 1), (ROWING, 4)], false);

        let given = give_at(&database, id, &[SAILING], 1, 1100);

        assert_eq!(given.training.queue.len(), 1);
        assert_eq!(given.training.queue[0].times, None);
    }
}
