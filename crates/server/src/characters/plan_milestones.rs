//! The milestones in a skill plan: what the character wants to reach with it.

use rusqlite::Connection;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Milestone {
    pub type_id: i64,
    /// The level to train the skill to. None if the type isn't a skill but something to be able to
    /// use, such as a ship.
    pub level: Option<i64>,
}

/// The ID of each milestone in the plan, and the milestone, oldest first. Empty if the character
/// doesn't have the plan.
pub fn all(
    database: &Connection,
    character_id: i64,
    plan_id: &[u8],
) -> rusqlite::Result<Vec<(Vec<u8>, Milestone)>> {
    let query = "SELECT milestone.id, milestone.type_id, milestone.level
        FROM skill_plan_milestones AS milestone
        JOIN skill_plans AS plan ON plan.id = milestone.plan_id
        WHERE plan.id = ?1 AND plan.character_id = ?2
        ORDER BY milestone.rowid";

    let mut query = database.prepare(query)?;
    let mut rows = query.query((plan_id, character_id))?;
    let mut milestones = Vec::new();

    while let Some(row) = rows.next()? {
        let milestone = Milestone {
            type_id: row.get(1)?,
            level: row.get(2)?,
        };

        milestones.push((row.get(0)?, milestone));
    }

    Ok(milestones)
}

/// False if the character doesn't have the plan.
pub fn create(
    database: &Connection,
    character_id: i64,
    plan_id: &[u8],
    id: &[u8],
    milestone: Milestone,
) -> rusqlite::Result<bool> {
    let insert = "INSERT INTO skill_plan_milestones (id, plan_id, type_id, level)
        SELECT ?1, id, ?2, ?3 FROM skill_plans WHERE id = ?4 AND character_id = ?5";

    let values = (
        id,
        milestone.type_id,
        milestone.level,
        plan_id,
        character_id,
    );

    let created = database.execute(insert, values)?;

    Ok(created > 0)
}

/// False if none of the character's plans have the milestone.
pub fn delete(database: &Connection, character_id: i64, id: &[u8]) -> rusqlite::Result<bool> {
    let delete = "DELETE FROM skill_plan_milestones WHERE id = ?1
        AND plan_id IN (SELECT id FROM skill_plans WHERE character_id = ?2)";

    let deleted = database.execute(delete, (id, character_id))?;

    Ok(deleted > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::skill_plans::{self, Plan};
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    const PLAN: [u8; 16] = [1; 16];
    const FIRST: [u8; 16] = [3; 16];
    const SECOND: [u8; 16] = [2; 16];

    const ROWING: Milestone = Milestone {
        type_id: 102,
        level: Some(5),
    };

    const BOAT: Milestone = Milestone {
        type_id: 200,
        level: None,
    };

    /// Bob has a plan, and Ann has none.
    fn bob_and_ann() -> (Connection, i64, i64) {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        let plan = Plan {
            name: "Rower".to_string(),
            description: String::new(),
            skills: vec![(102, 5)],
        };

        skill_plans::create(&database, bob, &PLAN, &plan).unwrap();

        (database, bob, ann)
    }

    #[test]
    fn a_plan_keeps_its_milestones_until_they_are_deleted() {
        let (database, bob, _) = bob_and_ann();
        assert!(create(&database, bob, &PLAN, &FIRST, ROWING).unwrap());
        assert!(create(&database, bob, &PLAN, &SECOND, BOAT).unwrap());

        let both = [(FIRST.to_vec(), ROWING), (SECOND.to_vec(), BOAT)];
        assert_eq!(all(&database, bob, &PLAN).unwrap(), both);

        assert!(delete(&database, bob, &FIRST).unwrap());
        assert!(!delete(&database, bob, &FIRST).unwrap());
        assert_eq!(all(&database, bob, &PLAN).unwrap(), both[1..]);
    }

    #[test]
    fn someone_elses_milestones_cannot_be_seen_or_changed() {
        let (database, bob, ann) = bob_and_ann();
        create(&database, bob, &PLAN, &FIRST, ROWING).unwrap();

        assert_eq!(all(&database, ann, &PLAN).unwrap(), []);
        assert!(!create(&database, ann, &PLAN, &SECOND, BOAT).unwrap());
        assert!(!delete(&database, ann, &FIRST).unwrap());

        let found = all(&database, bob, &PLAN).unwrap();
        assert_eq!(found, [(FIRST.to_vec(), ROWING)]);
    }

    #[test]
    fn milestones_are_deleted_with_their_plan() {
        let (database, bob, _) = bob_and_ann();
        create(&database, bob, &PLAN, &FIRST, ROWING).unwrap();

        skill_plans::delete(&database, bob, &PLAN).unwrap();

        let query = "SELECT count(*) FROM skill_plan_milestones";
        let left: i64 = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert_eq!(left, 0);
    }
}
