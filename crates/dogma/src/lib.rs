//! Works out stats: what skills add, and what a ship's stats are with them. EVE calls this dogma.
//!
//! Nothing here reads a database or talks to a client. It only needs the game data and the
//! levels of the character's skills.

mod calculate;
mod ship;
mod skills;

pub use crate::ship::ship_attributes;
pub use crate::skills::{Bonus, Levels, all_bonuses, trained_bonuses};

/// Effects in this category always apply. The others wait for a module to be online or active.
const ALWAYS: i64 = 0;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use static_data::{Attributes, Effect, Group, ItemType, Modifier, Owner, StaticData, Target};

    const DINGHY: i64 = 100;
    const ROWING: i64 = 102;

    const CAPACITY: i64 = 38;
    const SHIELD: i64 = 263;
    const LEVEL: i64 = 280;
    const SKILL_BONUS: i64 = 337;
    const HULL_BONUS: i64 = 460;
    const DAMAGE: i64 = 64;

    fn effect(id: i64, category_id: i64, modifier: (Owner, Target, i64, i64, i64)) -> Effect {
        let (owner, target, attribute_id, source_id, operation) = modifier;

        Effect {
            id,
            category_id,
            name: format!("effect {id}"),
            modifiers: vec![Modifier {
                owner,
                target,
                attribute_id,
                source_id,
                operation,
            }],
        }
    }

    fn item_type(id: i64, group_id: i64, capacity: f64) -> ItemType {
        ItemType {
            id,
            group_id,
            name: format!("type {id}"),
            published: true,
            mass: 80.0,
            volume: 6.0,
            packaged_volume: 2.0,
            capacity,
            radius: 3.0,
            portion_size: 1,
            base_price: 1.0,
            market_group_id: None,
        }
    }

    /// Rowing gives 5% shield for each level, 5% damage to what needs it, and makes the
    /// Dinghy's own bonus bigger. That bonus is 10% cargo for each level.
    fn game_data() -> StaticData {
        let mut data = StaticData::default();

        for (id, category_id) in [(10, 6), (12, 16)] {
            let group = Group {
                id,
                category_id,
                name: format!("group {id}"),
                published: true,
            };

            data.groups.insert(id, group);
        }

        data.types.insert(DINGHY, item_type(DINGHY, 10, 100.0));
        data.types.insert(ROWING, item_type(ROWING, 12, 0.0));

        let dinghy = Attributes::from([(SHIELD, 200.0), (HULL_BONUS, 10.0)]);
        let rowing = Attributes::from([(SKILL_BONUS, 5.0)]);

        data.attributes = HashMap::from([(DINGHY, dinghy), (ROWING, rowing)]);

        let effects = [
            (1, 0, (Owner::Item, Target::Itself, SKILL_BONUS, LEVEL, 0)),
            (2, 0, (Owner::Ship, Target::Itself, SHIELD, SKILL_BONUS, 6)),
            (3, 0, (Owner::Ship, Target::Itself, HULL_BONUS, LEVEL, 0)),
            (
                4,
                0,
                (
                    Owner::Character,
                    Target::OwnedWithSkill(None),
                    DAMAGE,
                    SKILL_BONUS,
                    6,
                ),
            ),
            (5, 0, (Owner::Ship, Target::Itself, CAPACITY, HULL_BONUS, 6)),
            // Only while it's active
            (6, 1, (Owner::Ship, Target::Itself, SHIELD, HULL_BONUS, 6)),
        ];

        for (id, category_id, modifier) in effects {
            data.effects.insert(id, effect(id, category_id, modifier));
        }

        data.type_effects = HashMap::from([(DINGHY, vec![5, 6]), (ROWING, vec![1, 2, 3, 4])]);
        data
    }

    fn bonus(owner: Owner, target: Target, attribute_id: i64, operation: i64, value: f64) -> Bonus {
        Bonus {
            skill_id: ROWING,
            owner,
            target,
            attribute_id,
            operation,
            value,
        }
    }

    #[test]
    fn a_skill_gives_its_bonus_for_each_level() {
        let levels = Levels::from([(ROWING, 3)]);
        let needs_rowing = Target::OwnedWithSkill(Some(ROWING));

        let expected = vec![
            bonus(Owner::Ship, Target::Itself, SHIELD, 6, 15.0),
            bonus(Owner::Ship, Target::Itself, HULL_BONUS, 0, 3.0),
            bonus(Owner::Character, needs_rowing, DAMAGE, 6, 15.0),
        ];

        assert_eq!(trained_bonuses(&levels, &game_data()), expected);
        assert_eq!(all_bonuses(&levels, &game_data()), expected);
    }

    #[test]
    fn a_missing_skill_takes_the_ships_bonus_away() {
        let levels = Levels::new();
        let expected = vec![bonus(Owner::Ship, Target::Itself, HULL_BONUS, 0, 0.0)];

        assert_eq!(all_bonuses(&levels, &game_data()), expected);
        assert_eq!(trained_bonuses(&levels, &game_data()), vec![]);
    }

    #[test]
    fn a_ship_has_its_skills_and_its_own_bonuses() {
        let levels = Levels::from([(ROWING, 3)]);
        let attributes = ship_attributes(DINGHY, &levels, &game_data());

        // 15% more shield, and 30% more cargo
        assert_eq!(attributes[&SHIELD].round(), 230.0);
        assert_eq!(attributes[&HULL_BONUS], 30.0);
        assert_eq!(attributes[&CAPACITY], 130.0);
        assert_eq!(attributes[&4], 80.0);
    }
}
