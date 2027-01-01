//! Recalculating the queues that are training after `skillTrainingSpeedMult` changes.

use config::ServerConfig;
use rusqlite::Connection;
use static_data::StaticData;

use super::{Entry, Problem, finish_ended, queue, replace, schedule, seconds, speed, stop};

/// Recalculates every queue that was saved at another speed. Returns how many there were. The
/// points trained until now stay as they were.
pub fn all(
    database: &Connection,
    config: &ServerConfig,
    now: i64,
    game_data: &StaticData,
) -> rusqlite::Result<usize> {
    let query = "SELECT DISTINCT characters.id, accounts.omega FROM skill_queue
        JOIN characters ON characters.id = skill_queue.character_id
        JOIN accounts ON accounts.id = characters.account_id
        WHERE ends_at IS NOT NULL";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;
    let mut training: Vec<(i64, bool)> = Vec::new();

    while let Some(row) = rows.next()? {
        training.push((row.get(0)?, row.get(1)?));
    }

    let mut count = 0;

    for (character_id, omega) in training {
        let speed = speed(omega, config);

        if recalculate(database, character_id, speed, now, game_data)? {
            count += 1;
        }
    }

    Ok(count)
}

/// Returns false if the queue didn't change.
fn recalculate(
    database: &Connection,
    character_id: i64,
    speed: f64,
    now: i64,
    game_data: &StaticData,
) -> rusqlite::Result<bool> {
    // Without a commit, none of this is saved
    let transaction = database.unchecked_transaction()?;
    finish_ended(&transaction, character_id, now)?;

    let mut entries = queue(&transaction, character_id)?;

    if !has_another_speed(&entries, speed, game_data) {
        return Ok(false);
    }

    let stopped = stop(&transaction, character_id, &entries, now)?;

    if let (Some(skill), Some(first)) = (&stopped, entries.first_mut()) {
        first.start_points = skill.points;
    }

    match schedule(&mut entries, None, speed, now, game_data) {
        Ok(()) => {}
        // Too long at the new speed, so it stays as it was
        Err(Problem::Refused(_)) => return Ok(false),
        Err(Problem::Database(error)) => return Err(error),
    }

    replace(&transaction, character_id, &entries)?;
    transaction.commit()?;

    Ok(true)
}

/// Each entry's length depends only on its points and the speed it was saved at.
fn has_another_speed(entries: &[Entry], speed: f64, game_data: &StaticData) -> bool {
    for entry in entries {
        let times = match entry.times {
            Some(times) => times,
            None => continue,
        };

        if times.end - times.start != seconds(entry, speed, game_data) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::skills;
    use crate::characters::training::{pause, save};
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    const SAILING: i64 = 103;

    /// Bob trains Sailing 1 from 1000 to 1500, then Sailing 2 until 3830.
    fn bob_training() -> (Connection, i64) {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let wanted = [(SAILING, 1), (SAILING, 2)];

        save(&database, id, &wanted, true, 1.0, 1000, &game_data()).unwrap();
        (database, id)
    }

    fn config(mult: f64) -> ServerConfig {
        let mut config = ServerConfig::default();
        config.skills.skill_training_speed_mult = mult;
        config
    }

    fn times(database: &Connection, id: i64) -> Vec<(i64, i64)> {
        let mut found = Vec::new();

        for entry in queue(database, id).unwrap() {
            let times = entry.times.unwrap();
            found.push((times.start, times.end));
        }

        found
    }

    #[test]
    fn a_new_speed_applies_to_what_is_left() {
        let (database, id) = bob_training();

        // Halfway through level 1
        let count = all(&database, &config(10.0), 1250, &game_data()).unwrap();

        assert_eq!(count, 1);
        assert_eq!(times(&database, id), [(1250, 1275), (1275, 1508)]);
        assert_eq!(queue(&database, id).unwrap()[0].start_points, 125);

        // It has the new speed now
        let count = all(&database, &config(10.0), 1260, &game_data()).unwrap();
        assert_eq!(count, 0);
        assert_eq!(times(&database, id), [(1250, 1275), (1275, 1508)]);
    }

    #[test]
    fn skills_that_ended_before_the_change_are_finished() {
        let (database, id) = bob_training();

        all(&database, &config(10.0), 2665, &game_data()).unwrap();

        let levels = skills::levels(&database, id).unwrap();
        assert_eq!(levels.get(&SAILING), Some(&1));

        // Half of level 2 was left
        assert_eq!(times(&database, id), [(2665, 2782)]);
    }

    #[test]
    fn the_same_speed_changes_nothing() {
        let (database, id) = bob_training();

        assert_eq!(all(&database, &config(1.0), 1250, &game_data()).unwrap(), 0);
        assert_eq!(times(&database, id), [(1000, 1500), (1500, 3830)]);
    }

    #[test]
    fn a_paused_queue_stays_paused() {
        let (database, id) = bob_training();
        let paused = pause(&database, id, 1250).unwrap().queue;

        assert_eq!(
            all(&database, &config(10.0), 1300, &game_data()).unwrap(),
            0
        );
        assert_eq!(queue(&database, id).unwrap(), paused);
    }

    #[test]
    fn a_queue_too_long_at_the_new_speed_stays_as_it_was() {
        let (database, id) = bob_training();

        assert_eq!(
            all(&database, &config(1e-300), 1250, &game_data()).unwrap(),
            0
        );
        assert_eq!(times(&database, id), [(1000, 1500), (1500, 3830)]);
    }
}
