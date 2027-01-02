//! Skill plans, which the client saves over the public gateway.
//!
//! The client checks a plan before it sends it: every level in order, and the skills each skill
//! needs before it. It does the same with each plan it loads, and saves the plan again if it had
//! to change anything. So the skills are saved as they come.

use super::plan_milestones;
use super::protobuf::{Fields, Message};
use super::requests::{Answer, BAD_REQUEST, INVALID_DATA, NOT_FOUND, Request, SERVER_ERROR};
use crate::characters::skill_plans::{self, Plan};
use crate::client::Server;
use crate::random;

pub const PREFIX: &str = "eve_public.character.skill.plan.";

const ID_BYTES: usize = 16;

/// The client reads and sends this ID as no plan.
const NO_PLAN: [u8; ID_BYTES] = [0; ID_BYTES];

/// The client has the same limits. The lengths are in characters.
const MOST_PLANS: usize = 10;
const MOST_SKILLS: usize = 150;
const LONGEST_NAME: usize = 50;
const LONGEST_DESCRIPTION: usize = 1000;

/// `wanted` is the request's name without the prefix.
pub fn answer(wanted: &str, request: &Request, server: &Server) -> Answer {
    let character_id = request.character_id as i64;

    // The Skills button shows nothing in training until GetActive is answered, so it's answered
    // even before the character is in the game
    if wanted != "GetActiveRequest" && !server.players.is_playing(character_id) {
        return Answer::Failed(BAD_REQUEST);
    }

    let body = match Fields::read(&request.body) {
        Some(body) => body,
        None => return Answer::Failed(BAD_REQUEST),
    };

    let result = match wanted {
        "GetActiveRequest" => get_active(character_id, server),
        "SetActiveRequest" => set_active(&body, character_id, server),
        "GetAllRequest" => get_all(character_id, server),
        "GetRequest" => get(&body, character_id, server),
        "GetSharedRequest" => get_shared(&body, server),
        "CreateRequest" => create(&body, character_id, server),
        "DeleteRequest" => delete(&body, character_id, server),
        "SetNameRequest" => set_name(&body, character_id, server),
        "SetDescriptionRequest" => set_description(&body, character_id, server),
        "SetSkillRequirementsRequest" => set_skills(&body, character_id, server),
        "milestone.GetAllRequest" => plan_milestones::get_all(&body, server),
        "milestone.CreateRequest" => plan_milestones::create(&body, character_id, server),
        "milestone.DeleteRequest" => plan_milestones::delete(&body, character_id, server),
        _ => Ok(Answer::Unhandled),
    };

    match result {
        Ok(answer) => answer,
        Err(error) => {
            println!("Gateway: {} failed: {error}", request.name);
            Answer::Failed(SERVER_ERROR)
        }
    }
}

/// The active plan is the one the client shows as tracked.
fn get_active(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let tracked = skill_plans::tracked(&server.lock_database(), character_id)?;

    match tracked {
        Some(id) => Ok(Answer::Done(write_id(&id))),
        None => Ok(Answer::Done(write_id(&NO_PLAN))),
    }
}

fn set_active(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);

    if id.len() != ID_BYTES {
        return Ok(Answer::Failed(BAD_REQUEST));
    }

    let tracked = if id == NO_PLAN {
        None
    } else {
        Some(id.as_slice())
    };

    skill_plans::track(&server.lock_database(), character_id, tracked)?;

    Ok(Answer::Done(Vec::new()))
}

fn get_all(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let ids = skill_plans::ids(&server.lock_database(), character_id)?;
    let mut plans = Message::new();

    for id in ids {
        let id = Message::new().bytes(1, &id).finish();
        plans = plans.bytes(1, &id);
    }

    Ok(Answer::Done(plans.finish()))
}

fn get(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let found = skill_plans::find(&server.lock_database(), character_id, &id)?;

    match found {
        Some(plan) => {
            let plan = write_plan(&plan);
            Ok(Answer::Done(Message::new().bytes(1, &plan).finish()))
        }
        None => Ok(Answer::Failed(NOT_FOUND)),
    }
}

/// Another character's plan, opened from a link. The client reads an empty answer as no such plan.
fn get_shared(body: &Fields, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let found = skill_plans::shared(&server.lock_database(), &id)?;

    match found {
        Some(plan) => {
            let plan = write_plan(&plan);
            Ok(Answer::Done(Message::new().bytes(1, &plan).finish()))
        }
        None => Ok(Answer::Done(Vec::new())),
    }
}

fn create(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let plan = match read_plan(body) {
        Some(plan) => plan,
        None => return Ok(Answer::Failed(BAD_REQUEST)),
    };

    if !is_valid(&plan) {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let id = match new_id() {
        Some(id) => id,
        None => return Ok(Answer::Failed(SERVER_ERROR)),
    };

    let database = server.lock_database();

    if skill_plans::ids(&database, character_id)?.len() >= MOST_PLANS {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    skill_plans::create(&database, character_id, &id, &plan)?;

    Ok(Answer::Done(write_id(&id)))
}

fn delete(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let deleted = skill_plans::delete(&server.lock_database(), character_id, &id)?;

    Ok(changed(deleted))
}

fn set_name(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let name = body.text(2);

    if !is_name(&name) {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let set = skill_plans::set_name(&server.lock_database(), character_id, &id, &name)?;

    Ok(changed(set))
}

fn set_description(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);
    let description = body.text(2);

    if !is_description(&description) {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let database = server.lock_database();
    let set = skill_plans::set_description(&database, character_id, &id, &description)?;

    Ok(changed(set))
}

fn set_skills(body: &Fields, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let id = read_id(body);

    let skills = match read_skills(body) {
        Some(skills) => skills,
        None => return Ok(Answer::Failed(BAD_REQUEST)),
    };

    if !are_skills(&skills) {
        return Ok(Answer::Failed(INVALID_DATA));
    }

    let set = skill_plans::set_skills(&server.lock_database(), character_id, &id, &skills)?;

    Ok(changed(set))
}

pub fn changed(changed: bool) -> Answer {
    if changed {
        Answer::Done(Vec::new())
    } else {
        Answer::Failed(NOT_FOUND)
    }
}

fn is_valid(plan: &Plan) -> bool {
    is_name(&plan.name) && is_description(&plan.description) && are_skills(&plan.skills)
}

fn is_name(name: &str) -> bool {
    name.chars().count() <= LONGEST_NAME
}

fn is_description(description: &str) -> bool {
    description.chars().count() <= LONGEST_DESCRIPTION
}

fn are_skills(skills: &[(i64, i64)]) -> bool {
    for (_, level) in skills {
        if !(1..=5).contains(level) {
            return false;
        }
    }

    skills.len() <= MOST_SKILLS
}

/// An ID for a new plan or milestone. None if the system has no random numbers to give.
pub fn new_id() -> Option<Vec<u8>> {
    match random::bytes(ID_BYTES) {
        Ok(id) => Some(id),
        Err(reason) => {
            println!("Gateway: couldn't make an ID for a skill plan: {reason}");
            None
        }
    }
}

/// The ID of the plan or milestone a request is about. Empty if it wasn't sent, which none has.
pub fn read_id(body: &Fields) -> Vec<u8> {
    match body.message(1) {
        Some(identifier) => identifier.bytes(1).to_vec(),
        None => Vec::new(),
    }
}

/// A message that only holds an ID, where `read_id` finds it.
pub fn write_id(id: &[u8]) -> Vec<u8> {
    let identifier = Message::new().bytes(1, id).finish();

    Message::new().bytes(1, &identifier).finish()
}

pub fn read_plan(body: &Fields) -> Option<Plan> {
    let plan = body.message(1)?;
    let skills = read_skills(&plan)?;

    Some(Plan {
        name: plan.text(1),
        description: plan.text(3),
        skills,
    })
}

/// A whole plan and a request that changes its skills both have the skills in field 2.
fn read_skills(fields: &Fields) -> Option<Vec<(i64, i64)>> {
    let mut skills = Vec::new();

    for skill in fields.messages(2)? {
        let skill_type = skill.message(1)?;
        skills.push((skill_type.number(1) as i64, skill.number(2) as i64));
    }

    Some(skills)
}

fn write_plan(plan: &Plan) -> Vec<u8> {
    let mut message = Message::new().bytes(1, plan.name.as_bytes());

    for (type_id, level) in &plan.skills {
        let skill_type = Message::new().number(1, *type_id as u64).finish();
        let skill = Message::new()
            .bytes(1, &skill_type)
            .number(2, *level as u64);

        message = message.bytes(2, &skill.finish());
    }

    message.bytes(3, plan.description.as_bytes()).finish()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::players::Login;
    use crate::services::tests::{ACCOUNT_ID, create_character, server};

    /// A server with Bob's character, and its ID.
    pub fn bob() -> (Server, i64) {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        (server, id)
    }

    pub fn play(server: &Server, character_id: i64) -> Login<'_> {
        let login = server.players.log_in(ACCOUNT_ID, 1);
        login.set_character(Some(character_id));
        login
    }

    pub fn ask(server: &Server, character_id: i64, wanted: &str, body: &[u8]) -> Answer {
        let envelope = super::super::requests::tests::envelope(&format!("{PREFIX}{wanted}"), body);
        let mut request = Request::read(&envelope).unwrap();
        request.character_id = character_id as u64;

        answer(wanted, &request, server)
    }

    pub fn done(answer: Answer) -> Fields {
        match answer {
            Answer::Done(body) => Fields::read(&body).unwrap(),
            other => panic!("expected an answer, got {other:?}"),
        }
    }

    pub fn rower() -> Plan {
        Plan {
            name: "Rower".to_string(),
            description: "For long trips".to_string(),
            skills: vec![(102, 4), (102, 5)],
        }
    }

    pub fn create_plan(server: &Server, character_id: i64, plan: &Plan) -> Answer {
        let body = Message::new().bytes(1, &write_plan(plan)).finish();
        ask(server, character_id, "CreateRequest", &body)
    }

    fn load_plan(server: &Server, character_id: i64, id: &[u8]) -> Plan {
        let found = done(ask(server, character_id, "GetRequest", &write_id(id)));
        read_plan(&found).unwrap()
    }

    #[test]
    fn a_created_plan_can_be_loaded() {
        let (server, bob) = bob();
        let _login = play(&server, bob);

        let id = read_id(&done(create_plan(&server, bob, &rower())));
        assert_eq!(id.len(), ID_BYTES);

        let all = done(ask(&server, bob, "GetAllRequest", b""));
        let all = all.messages(1).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].bytes(1), id);

        assert_eq!(load_plan(&server, bob, &id), rower());
    }

    #[test]
    fn a_plan_can_be_changed_and_deleted() {
        let (server, bob) = bob();
        let _login = play(&server, bob);
        let id = read_id(&done(create_plan(&server, bob, &rower())));
        let plan = Message::new().bytes(1, &id).finish();

        let name = Message::new().bytes(1, &plan).bytes(2, b"Sailor").finish();
        done(ask(&server, bob, "SetNameRequest", &name));

        // An empty description isn't sent
        done(ask(&server, bob, "SetDescriptionRequest", &write_id(&id)));

        let sailing = Message::new().number(1, 103).finish();
        let skill = Message::new().bytes(1, &sailing).number(2, 1).finish();
        let skills = Message::new().bytes(1, &plan).bytes(2, &skill).finish();
        done(ask(&server, bob, "SetSkillRequirementsRequest", &skills));

        let changed = Plan {
            name: "Sailor".to_string(),
            description: String::new(),
            skills: vec![(103, 1)],
        };

        assert_eq!(load_plan(&server, bob, &id), changed);

        done(ask(&server, bob, "DeleteRequest", &write_id(&id)));
        let gone = ask(&server, bob, "GetRequest", &write_id(&id));
        assert_eq!(gone, Answer::Failed(NOT_FOUND));
    }

    #[test]
    fn a_plan_over_the_limits_is_refused() {
        let (server, bob) = bob();
        let _login = play(&server, bob);

        let mut long_name = rower();
        long_name.name = "é".repeat(LONGEST_NAME + 1);

        let mut long_description = rower();
        long_description.description = "é".repeat(LONGEST_DESCRIPTION + 1);

        let mut many_skills = rower();
        many_skills.skills = vec![(102, 1); MOST_SKILLS + 1];

        let mut no_level = rower();
        no_level.skills = vec![(102, 0)];

        for plan in [long_name, long_description, many_skills, no_level] {
            let refused = create_plan(&server, bob, &plan);
            assert_eq!(refused, Answer::Failed(INVALID_DATA), "{plan:?}");
        }

        for _ in 0..MOST_PLANS {
            done(create_plan(&server, bob, &rower()));
        }

        let refused = create_plan(&server, bob, &rower());
        assert_eq!(refused, Answer::Failed(INVALID_DATA));
    }

    #[test]
    fn only_a_character_in_the_game_has_plans() {
        let (server, bob) = bob();
        let login = play(&server, bob);
        let id = read_id(&done(create_plan(&server, bob, &rower())));
        drop(login);

        let refused = ask(&server, bob, "DeleteRequest", &write_id(&id));
        assert_eq!(refused, Answer::Failed(BAD_REQUEST));

        let _login = play(&server, bob);
        assert_eq!(load_plan(&server, bob, &id), rower());
    }

    #[test]
    fn the_tracked_plan_is_saved() {
        let (server, bob) = bob();
        let active = || read_id(&done(ask(&server, bob, "GetActiveRequest", b"")));

        // Answered before the character is in the game
        assert_eq!(active(), NO_PLAN);

        let login = play(&server, bob);
        let id = [7; ID_BYTES];
        done(ask(&server, bob, "SetActiveRequest", &write_id(&id)));
        drop(login);
        assert_eq!(active(), id);

        let _login = play(&server, bob);
        let refused = ask(&server, bob, "SetActiveRequest", b"");
        assert_eq!(refused, Answer::Failed(BAD_REQUEST));
        assert_eq!(active(), id);

        done(ask(&server, bob, "SetActiveRequest", &write_id(&NO_PLAN)));
        assert_eq!(active(), NO_PLAN);
    }
}
