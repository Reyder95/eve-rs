//! Skill plans: lists of skills a character wants to train, in order.

use rusqlite::Connection;

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub name: String,
    pub description: String,
    /// The type ID and level of each skill.
    pub skills: Vec<(i64, i64)>,
}

/// The IDs of the character's plans, oldest first.
pub fn ids(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<Vec<u8>>> {
    let query = "SELECT id FROM skill_plans WHERE character_id = ?1 ORDER BY rowid";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([character_id])?;
    let mut ids = Vec::new();

    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
    }

    Ok(ids)
}

/// None if the character doesn't have it.
pub fn find(database: &Connection, character_id: i64, id: &[u8]) -> rusqlite::Result<Option<Plan>> {
    let own = ids(database, character_id)?;

    if !own.iter().any(|own| own == id) {
        return Ok(None);
    }

    shared(database, id)
}

/// Whoever has the plan. Its ID can't be guessed, so only someone with a link to it can ask.
pub fn shared(database: &Connection, id: &[u8]) -> rusqlite::Result<Option<Plan>> {
    let query = "SELECT name, description FROM skill_plans WHERE id = ?1";

    let found = database.query_row(query, [id], |row| {
        Ok(Plan {
            name: row.get(0)?,
            description: row.get(1)?,
            skills: Vec::new(),
        })
    });

    let mut plan = match found {
        Ok(plan) => plan,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(error) => return Err(error),
    };

    let query = "SELECT type_id, level FROM skill_plan_skills WHERE plan_id = ?1 ORDER BY position";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([id])?;

    while let Some(row) = rows.next()? {
        plan.skills.push((row.get(0)?, row.get(1)?));
    }

    Ok(Some(plan))
}

pub fn create(
    database: &Connection,
    character_id: i64,
    id: &[u8],
    plan: &Plan,
) -> rusqlite::Result<()> {
    let transaction = database.unchecked_transaction()?;

    let insert = "INSERT INTO skill_plans (id, character_id, name, description)
        VALUES (?1, ?2, ?3, ?4)";

    transaction.execute(insert, (id, character_id, &plan.name, &plan.description))?;
    save_skills(&transaction, id, &plan.skills)?;

    transaction.commit()
}

/// False if the character doesn't have the plan. The same goes for the other changes below.
pub fn set_name(
    database: &Connection,
    character_id: i64,
    id: &[u8],
    name: &str,
) -> rusqlite::Result<bool> {
    let update = "UPDATE skill_plans SET name = ?1 WHERE id = ?2 AND character_id = ?3";
    let changed = database.execute(update, (name, id, character_id))?;

    Ok(changed > 0)
}

pub fn set_description(
    database: &Connection,
    character_id: i64,
    id: &[u8],
    description: &str,
) -> rusqlite::Result<bool> {
    let update = "UPDATE skill_plans SET description = ?1 WHERE id = ?2 AND character_id = ?3";
    let changed = database.execute(update, (description, id, character_id))?;

    Ok(changed > 0)
}

pub fn set_skills(
    database: &Connection,
    character_id: i64,
    id: &[u8],
    skills: &[(i64, i64)],
) -> rusqlite::Result<bool> {
    let transaction = database.unchecked_transaction()?;

    if find(&transaction, character_id, id)?.is_none() {
        return Ok(false);
    }

    transaction.execute("DELETE FROM skill_plan_skills WHERE plan_id = ?1", [id])?;
    save_skills(&transaction, id, skills)?;
    transaction.commit()?;

    Ok(true)
}

/// Its skills are deleted with it, and it's no longer tracked.
pub fn delete(database: &Connection, character_id: i64, id: &[u8]) -> rusqlite::Result<bool> {
    let transaction = database.unchecked_transaction()?;

    let delete = "DELETE FROM skill_plans WHERE id = ?1 AND character_id = ?2";
    let deleted = transaction.execute(delete, (id, character_id))?;

    let untrack = "UPDATE characters SET tracked_skill_plan = NULL
        WHERE id = ?1 AND tracked_skill_plan = ?2";

    transaction.execute(untrack, (character_id, id))?;
    transaction.commit()?;

    Ok(deleted > 0)
}

/// The ID of the plan the character tracks. None if it tracks no plan.
pub fn tracked(database: &Connection, character_id: i64) -> rusqlite::Result<Option<Vec<u8>>> {
    let query = "SELECT tracked_skill_plan FROM characters WHERE id = ?1";

    match database.query_row(query, [character_id], |row| row.get(0)) {
        Ok(id) => Ok(id),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The plan doesn't have to be the character's own: the game's certified plans can be tracked too.
pub fn track(database: &Connection, character_id: i64, id: Option<&[u8]>) -> rusqlite::Result<()> {
    let update = "UPDATE characters SET tracked_skill_plan = ?1 WHERE id = ?2";
    database.execute(update, (id, character_id))?;

    Ok(())
}

fn save_skills(database: &Connection, id: &[u8], skills: &[(i64, i64)]) -> rusqlite::Result<()> {
    let insert = "INSERT INTO skill_plan_skills (plan_id, position, type_id, level)
        VALUES (?1, ?2, ?3, ?4)";

    let mut insert = database.prepare(insert)?;

    for (position, (type_id, level)) in skills.iter().enumerate() {
        insert.execute((id, position as i64, type_id, level))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    const FIRST: [u8; 16] = [1; 16];
    const SECOND: [u8; 16] = [2; 16];

    fn plan(name: &str) -> Plan {
        Plan {
            name: name.to_string(),
            description: "For long trips".to_string(),
            skills: vec![(102, 4), (103, 1), (102, 5)],
        }
    }

    fn bob_and_ann() -> (Connection, i64, i64) {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");
        (database, bob, ann)
    }

    #[test]
    fn plans_are_kept_in_the_order_they_were_made() {
        let (database, bob, ann) = bob_and_ann();
        create(&database, bob, &SECOND, &plan("Sailor")).unwrap();
        create(&database, bob, &FIRST, &plan("Rower")).unwrap();

        assert_eq!(ids(&database, bob).unwrap(), [SECOND, FIRST]);
        assert_eq!(ids(&database, ann).unwrap(), Vec::<Vec<u8>>::new());

        let found = find(&database, bob, &FIRST).unwrap();
        assert_eq!(found, Some(plan("Rower")));
    }

    #[test]
    fn each_part_of_a_plan_can_be_changed() {
        let (database, bob, _) = bob_and_ann();
        create(&database, bob, &FIRST, &plan("Rower")).unwrap();

        assert!(set_name(&database, bob, &FIRST, "Sailor").unwrap());
        assert!(set_description(&database, bob, &FIRST, "").unwrap());
        assert!(set_skills(&database, bob, &FIRST, &[(103, 1)]).unwrap());

        let changed = Plan {
            name: "Sailor".to_string(),
            description: String::new(),
            skills: vec![(103, 1)],
        };

        assert_eq!(find(&database, bob, &FIRST).unwrap(), Some(changed));
    }

    #[test]
    fn someone_elses_plan_cannot_be_seen_or_changed() {
        let (database, bob, ann) = bob_and_ann();
        create(&database, bob, &FIRST, &plan("Rower")).unwrap();

        assert_eq!(find(&database, ann, &FIRST).unwrap(), None);
        assert!(!set_name(&database, ann, &FIRST, "Mine").unwrap());
        assert!(!set_description(&database, ann, &FIRST, "Mine").unwrap());
        assert!(!set_skills(&database, ann, &FIRST, &[]).unwrap());
        assert!(!delete(&database, ann, &FIRST).unwrap());

        let found = find(&database, bob, &FIRST).unwrap();
        assert_eq!(found, Some(plan("Rower")));
    }

    #[test]
    fn a_deleted_plan_leaves_nothing_behind() {
        let (database, bob, _) = bob_and_ann();
        create(&database, bob, &FIRST, &plan("Rower")).unwrap();

        assert!(delete(&database, bob, &FIRST).unwrap());
        assert_eq!(find(&database, bob, &FIRST).unwrap(), None);

        let query = "SELECT count(*) FROM skill_plan_skills";
        let skills: i64 = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert_eq!(skills, 0);
    }

    #[test]
    fn deleting_a_plan_only_stops_tracking_that_plan() {
        let (database, bob, ann) = bob_and_ann();
        create(&database, bob, &FIRST, &plan("Rower")).unwrap();
        create(&database, bob, &SECOND, &plan("Sailor")).unwrap();
        track(&database, bob, Some(&FIRST)).unwrap();

        delete(&database, bob, &SECOND).unwrap();
        assert_eq!(tracked(&database, bob).unwrap(), Some(FIRST.to_vec()));
        assert_eq!(tracked(&database, ann).unwrap(), None);

        delete(&database, bob, &FIRST).unwrap();
        assert_eq!(tracked(&database, bob).unwrap(), None);
    }
}
