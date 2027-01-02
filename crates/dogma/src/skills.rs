//! What a character's skills change about their ship and everything else.

use std::collections::HashMap;

use static_data::{Attributes, Effect, Owner, StaticData, Target};

use crate::ALWAYS;
use crate::calculate::{self, Amount, Change, MULTIPLY, MULTIPLY_FIRST, Stat};

const SKILL_CATEGORY: i64 = 16;
const SKILL_LEVEL: i64 = 280;

/// Works out the level from the skill points. The level is already known here.
const LEVEL_FROM_POINTS: i64 = 132;

/// The level of each skill the character has, by its type ID.
pub type Levels = HashMap<i64, i64>;

/// One thing a skill changes. Its target always has a skill ID where one can go.
#[derive(Debug, Clone, PartialEq)]
pub struct Bonus {
    /// The skill it comes from.
    pub skill_id: i64,
    pub owner: Owner,
    pub target: Target,
    pub attribute_id: i64,
    pub operation: i64,
    pub value: f64,
}

/// The bonuses of the skills the character has.
pub fn trained_bonuses(levels: &Levels, game_data: &StaticData) -> Vec<Bonus> {
    let mut skill_ids: Vec<i64> = levels.keys().copied().collect();
    skill_ids.sort();

    let mut bonuses = Vec::new();

    for skill_id in skill_ids {
        bonuses.extend(skill_bonuses(skill_id, levels[&skill_id], game_data));
    }

    bonuses
}

/// The bonuses of every skill in the game, including the ones the character doesn't have. Ships
/// list their bonuses for one level, so a skill without a level has to take them away.
///
/// This goes through every type in the game. `trained_bonuses` is enough for a ship the character
/// can fly.
pub fn all_bonuses(levels: &Levels, game_data: &StaticData) -> Vec<Bonus> {
    let mut skill_ids = Vec::new();

    for item_type in game_data.types.values() {
        let is_skill = match game_data.groups.get(&item_type.group_id) {
            Some(group) => group.category_id == SKILL_CATEGORY,
            None => false,
        };

        if is_skill && item_type.published {
            skill_ids.push(item_type.id);
        }
    }

    skill_ids.sort();

    let mut bonuses = Vec::new();

    for skill_id in skill_ids {
        let level = match levels.get(&skill_id) {
            Some(level) => *level,
            None => 0,
        };

        bonuses.extend(skill_bonuses(skill_id, level, game_data));
    }

    bonuses
}

fn skill_bonuses(skill_id: i64, level: i64, game_data: &StaticData) -> Vec<Bonus> {
    let effects = always_on(skill_id, game_data);
    let attributes = skill_attributes(skill_id, level, &effects, game_data);
    let mut bonuses = Vec::new();

    for effect in effects {
        for modifier in &effect.modifiers {
            if modifier.owner == Owner::Item {
                continue;
            }

            let value = match attributes.get(&modifier.source_id) {
                Some(value) => *value,
                None => continue,
            };

            let multiplies = modifier.operation == MULTIPLY_FIRST || modifier.operation == MULTIPLY;

            // Without a level, only the bonuses that are multiplied by the level matter
            if level == 0 && !(multiplies && modifier.source_id == SKILL_LEVEL) {
                continue;
            }

            let target = match modifier.target {
                Target::FittedWithSkill(None) => Target::FittedWithSkill(Some(skill_id)),
                Target::OwnedWithSkill(None) => Target::OwnedWithSkill(Some(skill_id)),
                target => target,
            };

            bonuses.push(Bonus {
                skill_id,
                owner: modifier.owner,
                target,
                attribute_id: modifier.attribute_id,
                operation: modifier.operation,
                value,
            });
        }
    }

    bonuses
}

/// The type's effects that always apply.
pub fn always_on(type_id: i64, game_data: &StaticData) -> Vec<&Effect> {
    effects_in(type_id, ALWAYS, game_data)
}

/// The type's effects in one category.
pub fn effects_in(type_id: i64, category_id: i64, game_data: &StaticData) -> Vec<&Effect> {
    let effect_ids = match game_data.type_effects.get(&type_id) {
        Some(effect_ids) => effect_ids,
        None => return Vec::new(),
    };

    let mut effects = Vec::new();

    for effect_id in effect_ids {
        let effect = match game_data.effects.get(effect_id) {
            Some(effect) => effect,
            None => continue,
        };

        if effect.category_id == category_id && effect.id != LEVEL_FROM_POINTS {
            effects.push(effect);
        }
    }

    effects
}

/// The skill's own attributes. A skill says how much it gives for one level, and has an effect on
/// itself that multiplies that by its level.
fn skill_attributes(
    skill_id: i64,
    level: i64,
    effects: &[&Effect],
    game_data: &StaticData,
) -> Attributes {
    let mut base = match game_data.attributes.get(&skill_id) {
        Some(attributes) => attributes.clone(),
        None => Attributes::new(),
    };

    base.insert(SKILL_LEVEL, level as f64);

    let mut changes = Vec::new();

    for effect in effects {
        for modifier in &effect.modifiers {
            if modifier.owner == Owner::Item && modifier.target == Target::Itself {
                changes.push(Change {
                    stat: Stat {
                        item: 0,
                        attribute_id: modifier.attribute_id,
                    },
                    operation: modifier.operation,
                    amount: Amount::Stat(Stat {
                        item: 0,
                        attribute_id: modifier.source_id,
                    }),
                    in_full: true,
                });
            }
        }
    }

    calculate::apply(&[base], changes, &game_data.attribute_rules).remove(0)
}
