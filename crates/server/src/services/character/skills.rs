//! The character's skills.

use static_data::StaticData;
use wire::{DbType, PyValue};

use crate::characters::skills::{self, Skill};
use crate::characters::training;
use crate::client::Server;
use crate::packet::Call;
use crate::services::character::skill_queue;
use crate::services::values::{empty_table, key_val, text};
use crate::services::{Answer, Caller};

const HISTORY_COLUMNS: &[(&str, DbType)] = &[
    ("logDate", DbType::FileTime),
    ("eventTypeID", DbType::I2),
    ("skillTypeID", DbType::I4),
    ("relativePoints", DbType::I4),
    ("absolutePoints", DbType::I4),
];

/// The place a skill is in its character.
const SKILL_FLAG: i64 = 7;
const SKILL_CATEGORY: i64 = 16;

/// 2100-01-01 on EVE's clock. Attributes can't be remapped yet, and the client offers it without
/// a date in the future.
const NEXT_REMAP: i64 = 157_469_184_000_000_000;

/// Answers for `skillMgr2` and `expertSystemMgr`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetMySkillHandler" => skill_handler(caller),
        "GetSkills" => all_skills(caller, server),
        "GetAllSkills" => all_skills(caller, server),
        "GetBoosters" => Answer::Result(PyValue::PyDict(vec![])),
        "GetImplants" => Answer::Result(PyValue::PyDict(vec![])),
        "GetAttributes" => Answer::Result(attributes(server)),
        "GetRespecInfo" => Answer::Result(remaps()),
        // Skills lent for a while, by the type ID of what lent them
        "GetMyExpertSystems" => Answer::Result(PyValue::PyDict(vec![])),
        "GetFreeSkillPoints" => Answer::Result(PyValue::PyInteger(0)),
        "GetSkillQueueAndFreePoints" => skill_queue::queue_and_free_points(caller, server),
        "SaveNewQueue" => skill_queue::save(call, caller, server),
        "AbortTraining" => skill_queue::pause(caller, server),
        "GetSkillHistory" => Answer::Result(empty_table(HISTORY_COLUMNS)),
        // Skills trained recently, with the points each gained. The Ship Tree marks the ships they
        // unlocked
        "GetSkillChangesForISIS" => Answer::Result(PyValue::PyList(vec![])),
        // Skills that finished training while the player was away
        "CheckAndSendNotifications" => Answer::Result(PyValue::PyList(vec![])),
        _ => Answer::Unhandled,
    }
}

fn all_skills(caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let skills = match skills::for_character(&server.lock_database(), character.id) {
        Ok(skills) => skills,
        Err(error) => {
            println!("Couldn't load the skills of {}: {error}", character.name);
            return Answer::Refused("The server couldn't load your skills.".to_string());
        }
    };

    Answer::Result(skill_entries(character.id, &skills, &server.game_data))
}

/// Each skill by its type ID.
pub fn skill_entries(character_id: i64, skills: &[Skill], game_data: &StaticData) -> PyValue {
    let mut entries = Vec::new();

    for skill in skills {
        let entry = skill_entry(character_id, skill, game_data);
        entries.push((PyValue::PyInteger(skill.type_id), entry));
    }

    PyValue::PyDict(entries)
}

/// The client's own class for a skill: its type, level, points and rank, then one more field
/// that's None in the recording. After those comes the skill as an item.
fn skill_entry(character_id: i64, skill: &Skill, game_data: &StaticData) -> PyValue {
    let mut group_id = 0;
    let mut group_name = "";

    if let Some(skill_type) = game_data.types.get(&skill.type_id) {
        group_id = skill_type.group_id;
    }

    if let Some(group) = game_data.groups.get(&group_id) {
        group_name = &group.name;
    }

    let fields = PyValue::PyTuple(vec![
        PyValue::PyInteger(skill.type_id),
        PyValue::PyInteger(skill.level),
        PyValue::PyInteger(skill.points),
        PyValue::PyInteger(skills::rank(skill.type_id, game_data)),
        PyValue::PyNone,
    ]);

    // Skills aren't saved as items, so the ID is made from the character's and the skill's
    let item_id = character_id * 1_000_000 + skill.type_id;

    let item = PyValue::PyDict(vec![
        (text("itemID"), PyValue::PyInteger(item_id)),
        (text("ownerID"), PyValue::PyInteger(character_id)),
        (text("locationID"), PyValue::PyInteger(character_id)),
        (text("flagID"), PyValue::PyInteger(SKILL_FLAG)),
        (text("groupID"), PyValue::PyInteger(group_id)),
        (text("categoryID"), PyValue::PyInteger(SKILL_CATEGORY)),
        (text("groupName"), text(group_name)),
        (text("published"), PyValue::PyBool(true)),
        (text("inTraining"), PyValue::PyBool(false)),
    ]);

    let class = "characterskills.common.character_skill_entry.CharacterSkillEntry";
    let header = PyValue::PyTuple(vec![PyValue::PyToken(class.to_string()), fields, item]);

    PyValue::PyObjectEx {
        is_ex2: false,
        header: Box::new(header),
        list: Vec::new(),
        dict: Vec::new(),
    }
}

/// Intelligence, memory and so on, which decide how fast skills train. They're integers here when
/// they can be, but not in the character's stats.
fn attributes(server: &Server) -> PyValue {
    let mut attributes = Vec::new();

    for (id, value) in training::attributes_shown(&server.config) {
        let value = if value.fract() == 0.0 {
            PyValue::PyInteger(value as i64)
        } else {
            PyValue::PyFloat(value)
        };

        attributes.push((PyValue::PyInteger(id), value));
    }

    PyValue::PyDict(attributes)
}

/// When the attributes were last remapped and can be again, and the bonus remaps, which don't
/// have to wait for that.
fn remaps() -> PyValue {
    key_val(vec![
        ("freeRespecs", PyValue::PyInteger(0)),
        ("lastRespecDate", PyValue::PyNone),
        ("nextTimedRespec", PyValue::PyInteger(NEXT_REMAP)),
    ])
}

/// Tells the client what to bind for the character's skills. It's called a moniker: the service,
/// a node, what to bind, and one more field that's None in the recording.
fn skill_handler(caller: &Caller) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    let fields = vec![
        text("skillMgr2"),
        PyValue::PyNone,
        PyValue::PyInteger(character.id),
        PyValue::PyNone,
    ];

    Answer::Result(PyValue::PyObject {
        name: "carbon.common.script.net.moniker.Moniker".to_string(),
        args: Box::new(PyValue::PyTuple(fields)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, call_to, caller, server};

    // The recording's #141
    #[test]
    fn the_skill_handler_is_for_the_character() {
        assert_eq!(
            answer_in_game("skillMgr2", "GetMySkillHandler"),
            "carbon.common.script.net.moniker.Moniker((b\"skillMgr2\", None, 90000001, None))"
        );
    }

    #[test]
    fn there_is_no_skill_handler_before_a_character_is_picked() {
        let call = call_to("skillMgr2", "GetMySkillHandler");

        assert_eq!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }

    // Shaped like the recording's #205
    #[test]
    fn the_starting_skills_are_listed() {
        let expected = "{102: ObjectEx1((\
            characterskills.common.character_skill_entry.CharacterSkillEntry, \
            (102, 3, 16000, 2, None), {b\"itemID\": 90000001000102, b\"ownerID\": 90000001, \
            b\"locationID\": 90000001, b\"flagID\": 7, b\"groupID\": 12, b\"categoryID\": 16, \
            b\"groupName\": b\"Boating\", b\"published\": True, b\"inTraining\": False})), \
            103: ObjectEx1((characterskills.common.character_skill_entry.CharacterSkillEntry, \
            (103, 0, 0, 1, None), {b\"itemID\": 90000001000103, b\"ownerID\": 90000001, \
            b\"locationID\": 90000001, b\"flagID\": 7, b\"groupID\": 12, b\"categoryID\": 16, \
            b\"groupName\": b\"Boating\", b\"published\": True, b\"inTraining\": False}))}";

        assert_eq!(answer_in_game("skillMgr2", "GetSkills"), expected);
        assert_eq!(answer_in_game("skillMgr2", "GetAllSkills"), expected);
    }

    // Shaped like the recording's #294 and #296, taken with another character
    #[test]
    fn a_new_character_has_attributes_and_no_implants() {
        assert_eq!(answer_in_game("skillMgr2", "GetImplants"), "{}");

        assert_eq!(
            answer_in_game("skillMgr2", "GetAttributes"),
            "{164: 19, 165: 20, 166: 20, 167: 20, 168: 20}"
        );
    }

    #[test]
    fn the_attributes_include_the_training_speed() {
        let mut server = server();
        server.config.skills.skill_training_speed_mult = 1.5;

        assert_eq!(
            attributes(&server).to_string(),
            "{164: 28.5, 165: 30, 166: 30, 167: 30, 168: 30}"
        );
    }

    #[test]
    fn attributes_cannot_be_remapped() {
        assert_eq!(
            answer_in_game("skillMgr2", "GetRespecInfo"),
            "util.KeyVal({b\"freeRespecs\": 0, b\"lastRespecDate\": None, \
             b\"nextTimedRespec\": 157469184000000000})"
        );
    }

    #[test]
    fn there_are_no_expert_systems() {
        assert_eq!(
            answer_in_game("expertSystemMgr", "GetMyExpertSystems"),
            "{}"
        );
    }

    #[test]
    fn nothing_is_training() {
        assert_eq!(answer_in_game("skillMgr2", "GetFreeSkillPoints"), "0");

        assert_eq!(
            answer_in_game("skillMgr2", "GetSkillQueueAndFreePoints"),
            "([], 0)"
        );

        assert_eq!(answer_in_game("skillMgr2", "GetSkillChangesForISIS"), "[]");
    }
}
