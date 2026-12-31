//! The stats of a ship with nothing fitted.

use static_data::{Attributes, Owner, StaticData, Target};

use crate::calculate::{self, Amount, Change};
use crate::skills::{Levels, always_on, trained_bonuses};

const MASS: i64 = 4;
const CAPACITY: i64 = 38;
const VOLUME: i64 = 161;
const RADIUS: i64 = 162;

/// The ship's stats after the character's skills, and after the bonuses of the ship itself.
pub fn ship_attributes(type_id: i64, levels: &Levels, game_data: &StaticData) -> Attributes {
    let base = base_attributes(type_id, game_data);
    let mut changes = Vec::new();

    for bonus in trained_bonuses(levels, game_data) {
        if bonus.owner == Owner::Ship && bonus.target == Target::Itself {
            changes.push(Change {
                attribute_id: bonus.attribute_id,
                operation: bonus.operation,
                amount: Amount::Fixed(bonus.value),
            });
        }
    }

    for effect in always_on(type_id, game_data) {
        for modifier in &effect.modifiers {
            let on_ship = modifier.owner == Owner::Ship || modifier.owner == Owner::Item;

            if on_ship && modifier.target == Target::Itself {
                changes.push(Change {
                    attribute_id: modifier.attribute_id,
                    operation: modifier.operation,
                    amount: Amount::Attribute(modifier.source_id),
                });
            }
        }
    }

    calculate::apply(&base, changes)
}

/// The type's stats, and the ones the game data keeps elsewhere.
fn base_attributes(type_id: i64, game_data: &StaticData) -> Attributes {
    let mut attributes = match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes.clone(),
        None => Attributes::new(),
    };

    if let Some(ship_type) = game_data.types.get(&type_id) {
        attributes.insert(MASS, ship_type.mass);
        attributes.insert(CAPACITY, ship_type.capacity);
        attributes.insert(VOLUME, ship_type.volume);
        attributes.insert(RADIUS, ship_type.radius);
    }

    attributes
}
