//! Works out stats: what skills add, and what the stats of a ship and its modules are. EVE calls
//! this dogma.
//!
//! Nothing here reads a database or talks to a client. It only needs the game data and the
//! levels of the character's skills.

mod calculate;
mod ship;
mod skills;
mod stacking;

pub use crate::ship::{Fitted, ModuleStats, Stats, stats};
pub use crate::skills::{Bonus, Levels, all_bonuses, trained_bonuses};

/// Effects in this category always apply, even when the module they're on is offline.
const ALWAYS: i64 = 0;

/// Effects in this category apply while the module is online.
const WHILE_ONLINE: i64 = 4;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use static_data::{
        AttributeRule, Attributes, Effect, Group, ItemType, Modifier, Owner, StaticData, Target,
    };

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
        let attributes = stats(DINGHY, &[], &levels, &game_data()).ship;

        // 15% more shield, and 30% more cargo
        assert_eq!(attributes[&SHIELD].round(), 230.0);
        assert_eq!(attributes[&HULL_BONUS], 30.0);
        assert_eq!(attributes[&CAPACITY], 130.0);
        assert_eq!(attributes[&4], 80.0);
    }

    const BALLAST: i64 = 110;
    const CANNON: i64 = 111;
    const CANNONBALL: i64 = 112;

    const SPEED: i64 = 37;
    const SHIELD_BONUS: i64 = 72;
    const SPEED_BONUS: i64 = 20;
    const DAMAGE_BONUS: i64 = 600;
    const RANGE: i64 = 54;
    const RANGE_BONUS: i64 = 120;

    /// Ballast gives 50 shield while it's online, and always makes the ship 10% slower. It also
    /// makes everything in the group of cannons do 20% more damage. Cannons need Rowing, and
    /// so do cannonballs, which halve the range of their cannon.
    fn armed() -> StaticData {
        let mut data = game_data();

        for (id, category_id) in [(20, 7), (21, 7), (22, 8)] {
            let group = Group {
                id,
                category_id,
                name: format!("group {id}"),
                published: true,
            };

            data.groups.insert(id, group);
        }

        for (id, group_id) in [(BALLAST, 20), (CANNON, 21), (CANNONBALL, 22)] {
            data.types.insert(id, item_type(id, group_id, 0.0));
        }

        let speed = AttributeRule {
            default: 0.0,
            stacks: false,
            highest_id: None,
            lowest_id: None,
        };

        data.attribute_rules.insert(SPEED, speed);

        let dinghy = data.attributes.get_mut(&DINGHY).unwrap();
        dinghy.insert(SPEED, 100.0);

        let skill = ROWING as f64;
        let ballast = [
            (SHIELD_BONUS, 50.0),
            (SPEED_BONUS, -10.0),
            (DAMAGE_BONUS, 20.0),
        ];

        let cannon = [(182, skill), (DAMAGE, 10.0), (RANGE, 1000.0)];
        let cannonball = [(182, skill), (DAMAGE, 40.0), (RANGE_BONUS, 0.5)];

        data.attributes.insert(BALLAST, Attributes::from(ballast));
        data.attributes.insert(CANNON, Attributes::from(cannon));
        data.attributes
            .insert(CANNONBALL, Attributes::from(cannonball));

        let cannons = Target::FittedGroup(21);

        let effects = [
            (
                20,
                4,
                (Owner::Ship, Target::Itself, SHIELD, SHIELD_BONUS, 2),
            ),
            (21, 0, (Owner::Ship, Target::Itself, SPEED, SPEED_BONUS, 6)),
            (22, 4, (Owner::Ship, cannons, DAMAGE, DAMAGE_BONUS, 6)),
            (23, 0, (Owner::Other, Target::Itself, RANGE, RANGE_BONUS, 4)),
        ];

        for (id, category_id, modifier) in effects {
            data.effects.insert(id, effect(id, category_id, modifier));
        }

        data.type_effects.insert(BALLAST, vec![20, 21, 22]);
        data.type_effects.insert(CANNONBALL, vec![23]);
        data
    }

    fn fitted(type_id: i64, online: bool, ammo: Option<i64>) -> Fitted {
        Fitted {
            type_id,
            online,
            ammo,
        }
    }

    #[test]
    fn modules_change_the_ship() {
        let online = fitted(BALLAST, true, None);
        let offline = fitted(BALLAST, false, None);

        // Whether they're online, the shield, and the speed. The second one slows the ship by
        // 8.69% instead of 10%
        let cases = [
            (vec![], 200.0, 100.0),
            (vec![online.clone()], 250.0, 90.0),
            (vec![offline.clone()], 200.0, 90.0),
            (vec![online, offline], 250.0, 82.18),
        ];

        for (modules, shield, speed) in cases {
            let ship = stats(DINGHY, &modules, &Levels::new(), &armed()).ship;

            assert_eq!(ship[&SHIELD], shield);
            assert_eq!((ship[&SPEED] * 100.0).round(), speed * 100.0);
        }
    }

    #[test]
    fn modules_change_each_other_and_ammo_its_module() {
        let modules = [
            fitted(CANNON, true, Some(CANNONBALL)),
            fitted(BALLAST, true, None),
            fitted(CANNON, true, None),
        ];

        let levels = Levels::from([(ROWING, 2)]);
        let stats = stats(DINGHY, &modules, &levels, &armed());

        let loaded = &stats.modules[0];
        let empty = &stats.modules[2];

        assert_eq!(
            (loaded.module[&DAMAGE], loaded.module[&RANGE]),
            (12.0, 500.0)
        );
        assert_eq!(
            (empty.module[&DAMAGE], empty.module[&RANGE]),
            (12.0, 1000.0)
        );

        // Rowing's damage is only for the ammo: the character owns it, and the ship has the rest
        let ammo = loaded.ammo.as_ref().unwrap();

        assert_eq!(ammo[&DAMAGE].round(), 44.0);
        assert_eq!(empty.ammo, None);
        assert_eq!(stats.modules[1].module[&SHIELD_BONUS], 50.0);
    }
}
