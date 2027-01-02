//! The skills each character has.

use dogma::Levels;
use rusqlite::Connection;
use static_data::{ItemType, StaticData};

pub const SKILL_CATEGORY: i64 = 16;

/// How long a skill takes to train, compared to the quickest ones.
const RANK_ATTRIBUTE: i64 = 275;

/// The attributes for the skills it takes to use a type, each with the one for the level.
const REQUIRED_SKILLS: [(i64, i64); 6] = [
    (182, 277),
    (183, 278),
    (184, 279),
    (1285, 1286),
    (1289, 1287),
    (1290, 1288),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub type_id: i64,
    pub level: i64,
    pub points: i64,
}

/// The character's skills, by type ID.
pub fn for_character(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<Skill>> {
    let query =
        "SELECT type_id, level, points FROM skills WHERE character_id = ?1 ORDER BY type_id";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([character_id])?;
    let mut skills = Vec::new();

    while let Some(row) = rows.next()? {
        let skill = Skill {
            type_id: row.get(0)?,
            level: row.get(1)?,
            points: row.get(2)?,
        };

        skills.push(skill);
    }

    Ok(skills)
}

/// Only the level of each of the character's skills.
pub fn levels(database: &Connection, character_id: i64) -> rusqlite::Result<Levels> {
    let mut levels = Levels::new();

    for skill in for_character(database, character_id)? {
        levels.insert(skill.type_id, skill.level);
    }

    Ok(levels)
}

pub fn is_skill(item_type: &ItemType, game_data: &StaticData) -> bool {
    match game_data.groups.get(&item_type.group_id) {
        Some(group) => group.category_id == SKILL_CATEGORY,
        None => false,
    }
}

/// The type IDs of every skill players can get.
pub fn all_types(game_data: &StaticData) -> Vec<i64> {
    let mut type_ids = Vec::new();

    for item_type in game_data.types.values() {
        if item_type.published && is_skill(item_type, game_data) {
            type_ids.push(item_type.id);
        }
    }

    type_ids.sort();
    type_ids
}

pub fn rank(type_id: i64, game_data: &StaticData) -> i64 {
    let attributes = match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes,
        None => return 1,
    };

    match attributes.get(&RANK_ATTRIBUTE) {
        Some(rank) => *rank as i64,
        None => 1,
    }
}

/// Whether the character has the skills to use this type.
pub fn can_use(
    database: &Connection,
    character_id: i64,
    type_id: i64,
    game_data: &StaticData,
) -> rusqlite::Result<bool> {
    let skills = for_character(database, character_id)?;

    for (skill_type_id, needed) in required(type_id, game_data) {
        if level_of(&skills, skill_type_id) < needed {
            return Ok(false);
        }
    }

    Ok(true)
}

/// The skills it takes to use a type, each with the level.
pub fn required(type_id: i64, game_data: &StaticData) -> Vec<(i64, i64)> {
    let attributes = match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes,
        None => return Vec::new(),
    };

    let mut required = Vec::new();

    for (skill_attribute, level_attribute) in REQUIRED_SKILLS {
        let skill_type_id = match attributes.get(&skill_attribute) {
            Some(skill_type_id) => *skill_type_id as i64,
            None => continue,
        };

        let level = match attributes.get(&level_attribute) {
            Some(level) => *level as i64,
            None => 1,
        };

        required.push((skill_type_id, level));
    }

    required
}

/// Saves the level and points of a skill. A skill the character doesn't have is added.
pub fn update(database: &Connection, character_id: i64, skill: &Skill) -> rusqlite::Result<()> {
    let query = "INSERT INTO skills (character_id, type_id, level, points) VALUES (?1, ?2, ?3, ?4)
        ON CONFLICT (character_id, type_id) DO UPDATE SET level = ?3, points = ?4";

    database.execute(
        query,
        (character_id, skill.type_id, skill.level, skill.points),
    )?;

    Ok(())
}

/// 0 for a skill the character doesn't have.
fn level_of(skills: &[Skill], type_id: i64) -> i64 {
    for skill in skills {
        if skill.type_id == type_id {
            return skill.level;
        }
    }

    0
}

/// The skill points it takes to reach a level from nothing. A skill of rank 1 takes 250, 1415,
/// 8000, 45255 and 256000.
pub fn points_for(level: i64, rank: i64) -> i64 {
    if level == 0 {
        return 0;
    }

    let steps = (level - 1) as f64 / 2.0;
    let points = 250.0 * rank as f64 * 32_f64.powf(steps);

    points.ceil() as i64
}

/// Gives a character the skills its race starts with.
pub fn give_starting(
    database: &Connection,
    character_id: i64,
    race_id: i64,
    game_data: &StaticData,
) -> rusqlite::Result<()> {
    let race = match game_data.races.get(&race_id) {
        Some(race) => race,
        None => return Ok(()),
    };

    let query = "INSERT INTO skills (character_id, type_id, level, points) VALUES (?1, ?2, ?3, ?4)";
    let mut insert = database.prepare(query)?;

    for (type_id, level) in &race.skills {
        let points = points_for(*level, rank(*type_id, game_data));
        insert.execute((character_id, type_id, level, points))?;
    }

    Ok(())
}

/// Gives the starting skills to every character without any skills, and returns how many there
/// were.
pub fn give_missing(database: &Connection, game_data: &StaticData) -> rusqlite::Result<usize> {
    let transaction = database.unchecked_transaction()?;
    let characters = without_skills(&transaction)?;

    for (character_id, race_id) in &characters {
        give_starting(&transaction, *character_id, *race_id, game_data)?;
    }

    transaction.commit()?;
    Ok(characters.len())
}

/// Each one's ID and race.
fn without_skills(database: &Connection) -> rusqlite::Result<Vec<(i64, i64)>> {
    let query = "SELECT id, race_id FROM characters
        WHERE id NOT IN (SELECT character_id FROM skills)";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;
    let mut characters = Vec::new();

    while let Some(row) = rows.next()? {
        characters.push((row.get(0)?, row.get(1)?));
    }

    Ok(characters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::saved;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    fn starting_skills() -> Vec<Skill> {
        let rowing = Skill {
            type_id: 102,
            level: 3,
            points: 16_000,
        };

        let sailing = Skill {
            type_id: 103,
            level: 0,
            points: 0,
        };

        vec![rowing, sailing]
    }

    #[test]
    fn each_level_takes_more_points() {
        let mut points = Vec::new();

        for level in 0..=5 {
            points.push(points_for(level, 1));
        }

        assert_eq!(points, vec![0, 250, 1_415, 8_000, 45_255, 256_000]);
        assert_eq!(points_for(5, 2), 512_000);
    }

    #[test]
    fn a_new_character_has_its_races_skills() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");

        assert_eq!(for_character(&database, id).unwrap(), starting_skills());

        let bob = saved::find(&database, id).unwrap().unwrap();
        assert_eq!(bob.skill_points, 16_000);
    }

    #[test]
    fn using_a_type_takes_every_skill_it_needs() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");
        let mut game_data = game_data();

        assert!(can_use(&database, id, 100, &game_data).unwrap());

        // Bob has Rowing at level 3, and Sailing at level 0
        let ship = game_data.attributes.get_mut(&100).unwrap();
        ship.extend([(182, 102.0), (277, 3.0)]);
        assert!(can_use(&database, id, 100, &game_data).unwrap());

        let ship = game_data.attributes.get_mut(&100).unwrap();
        ship.extend([(183, 103.0), (278, 1.0)]);
        assert!(!can_use(&database, id, 100, &game_data).unwrap());
    }

    #[test]
    fn a_character_without_skills_gets_them_once() {
        let database = database();
        let id = create_character(&database, ACCOUNT_ID, "Bob");

        // The way characters were before there were skills
        database.execute("DELETE FROM skills", []).unwrap();

        let bob = saved::find(&database, id).unwrap().unwrap();
        assert_eq!(bob.skill_points, 0);

        assert_eq!(give_missing(&database, &game_data()).unwrap(), 1);
        assert_eq!(give_missing(&database, &game_data()).unwrap(), 0);
        assert_eq!(for_character(&database, id).unwrap(), starting_skills());
    }
}
