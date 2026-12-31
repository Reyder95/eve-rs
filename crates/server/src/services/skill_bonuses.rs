//! What the character's skills change, for the client. It works out everything else about stats by
//! itself.

use dogma::{Bonus, Levels};
use static_data::{Owner, StaticData, Target};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::services::values::{instance, key_val, text};

const CLASS: &str = "eve.common.script.dogma.effect.BrainEffect";

/// A version number, then the lists of bonuses.
pub fn all(character: &Character, levels: &Levels, game_data: &StaticData) -> PyValue {
    let mut fields = vec![PyValue::PyInteger(0)];
    fields.extend(lists(character, levels, game_data));

    PyValue::PyTuple(fields)
}

/// Three lists of bonuses: for the character, the ship and structures.
pub fn lists(character: &Character, levels: &Levels, game_data: &StaticData) -> Vec<PyValue> {
    let mut for_character = Vec::new();
    let mut for_ship = Vec::new();
    let mut for_structures = Vec::new();

    for bonus in dogma::all_bonuses(levels, game_data) {
        match bonus.owner {
            Owner::Character => for_character.push(row(&bonus, character.id)),
            Owner::Ship => {
                if let Some(ship_id) = character.ship_id {
                    for_ship.push(row(&bonus, ship_id));
                }
            }
            Owner::Structure => {
                // The client uses these on the structure the character controls, whatever the ID
                for_structures.push(row(&bonus, character.id));
            }
            Owner::Item | Owner::Target | Owner::Other => {}
        }
    }

    vec![
        PyValue::PyList(for_character),
        PyValue::PyList(for_ship),
        PyValue::PyList(for_structures),
    ]
}

fn row(bonus: &Bonus, owner_id: i64) -> PyValue {
    // The client's short names for what a bonus is for, and the group or skill it needs
    let (kind, needs) = match bonus.target {
        Target::Itself => ("M", None),
        Target::Fitted => ("L", None),
        Target::FittedGroup(group_id) => ("LG", Some(group_id)),
        Target::FittedWithSkill(skill_id) => ("LRS", skill_id),
        Target::OwnedWithSkill(skill_id) => ("ORS", skill_id),
    };

    let mut extras = Vec::new();

    if let Some(id) = needs {
        extras.push(PyValue::PyInteger(id));
    }

    let kind = text(kind);
    let extras = PyValue::PyTuple(extras);
    let owner_id = PyValue::PyInteger(owner_id);
    let attribute_id = PyValue::PyInteger(bonus.attribute_id);
    let operation = PyValue::PyInteger(bonus.operation);
    let skill_id = PyValue::PyInteger(bonus.skill_id);

    // The client's class reads the skill from the attribute the bonus comes from
    let skill = key_val(vec![("typeID", skill_id.clone())]);
    let source = key_val(vec![("invItem", skill)]);

    let arguments = vec![
        source,
        owner_id.clone(),
        kind.clone(),
        attribute_id.clone(),
        operation.clone(),
        extras.clone(),
    ];

    let fields = vec![
        (text("fromAttrib"), PyValue::PyNone),
        (text("value"), PyValue::PyFloat(bonus.value)),
        (text("toItemID"), owner_id),
        (text("modifierType"), kind),
        (text("toAttribID"), attribute_id),
        (text("operation"), operation),
        (text("extras"), extras),
        (text("skills"), PyValue::PyList(vec![skill_id])),
    ];

    instance(CLASS, arguments, fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bonus_has_the_clients_names() {
        let bonus = Bonus {
            skill_id: 102,
            owner: Owner::Ship,
            target: Target::FittedWithSkill(Some(103)),
            attribute_id: 51,
            operation: 6,
            value: -10.0,
        };

        let row = row(&bonus, 7);
        assert_eq!(wire::decode(&wire::encode(&row)).unwrap(), row);

        let row = row.to_string();

        let fields = "{b\"fromAttrib\": None, b\"value\": -10.0, b\"toItemID\": 7, \
            b\"modifierType\": b\"LRS\", b\"toAttribID\": 51, b\"operation\": 6, \
            b\"extras\": (103,), b\"skills\": [102]}";

        assert!(row.contains(CLASS), "{row}");
        assert!(row.contains(fields), "{row}");
    }
}
