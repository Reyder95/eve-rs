//! Skill training: the queue of each character.
//!
//! Each entry is saved with the time it starts and ends, so nothing has to run while a skill
//! trains. Entries that have ended are finished the next time the character is loaded, or by the
//! character's connection while it's in the game.

pub mod giving;
pub mod history;
pub mod recalculate;

use std::collections::BTreeMap;

use config::ServerConfig;
use rusqlite::Connection;
use static_data::StaticData;

use crate::characters::skills::{self, Skill};
use crate::characters::training::history::{Event, TRAINED};
use crate::services::dogma::NEW_CHARACTER;

const PRIMARY_ATTRIBUTE: i64 = 180;
const SECONDARY_ATTRIBUTE: i64 = 181;

/// For a skill that doesn't say which of the character's attributes it uses.
const AVERAGE_ATTRIBUTE: f64 = 20.0;

const HIGHEST_LEVEL: i64 = 5;

/// The client has the same two limits.
const MOST_ENTRIES: usize = 150;
const LONGEST_SECONDS: i64 = 10 * 365 * 24 * 60 * 60;

/// One level of one skill in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub type_id: i64,
    pub level: i64,
    pub start_points: i64,
    pub end_points: i64,
    /// None while the queue is paused.
    pub times: Option<Times>,
}

/// In seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Times {
    pub start: i64,
    pub end: i64,
}

/// What's different after the queue changed or a skill finished.
#[derive(Debug, Default, PartialEq)]
pub struct Training {
    /// Skills with a new level.
    pub finished: Vec<Skill>,
    /// The skill that was training, with the points it got until it was stopped.
    pub stopped: Option<Skill>,
    /// The whole queue as it is now.
    pub queue: Vec<Entry>,
}

#[derive(Debug)]
pub enum Problem {
    /// The queue can't be like this. The text is for the player.
    Refused(&'static str),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Problem {
    fn from(error: rusqlite::Error) -> Self {
        Problem::Database(error)
    }
}

pub fn queue(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<Entry>> {
    let query = "SELECT type_id, level, start_points, end_points, starts_at, ends_at
        FROM skill_queue WHERE character_id = ?1 ORDER BY position";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([character_id])?;
    let mut entries = Vec::new();

    while let Some(row) = rows.next()? {
        let times = match (row.get(4)?, row.get(5)?) {
            (Some(start), Some(end)) => Some(Times { start, end }),
            _ => None,
        };

        entries.push(Entry {
            type_id: row.get(0)?,
            level: row.get(1)?,
            start_points: row.get(2)?,
            end_points: row.get(3)?,
            times,
        });
    }

    Ok(entries)
}

/// When the skill that's training now is done, in seconds since 1970.
pub fn next_end(database: &Connection, character_id: i64) -> rusqlite::Result<Option<i64>> {
    let query = "SELECT min(ends_at) FROM skill_queue WHERE character_id = ?1";
    database.query_row(query, [character_id], |row| row.get(0))
}

/// Finishes every skill whose time has come.
pub fn finish(database: &Connection, character_id: i64, now: i64) -> rusqlite::Result<Training> {
    let transaction = database.unchecked_transaction()?;
    let finished = finish_ended(&transaction, character_id, now)?;
    let queue = queue(&transaction, character_id)?;

    transaction.commit()?;

    Ok(Training {
        finished,
        stopped: None,
        queue,
    })
}

/// Finishes the skills of every character on the account.
pub fn finish_account(database: &Connection, account_id: i64, now: i64) -> rusqlite::Result<()> {
    let query = "SELECT DISTINCT character_id FROM skill_queue
        JOIN characters ON characters.id = character_id
        WHERE account_id = ?1 AND ends_at <= ?2";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([account_id, now])?;
    let mut character_ids = Vec::new();

    while let Some(row) = rows.next()? {
        character_ids.push(row.get(0)?);
    }

    for character_id in character_ids {
        finish(database, character_id, now)?;
    }

    Ok(())
}

/// Pauses the queue. The skill that was training keeps the points it got so far.
pub fn pause(database: &Connection, character_id: i64, now: i64) -> rusqlite::Result<Training> {
    let transaction = database.unchecked_transaction()?;
    let finished = finish_ended(&transaction, character_id, now)?;
    let mut entries = queue(&transaction, character_id)?;
    let stopped = stop(&transaction, character_id, &entries, now)?;

    if let (Some(skill), Some(first)) = (&stopped, entries.first_mut()) {
        first.start_points = skill.points;
    }

    for entry in &mut entries {
        entry.times = None;
    }

    replace(&transaction, character_id, &entries)?;
    transaction.commit()?;

    Ok(Training {
        finished,
        stopped,
        queue: entries,
    })
}

/// Whether any other character on the account is training.
pub fn another_is_training(
    database: &Connection,
    account_id: i64,
    character_id: i64,
    now: i64,
) -> rusqlite::Result<bool> {
    let query = "SELECT EXISTS (SELECT 1 FROM skill_queue
        JOIN characters ON characters.id = character_id
        WHERE account_id = ?1 AND character_id != ?2 AND ends_at > ?3)";

    database.query_row(query, (account_id, character_id, now), |row| row.get(0))
}

/// How many times faster than an Omega's skills this account's train. An Alpha's train at half
/// the speed, and the server's setting applies to both.
pub fn speed(omega: bool, config: &ServerConfig) -> f64 {
    if omega {
        config.skills.skill_training_speed_mult
    } else {
        config.skills.skill_training_speed_mult / 2.0
    }
}

/// The attributes the client is given. It works out training times from them by itself and has no
/// setting for the speed, so the server's is included in them.
pub fn attributes_shown(config: &ServerConfig) -> Vec<(i64, f64)> {
    let speed = config.skills.skill_training_speed_mult;
    let mut attributes = Vec::new();

    for (attribute_id, value) in NEW_CHARACTER {
        attributes.push((attribute_id, value * speed));
    }

    attributes
}

/// Replaces the queue with these skills and levels, in this order. An inactive queue is saved
/// but doesn't train.
pub fn save(
    database: &Connection,
    character_id: i64,
    wanted: &[(i64, i64)],
    active: bool,
    speed: f64,
    now: i64,
    game_data: &StaticData,
) -> Result<Training, Problem> {
    let transaction = database.unchecked_transaction()?;
    let finished = finish_ended(&transaction, character_id, now)?;
    let before = queue(&transaction, character_id)?;
    let wanted = untrained(&transaction, character_id, wanted)?;

    let mut current = None;

    // A skill that stays first goes on as it was
    if let (Some(entry), Some(first)) = (before.first(), wanted.first()) {
        let stays_first = (entry.type_id, entry.level) == *first;

        if active && stays_first && entry.times.is_some() {
            current = Some(entry.clone());
        }
    }

    let stopped = match current {
        Some(_) => None,
        None => stop(&transaction, character_id, &before, now)?,
    };

    let skills = skills::for_character(&transaction, character_id)?;
    let mut entries = plan(&skills, &wanted, game_data)?;

    if active {
        schedule(&mut entries, current, speed, now, game_data)?;
    }

    replace(&transaction, character_id, &entries)?;
    transaction.commit()?;

    Ok(Training {
        finished,
        stopped,
        queue: entries,
    })
}

/// Without the levels the character has. The client sends those when a skill finishes while the
/// player is changing the queue.
fn untrained(
    database: &Connection,
    character_id: i64,
    wanted: &[(i64, i64)],
) -> rusqlite::Result<Vec<(i64, i64)>> {
    let levels = skills::levels(database, character_id)?;
    let mut left = Vec::new();

    for (type_id, level) in wanted {
        let trained = match levels.get(type_id) {
            Some(trained) => *trained,
            None => 0,
        };

        if *level > trained {
            left.push((*type_id, *level));
        }
    }

    Ok(left)
}

/// The entries without their times, if they can be trained in this order.
fn plan(
    skills: &[Skill],
    wanted: &[(i64, i64)],
    game_data: &StaticData,
) -> Result<Vec<Entry>, Problem> {
    if wanted.len() > MOST_ENTRIES {
        return Err(Problem::Refused("The skill queue is full."));
    }

    // The level and points of each skill, as they are when an entry's turn comes
    let mut trained = BTreeMap::new();

    for skill in skills {
        trained.insert(skill.type_id, (skill.level, skill.points));
    }

    let mut entries = Vec::new();

    for (type_id, level) in wanted {
        let (trained_level, points) = match trained.get(type_id) {
            Some(skill) => *skill,
            None => return Err(Problem::Refused("You don't have this skill yet.")),
        };

        if *level > HIGHEST_LEVEL {
            return Err(Problem::Refused("Level 5 is the highest skill level."));
        }

        if *level != trained_level + 1 {
            return Err(Problem::Refused(
                "The levels of a skill have to be trained in order.",
            ));
        }

        // A skill with points was started before, so the character had what it needs
        if points == 0 {
            for (needed_id, needed_level) in skills::required(*type_id, game_data) {
                let has = match trained.get(&needed_id) {
                    Some((has, _)) => *has,
                    None => 0,
                };

                if has < needed_level {
                    return Err(Problem::Refused(
                        "The skills this skill needs have to be trained first.",
                    ));
                }
            }
        }

        let end_points = skills::points_for(*level, skills::rank(*type_id, game_data));

        entries.push(Entry {
            type_id: *type_id,
            level: *level,
            start_points: points,
            end_points,
            times: None,
        });

        trained.insert(*type_id, (*level, end_points));
    }

    Ok(entries)
}

/// Gives each entry its times, one after the other. The first one keeps those of the current
/// entry, if there is one.
fn schedule(
    entries: &mut [Entry],
    current: Option<Entry>,
    speed: f64,
    now: i64,
    game_data: &StaticData,
) -> Result<(), Problem> {
    let mut start = now;
    let mut current = current;

    for entry in entries {
        if let Some(current) = current.take() {
            if let Some(times) = current.times {
                start = times.end;
            }

            *entry = current;
            continue;
        }

        // At a very low speed the end can be too far away for the number
        let end = start.saturating_add(seconds(entry, speed, game_data));

        entry.times = Some(Times { start, end });
        start = end;
    }

    if start - now > LONGEST_SECONDS {
        return Err(Problem::Refused("The skill queue is too long."));
    }

    Ok(())
}

/// How long an entry trains from its start to its end.
fn seconds(entry: &Entry, speed: f64, game_data: &StaticData) -> i64 {
    let points = (entry.end_points - entry.start_points) as f64;
    let points_per_minute = points_per_minute(entry.type_id, game_data) * speed;
    let seconds = points * 60.0 / points_per_minute;

    seconds.ceil() as i64
}

/// How fast a skill trains, from the two attributes of the character that it uses.
fn points_per_minute(type_id: i64, game_data: &StaticData) -> f64 {
    let primary = attribute_for(type_id, PRIMARY_ATTRIBUTE, game_data);
    let secondary = attribute_for(type_id, SECONDARY_ATTRIBUTE, game_data);

    primary + secondary / 2.0
}

fn attribute_for(type_id: i64, which: i64, game_data: &StaticData) -> f64 {
    let used = match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes.get(&which),
        None => None,
    };

    if let Some(used) = used {
        for (attribute_id, value) in NEW_CHARACTER {
            if attribute_id == *used as i64 {
                return value;
            }
        }
    }

    AVERAGE_ATTRIBUTE
}

/// Takes the entries that have ended out of the queue and gives the character their levels. A
/// skill that got several levels is in the result once.
fn finish_ended(
    database: &Connection,
    character_id: i64,
    now: i64,
) -> rusqlite::Result<Vec<Skill>> {
    let mut finished: BTreeMap<i64, Skill> = BTreeMap::new();

    for entry in queue(database, character_id)? {
        let end = match entry.times {
            Some(times) => times.end,
            None => break,
        };

        if end > now {
            break;
        }

        let skill = Skill {
            type_id: entry.type_id,
            level: entry.level,
            points: entry.end_points,
        };

        skills::update(database, character_id, &skill)?;

        let event = Event {
            event: TRAINED,
            type_id: entry.type_id,
            level: entry.level,
            start_points: entry.start_points,
            end_points: entry.end_points,
            happened_at: end,
        };

        history::add(database, character_id, &event)?;

        let delete =
            "DELETE FROM skill_queue WHERE character_id = ?1 AND type_id = ?2 AND level = ?3";

        database.execute(delete, (character_id, entry.type_id, entry.level))?;
        finished.insert(entry.type_id, skill);
    }

    Ok(finished.into_values().collect())
}

/// Gives the skill that's training the points it got so far.
fn stop(
    database: &Connection,
    character_id: i64,
    entries: &[Entry],
    now: i64,
) -> rusqlite::Result<Option<Skill>> {
    let entry = match entries.first() {
        Some(entry) => entry,
        None => return Ok(None),
    };

    let times = match entry.times {
        Some(times) => times,
        None => return Ok(None),
    };

    let skill = Skill {
        type_id: entry.type_id,
        level: entry.level - 1,
        points: points_at(entry, times, now),
    };

    skills::update(database, character_id, &skill)?;
    Ok(Some(skill))
}

fn points_at(entry: &Entry, times: Times, now: i64) -> i64 {
    let length = (times.end - times.start).max(1);
    let passed = (now - times.start).clamp(0, length);
    let points = entry.end_points - entry.start_points;

    entry.start_points + points * passed / length
}

fn replace(database: &Connection, character_id: i64, entries: &[Entry]) -> rusqlite::Result<()> {
    database.execute(
        "DELETE FROM skill_queue WHERE character_id = ?1",
        [character_id],
    )?;

    let query = "INSERT INTO skill_queue (character_id, position, type_id, level, start_points,
        end_points, starts_at, ends_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

    let mut insert = database.prepare(query)?;

    for (position, entry) in entries.iter().enumerate() {
        insert.execute((
            character_id,
            position as i64,
            entry.type_id,
            entry.level,
            entry.start_points,
            entry.end_points,
            entry.times.map(|times| times.start),
            entry.times.map(|times| times.end),
        ))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    // Bob has Rowing at level 3, which has rank 2, and Sailing at level 0
    const ROWING: i64 = 102;
    const SAILING: i64 = 103;

    /// Sailing 1 takes 250 points, at 30 a minute.
    const SAILING_1: i64 = 500;

    fn bob() -> (Connection, i64) {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        (database, id)
    }

    fn save_at(database: &Connection, id: i64, wanted: &[(i64, i64)], now: i64) -> Training {
        save(database, id, wanted, true, 1.0, now, &game_data()).unwrap()
    }

    fn times(training: &Training) -> Vec<(i64, i64)> {
        let mut found = Vec::new();

        for entry in &training.queue {
            let times = entry.times.unwrap();
            found.push((times.start, times.end));
        }

        found
    }

    fn sailing(level: i64, points: i64) -> Skill {
        Skill {
            type_id: SAILING,
            level,
            points,
        }
    }

    #[test]
    fn skills_train_one_after_the_other() {
        let (database, id) = bob();
        let saved = save_at(&database, id, &[(SAILING, 1), (SAILING, 2)], 1000);

        // Level 2 takes 1165 more points
        assert_eq!(times(&saved), [(1000, 1500), (1500, 3830)]);
        assert_eq!(queue(&database, id).unwrap(), saved.queue);
        assert_eq!(next_end(&database, id).unwrap(), Some(1500));

        let early = finish(&database, id, 1499).unwrap();
        assert_eq!(early.finished, []);

        let first = finish(&database, id, 1500).unwrap();
        assert_eq!(first.finished, [sailing(1, 250)]);
        assert_eq!(times(&first), [(1500, 3830)]);
    }

    #[test]
    fn skills_finish_while_nobody_is_looking() {
        let (database, id) = bob();
        save_at(&database, id, &[(SAILING, 1), (SAILING, 2)], 1000);

        finish_account(&database, ACCOUNT_ID, 1_000_000).unwrap();

        let skills = skills::for_character(&database, id).unwrap();
        assert!(skills.contains(&sailing(2, 1415)));
        assert_eq!(queue(&database, id).unwrap(), []);
        assert_eq!(next_end(&database, id).unwrap(), None);
    }

    #[test]
    fn a_paused_skill_keeps_its_points() {
        let (database, id) = bob();
        save_at(&database, id, &[(SAILING, 1)], 1000);

        let paused = pause(&database, id, 1000 + SAILING_1 / 2).unwrap();

        assert_eq!(paused.stopped, Some(sailing(0, 125)));
        assert_eq!(paused.queue[0].start_points, 125);
        assert_eq!(paused.queue[0].times, None);
        assert_eq!(finish(&database, id, 1_000_000).unwrap().finished, []);

        // The other half
        let resumed = save_at(&database, id, &[(SAILING, 1)], 2000);
        assert_eq!(times(&resumed), [(2000, 2250)]);
    }

    #[test]
    fn a_skill_that_stays_first_keeps_training() {
        let (database, id) = bob();
        save_at(&database, id, &[(SAILING, 1)], 1000);

        let longer = save_at(&database, id, &[(SAILING, 1), (SAILING, 2)], 1100);
        assert_eq!(longer.stopped, None);
        assert_eq!(times(&longer), [(1000, 1500), (1500, 3830)]);

        // Another skill in front of it stops it
        let other = save_at(&database, id, &[(ROWING, 4), (SAILING, 1)], 1200);
        assert_eq!(other.stopped, Some(sailing(0, 100)));
        assert_eq!(other.queue[1].start_points, 100);
    }

    #[test]
    fn the_speed_depends_on_the_clone_grade_and_the_setting() {
        let (database, id) = bob();
        let mut config = ServerConfig::default();
        let wanted = [(SAILING, 1)];

        let cases = [
            (true, 1.0, 1500),
            (false, 1.0, 2000),
            (true, 10.0, 1050),
            (false, 10.0, 1100),
            (true, 0.5, 2000),
        ];

        for (omega, mult, end) in cases {
            config.skills.skill_training_speed_mult = mult;
            let speed = speed(omega, &config);

            // An empty queue first, so nothing is left of the last one
            save(&database, id, &[], true, speed, 1000, &game_data()).unwrap();
            let saved = save(&database, id, &wanted, true, speed, 1000, &game_data()).unwrap();

            assert_eq!(times(&saved), [(1000, end)], "{omega} {mult}");
        }

        // Level 1 is done by now
        let wanted = [(SAILING, 2)];
        let result = save(&database, id, &wanted, true, 1e-300, 2000, &game_data());
        assert!(matches!(result, Err(Problem::Refused(_))), "{result:?}");
    }

    #[test]
    fn levels_that_finished_in_the_meantime_are_left_out() {
        let (database, id) = bob();
        let wanted = [(SAILING, 1), (SAILING, 2)];
        save_at(&database, id, &wanted, 1000);

        let saved = save_at(&database, id, &wanted, 1600);

        assert_eq!(saved.finished, [sailing(1, 250)]);
        assert_eq!(times(&saved), [(1500, 3830)]);
    }

    #[test]
    fn a_queue_that_cannot_be_trained_changes_nothing() {
        let (database, id) = bob();
        let mut game_data = game_data();
        let before = save_at(&database, id, &[(ROWING, 4)], 1000).queue;

        // Sailing needs Rowing at level 4
        let sailing = BTreeMap::from([(182, 102.0), (277, 4.0)]);
        game_data
            .attributes
            .insert(SAILING, sailing.into_iter().collect());

        let cases: [&[(i64, i64)]; 5] = [
            &[(999, 1)],
            &[(SAILING, 1)],
            &[(ROWING, 5)],
            &[(ROWING, 5), (ROWING, 4)],
            &[(ROWING, 4), (ROWING, 5), (ROWING, 6)],
        ];

        for wanted in cases {
            let result = save(&database, id, wanted, true, 1.0, 1100, &game_data);

            assert!(
                matches!(result, Err(Problem::Refused(_))),
                "{wanted:?}: {result:?}"
            );
            assert_eq!(queue(&database, id).unwrap(), before);
        }

        // After Rowing 4 it's fine
        let wanted = [(ROWING, 4), (SAILING, 1)];
        assert!(save(&database, id, &wanted, true, 1.0, 1100, &game_data).is_ok());
    }
}
