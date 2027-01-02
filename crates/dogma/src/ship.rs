//! The stats of a ship, its modules and their ammo.
//!
//! What modules do while they're active isn't included. Neither is what a ship or its modules
//! change about the character, such as how many drones they can use.

use static_data::{Attributes, Effect, Owner, StaticData, Target};

use crate::WHILE_ONLINE;
use crate::calculate::{self, Amount, Change, Stat};
use crate::skills::{Levels, always_on, effects_in, trained_bonuses};

const MASS: i64 = 4;
const CAPACITY: i64 = 38;
const VOLUME: i64 = 161;
const RADIUS: i64 = 162;

/// The attributes for the skills it takes to use a type.
const REQUIRED_SKILLS: [i64; 6] = [182, 183, 184, 1285, 1289, 1290];

/// Changes from ships, ammo, skills, implants and subsystems always count in full.
const IN_FULL_CATEGORIES: [i64; 5] = [6, 8, 16, 20, 32];

/// The ship is always the first item.
const SHIP: usize = 0;

/// A module on the ship.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub type_id: i64,
    pub online: bool,
    /// The type of its ammo.
    pub ammo: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub ship: Attributes,
    /// In the same order as the modules.
    pub modules: Vec<ModuleStats>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleStats {
    pub module: Attributes,
    pub ammo: Option<Attributes>,
}

/// The ship, a module or ammo.
struct Part {
    type_id: i64,
    group_id: Option<i64>,
    category_id: Option<i64>,
    /// What it takes to use it.
    skill_ids: Vec<i64>,
    online: bool,
    /// The ammo of a module, or the module of ammo.
    other: Option<usize>,
}

/// The stats after the character's skills, and after what the ship, its modules and their ammo
/// change.
pub fn stats(
    ship_type_id: i64,
    modules: &[Fitted],
    levels: &Levels,
    game_data: &StaticData,
) -> Stats {
    let parts = parts(ship_type_id, modules, game_data);
    let mut base = Vec::new();

    for (index, part) in parts.iter().enumerate() {
        if index == SHIP {
            base.push(ship_base(part.type_id, game_data));
        } else {
            base.push(type_base(part.type_id, game_data));
        }
    }

    let mut changes = skill_changes(&parts, levels, game_data);

    for index in 0..parts.len() {
        changes.extend(part_changes(&parts, index, game_data));
    }

    let mut results = calculate::apply(&base, changes, &game_data.attribute_rules).into_iter();
    let ship = results.next().unwrap_or_default();
    let mut module_stats = Vec::new();

    for module in modules {
        let attributes = results.next().unwrap_or_default();

        let ammo = match module.ammo {
            Some(_) => results.next(),
            None => None,
        };

        module_stats.push(ModuleStats {
            module: attributes,
            ammo,
        });
    }

    Stats {
        ship,
        modules: module_stats,
    }
}

/// The ship, then each module, followed by its ammo if it has any.
fn parts(ship_type_id: i64, modules: &[Fitted], game_data: &StaticData) -> Vec<Part> {
    let mut parts = vec![part(ship_type_id, game_data)];

    for module in modules {
        let index = parts.len();

        let mut fitted = part(module.type_id, game_data);
        fitted.online = module.online;

        let ammo = match module.ammo {
            Some(ammo_type_id) => {
                fitted.other = Some(index + 1);

                let mut ammo = part(ammo_type_id, game_data);
                ammo.other = Some(index);
                Some(ammo)
            }
            None => None,
        };

        parts.push(fitted);
        parts.extend(ammo);
    }

    parts
}

fn part(type_id: i64, game_data: &StaticData) -> Part {
    let mut group_id = None;
    let mut category_id = None;

    if let Some(item_type) = game_data.types.get(&type_id) {
        group_id = Some(item_type.group_id);

        if let Some(group) = game_data.groups.get(&item_type.group_id) {
            category_id = Some(group.category_id);
        }
    }

    let mut skill_ids = Vec::new();

    if let Some(attributes) = game_data.attributes.get(&type_id) {
        for required in REQUIRED_SKILLS {
            if let Some(skill_id) = attributes.get(&required) {
                skill_ids.push(*skill_id as i64);
            }
        }
    }

    Part {
        type_id,
        group_id,
        category_id,
        skill_ids,
        online: false,
        other: None,
    }
}

fn skill_changes(parts: &[Part], levels: &Levels, game_data: &StaticData) -> Vec<Change> {
    let mut changes = Vec::new();

    for bonus in trained_bonuses(levels, game_data) {
        for item in targets(parts, SHIP, bonus.owner, bonus.target) {
            changes.push(Change {
                stat: Stat {
                    item,
                    attribute_id: bonus.attribute_id,
                },
                operation: bonus.operation,
                amount: Amount::Fixed(bonus.value),
                in_full: true,
            });
        }
    }

    changes
}

/// What one part changes about the ship, the other parts and itself.
fn part_changes(parts: &[Part], index: usize, game_data: &StaticData) -> Vec<Change> {
    let part = &parts[index];

    let in_full = match part.category_id {
        Some(category_id) => IN_FULL_CATEGORIES.contains(&category_id),
        None => false,
    };

    let mut changes = Vec::new();

    for effect in working_effects(part, game_data) {
        for modifier in &effect.modifiers {
            for item in targets(parts, index, modifier.owner, modifier.target) {
                changes.push(Change {
                    stat: Stat {
                        item,
                        attribute_id: modifier.attribute_id,
                    },
                    operation: modifier.operation,
                    amount: Amount::Stat(Stat {
                        item: index,
                        attribute_id: modifier.source_id,
                    }),
                    in_full,
                });
            }
        }
    }

    changes
}

fn working_effects<'a>(part: &Part, game_data: &'a StaticData) -> Vec<&'a Effect> {
    let mut effects = always_on(part.type_id, game_data);

    if part.online {
        effects.extend(effects_in(part.type_id, WHILE_ONLINE, game_data));
    }

    effects
}

/// The parts that a change from the one at `source` is for.
fn targets(parts: &[Part], source: usize, owner: Owner, target: Target) -> Vec<usize> {
    let mut found = Vec::new();

    match (owner, target) {
        (Owner::Item, Target::Itself) => found.push(source),
        (Owner::Ship, Target::Itself) => found.push(SHIP),
        (Owner::Other, Target::Itself) => found.extend(parts[source].other),
        (Owner::Ship, _) => {
            for (index, part) in parts.iter().enumerate() {
                if index != SHIP && fits(part, target) {
                    found.push(index);
                }
            }
        }
        // For what the character uses with the ship: ammo, and drones later
        (Owner::Character, Target::OwnedWithSkill(_)) => {
            for (index, part) in parts.iter().enumerate() {
                if is_ammo(parts, index) && fits(part, target) {
                    found.push(index);
                }
            }
        }
        _ => {}
    }

    found
}

fn fits(part: &Part, target: Target) -> bool {
    match target {
        Target::Itself => false,
        Target::Fitted => true,
        Target::FittedGroup(group_id) => part.group_id == Some(group_id),
        Target::FittedWithSkill(Some(skill_id)) | Target::OwnedWithSkill(Some(skill_id)) => {
            part.skill_ids.contains(&skill_id)
        }
        Target::FittedWithSkill(None) | Target::OwnedWithSkill(None) => false,
    }
}

/// Ammo always comes right after its module.
fn is_ammo(parts: &[Part], index: usize) -> bool {
    match parts[index].other {
        Some(other) => other < index,
        None => false,
    }
}

/// The type's stats, and the ones the game data keeps elsewhere.
fn ship_base(type_id: i64, game_data: &StaticData) -> Attributes {
    let mut attributes = type_base(type_id, game_data);

    if let Some(ship_type) = game_data.types.get(&type_id) {
        attributes.insert(MASS, ship_type.mass);
        attributes.insert(CAPACITY, ship_type.capacity);
        attributes.insert(VOLUME, ship_type.volume);
        attributes.insert(RADIUS, ship_type.radius);
    }

    attributes
}

fn type_base(type_id: i64, game_data: &StaticData) -> Attributes {
    match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes.clone(),
        None => Attributes::new(),
    }
}
