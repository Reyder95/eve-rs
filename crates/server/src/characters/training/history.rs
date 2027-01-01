//! What happened to a character's skills, and when.

use rusqlite::{Connection, Row};

/// The client's number for a skill that finished training.
pub const TRAINED: i64 = 37;

/// The client's number for a skill from a GM.
pub const GIVEN: i64 = 39;

const SELECT: &str = "SELECT event, type_id, level, start_points, end_points, happened_at
    FROM skill_history WHERE character_id = ?1";

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// What happened, as one of the client's numbers.
    pub event: i64,
    pub type_id: i64,
    /// The skill's level afterwards.
    pub level: i64,
    pub start_points: i64,
    pub end_points: i64,
    /// Seconds since 1970.
    pub happened_at: i64,
}

pub fn add(database: &Connection, character_id: i64, event: &Event) -> rusqlite::Result<()> {
    let query = "INSERT INTO skill_history (character_id, event, type_id, level, start_points,
        end_points, happened_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";

    database.execute(
        query,
        (
            character_id,
            event.event,
            event.type_id,
            event.level,
            event.start_points,
            event.end_points,
            event.happened_at,
        ),
    )?;

    Ok(())
}

/// The newest events first, and no more of them than the limit.
pub fn newest(
    database: &Connection,
    character_id: i64,
    limit: i64,
) -> rusqlite::Result<Vec<Event>> {
    let query = format!("{SELECT} ORDER BY happened_at DESC, id DESC LIMIT ?2");
    let mut query = database.prepare(&query)?;
    let events = query.query_map([character_id, limit], read_event)?;

    events.collect()
}

/// The skills that finished training after this time, oldest first.
pub fn trained_since(
    database: &Connection,
    character_id: i64,
    time: i64,
) -> rusqlite::Result<Vec<Event>> {
    let query = format!("{SELECT} AND happened_at > ?2 AND event = ?3 ORDER BY happened_at, id");
    let mut query = database.prepare(&query)?;
    let events = query.query_map([character_id, time, TRAINED], read_event)?;

    events.collect()
}

fn read_event(row: &Row) -> rusqlite::Result<Event> {
    Ok(Event {
        event: row.get(0)?,
        type_id: row.get(1)?,
        level: row.get(2)?,
        start_points: row.get(3)?,
        end_points: row.get(4)?,
        happened_at: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::training;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    fn sailing(level: i64, start_points: i64, end_points: i64, happened_at: i64) -> Event {
        Event {
            event: TRAINED,
            type_id: 103,
            level,
            start_points,
            end_points,
            happened_at,
        }
    }

    #[test]
    fn finished_skills_are_in_the_history_with_the_time_they_ended() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let wanted = [(103, 1), (103, 2)];

        training::save(&database, id, &wanted, true, 1.0, 1000, &game_data()).unwrap();
        assert_eq!(newest(&database, id, 10).unwrap(), []);

        // Long after both have ended
        training::finish(&database, id, 1_000_000).unwrap();

        let first = sailing(1, 0, 250, 1500);
        let second = sailing(2, 250, 1415, 3830);

        assert_eq!(
            newest(&database, id, 10).unwrap(),
            [second.clone(), first.clone()]
        );

        assert_eq!(newest(&database, id, 1).unwrap(), vec![second.clone()]);

        assert_eq!(
            trained_since(&database, id, 1499).unwrap(),
            [first, second.clone()]
        );

        assert_eq!(trained_since(&database, id, 1500).unwrap(), [second]);
        assert_eq!(trained_since(&database, id, 3830).unwrap(), []);
    }

    #[test]
    fn a_paused_skill_is_not_in_the_history() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");

        training::save(&database, id, &[(103, 1)], true, 1.0, 1000, &game_data()).unwrap();
        training::pause(&database, id, 1200).unwrap();

        assert_eq!(newest(&database, id, 10).unwrap(), []);
    }
}
