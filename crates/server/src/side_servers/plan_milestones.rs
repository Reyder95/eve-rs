//! The milestones in a skill plan. The client never changes one: it deletes it and makes another.

use super::protobuf::{Fields, Message};
use super::requests::{Answer, BAD_REQUEST, INVALID_DATA, NOT_FOUND, SERVER_ERROR};
use super::skill_plans::{changed, new_id, read_id, write_id};
use crate::characters::plan_milestones::{self, Milestone};
use crate::client::Server;

/// The client has the same limit.
const MOST_MILESTONES: usize = 5;

pub fn get_all(body: &Fields, server: &Server) -> rusqlite::Result<Answer> {
    let plan_id = read_id(body);
    let found = plan_milestones::all(&server.lock_database(), &plan_id)?;
    let mut milestones = Message::new();

    for (id, milestone) in found {
        let id = Message::new().bytes(1, &id).finish();
        let milestone = write_milestone(&plan_id, milestone);
        let entry = Message::new().bytes(1, &id).bytes(2, &milestone).finish();

        milestones = milestones.bytes(1, &entry);
    }

    Ok(Answer::Done(milestones.finish()))
}

pub fn create(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let (plan_id, milestone) = match read_milestone(body) {
        Some(read) => read,
        None => return Ok(Answer::Failed(BAD_REQUEST)),
    };

    let is_level = match milestone.level {
        Some(level) => (1..=5).contains(&level),
        None => true,
    };

    if !is_level {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let id = match new_id() {
        Some(id) => id,
        None => return Ok(Answer::Failed(SERVER_ERROR)),
    };

    let database = server.lock_database();

    if plan_milestones::all(&database, &plan_id)?.len() >= MOST_MILESTONES {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let created = plan_milestones::create(&database, character_id, &plan_id, &id, milestone)?;

    if created {
        Ok(Answer::Done(write_id(&id)))
    } else {
        Ok(Answer::Failed(NOT_FOUND))
    }
}

pub fn delete(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let deleted = plan_milestones::delete(&server.lock_database(), character_id, &id)?;

    Ok(changed(deleted))
}

/// The ID of the plan, and its new milestone. None if it has neither a type nor a skill.
fn read_milestone(body: &Fields) -> Option<(Vec<u8>, Milestone)> {
    let milestone = body.message(1)?;
    let plan_id = read_id(&milestone);
    let type_id = milestone.message(2)?.number(1) as i64;

    if type_id != 0 {
        let milestone = Milestone {
            type_id,
            level: None,
        };

        return Some((plan_id, milestone));
    }

    let skill = milestone.message(3)?;
    let skill_id = skill.message(1)?.number(1) as i64;

    if skill_id == 0 {
        return None;
    }

    let milestone = Milestone {
        type_id: skill_id,
        level: Some(skill.number(2) as i64),
    };

    Some((plan_id, milestone))
}

fn write_milestone(plan_id: &[u8], milestone: Milestone) -> Vec<u8> {
    let plan = Message::new().bytes(1, plan_id).finish();
    let message = Message::new().bytes(1, &plan);

    let item_type = Message::new().number(1, milestone.type_id as u64).finish();

    match milestone.level {
        Some(level) => {
            let skill = Message::new().bytes(1, &item_type).number(2, level as u64);
            message.bytes(3, &skill.finish()).finish()
        }
        None => message.bytes(2, &item_type).finish(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character};
    use crate::side_servers::skill_plans::read_plan;
    use crate::side_servers::skill_plans::tests::{ask, bob, create_plan, done, play, rower};

    const ROWING: Milestone = Milestone {
        type_id: 102,
        level: Some(5),
    };

    const BOAT: Milestone = Milestone {
        type_id: 200,
        level: None,
    };

    fn add(server: &Server, character_id: i64, plan_id: &[u8], milestone: Milestone) -> Answer {
        let milestone = write_milestone(plan_id, milestone);
        let body = Message::new().bytes(1, &milestone).finish();

        ask(server, character_id, "milestone.CreateRequest", &body)
    }

    /// The ID of each milestone in the plan, and the milestone.
    fn load(server: &Server, character_id: i64, plan_id: &[u8]) -> Vec<(Vec<u8>, Milestone)> {
        let body = write_id(plan_id);
        let all = done(ask(server, character_id, "milestone.GetAllRequest", &body));
        let mut milestones = Vec::new();

        for entry in all.messages(1).unwrap() {
            // The milestone is in field 2 here, and in field 1 when it's created
            let body = Message::new().bytes(1, entry.bytes(2)).finish();
            let (_, milestone) = read_milestone(&Fields::read(&body).unwrap()).unwrap();

            milestones.push((read_id(&entry), milestone));
        }

        milestones
    }

    #[test]
    fn milestones_can_be_added_and_deleted() {
        let (server, bob) = bob();
        let _login = play(&server, bob);
        let plan = read_id(&done(create_plan(&server, bob, &rower())));

        let rowing = read_id(&done(add(&server, bob, &plan, ROWING)));
        let boat = read_id(&done(add(&server, bob, &plan, BOAT)));

        let both = [(rowing.clone(), ROWING), (boat.clone(), BOAT)];
        assert_eq!(load(&server, bob, &plan), both);

        let delete = write_id(&rowing);
        done(ask(&server, bob, "milestone.DeleteRequest", &delete));
        assert_eq!(load(&server, bob, &plan), both[1..]);

        let gone = ask(&server, bob, "milestone.DeleteRequest", &delete);
        assert_eq!(gone, Answer::Failed(NOT_FOUND));
    }

    #[test]
    fn a_shared_plan_can_be_seen_but_not_changed() {
        let (server, bob) = bob();
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        let login = play(&server, bob);
        let plan = read_id(&done(create_plan(&server, bob, &rower())));
        done(add(&server, bob, &plan, ROWING));
        drop(login);

        let _login = play(&server, ann);
        let shared = done(ask(&server, ann, "GetSharedRequest", &write_id(&plan)));
        assert_eq!(read_plan(&shared).unwrap(), rower());
        assert_eq!(load(&server, ann, &plan).len(), 1);

        let refused = ask(&server, ann, "SetNameRequest", &write_id(&plan));
        assert_eq!(refused, Answer::Failed(NOT_FOUND));
        assert_eq!(add(&server, ann, &plan, BOAT), Answer::Failed(NOT_FOUND));

        let missing = ask(&server, ann, "GetSharedRequest", &write_id(&[9; 16]));
        assert_eq!(missing, Answer::Done(Vec::new()));
    }

    #[test]
    fn a_milestone_that_makes_no_sense_is_refused() {
        let (server, bob) = bob();
        let _login = play(&server, bob);
        let plan = read_id(&done(create_plan(&server, bob, &rower())));

        let too_high = Milestone {
            type_id: 102,
            level: Some(6),
        };

        let refused = add(&server, bob, &plan, too_high);
        assert_eq!(refused, Answer::Failed(INVALID_DATA));

        let nothing = Milestone {
            type_id: 0,
            level: None,
        };

        let refused = add(&server, bob, &plan, nothing);
        assert_eq!(refused, Answer::Failed(BAD_REQUEST));

        let refused = add(&server, bob, &[9; 16], ROWING);
        assert_eq!(refused, Answer::Failed(NOT_FOUND));
    }

    #[test]
    fn a_plan_has_a_limit_on_milestones() {
        let (server, bob) = bob();
        let _login = play(&server, bob);
        let plan = read_id(&done(create_plan(&server, bob, &rower())));

        for _ in 0..MOST_MILESTONES {
            done(add(&server, bob, &plan, BOAT));
        }

        let refused = add(&server, bob, &plan, BOAT);
        assert_eq!(refused, Answer::Failed(INVALID_DATA));
    }
}
