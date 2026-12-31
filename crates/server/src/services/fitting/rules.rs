//! Whether a module can go on a ship with what's already fitted. Slots and skills are checked
//! elsewhere.

use static_data::{Attributes, ItemType, StaticData};

use crate::items::Item;
use crate::services::dogma::{type_attributes, value};
use crate::services::fitting::slots::has_effect;
use crate::services::inventory::places::{Problem, refused};

/// The effects of modules that take up a hardpoint, with the ship's attribute for how many it
/// has.
const TURRET: (i64, i64) = (42, 102);
const LAUNCHER: (i64, i64) = (40, 101);

const RIG_SIZE: i64 = 1547;
const CALIBRATION: i64 = 1132;
const CALIBRATION_COST: i64 = 1153;

const MOST_OF_GROUP: i64 = 1544;
const MOST_OF_TYPE: i64 = 2431;

/// The attributes for the groups and types of ship a module is made for. A module without any of
/// them goes on every ship.
const SHIP_GROUPS: [i64; 20] = [
    1298, 1299, 1300, 1301, 1872, 1879, 1880, 1881, 2065, 2396, 2476, 2477, 2478, 2479, 2480, 2481,
    2482, 2483, 2484, 2485,
];

const SHIP_TYPES: [i64; 13] = [
    1302, 1303, 1304, 1305, 1380, 1944, 2103, 2463, 2486, 2487, 2488, 2758, 5948,
];

/// `fitted` is every other module on the ship.
pub fn check(
    module: &ItemType,
    ship: &ItemType,
    fitted: &[Item],
    game_data: &StaticData,
) -> Result<(), Problem> {
    let module_attributes = type_attributes(module.id, game_data);
    let ship_attributes = type_attributes(ship.id, game_data);

    if !is_made_for(&module_attributes, ship) {
        return Err(refused("This module can't be fitted to this ship."));
    }

    check_hardpoints(module, &ship_attributes, fitted, game_data)?;
    check_rig(&module_attributes, &ship_attributes, fitted, game_data)?;
    check_most(module, &module_attributes, fitted, game_data)
}

fn is_made_for(module: &Attributes, ship: &ItemType) -> bool {
    let mut limited = false;

    for (attributes, id) in [
        (SHIP_GROUPS.as_slice(), ship.group_id),
        (SHIP_TYPES.as_slice(), ship.id),
    ] {
        for attribute in attributes {
            let allowed = value(module, *attribute) as i64;

            if allowed == 0 {
                continue;
            }

            if allowed == id {
                return true;
            }

            limited = true;
        }
    }

    !limited
}

fn check_hardpoints(
    module: &ItemType,
    ship: &Attributes,
    fitted: &[Item],
    game_data: &StaticData,
) -> Result<(), Problem> {
    let kinds = [
        (TURRET, "This ship has no free turret hardpoints."),
        (LAUNCHER, "This ship has no free launcher hardpoints."),
    ];

    for ((effect, attribute), reason) in kinds {
        if !has_effect(module.id, effect, game_data) {
            continue;
        }

        let mut used = 0;

        for other in fitted {
            if has_effect(other.type_id, effect, game_data) {
                used += 1;
            }
        }

        if used >= value(ship, attribute) as i64 {
            return Err(refused(reason));
        }
    }

    Ok(())
}

/// Only rigs have a size and cost calibration, so this allows every other module.
fn check_rig(
    module: &Attributes,
    ship: &Attributes,
    fitted: &[Item],
    game_data: &StaticData,
) -> Result<(), Problem> {
    let size = value(module, RIG_SIZE);

    if size != 0.0 && size != value(ship, RIG_SIZE) {
        return Err(refused("This rig is for ships of another size."));
    }

    let cost = value(module, CALIBRATION_COST);
    let mut used = 0.0;

    for other in fitted {
        let attributes = type_attributes(other.type_id, game_data);
        used += value(&attributes, CALIBRATION_COST);
    }

    if cost > 0.0 && used + cost > value(ship, CALIBRATION) {
        return Err(refused("This ship doesn't have enough calibration left."));
    }

    Ok(())
}

/// Some modules only work a few at a time, by their group or type.
fn check_most(
    module: &ItemType,
    attributes: &Attributes,
    fitted: &[Item],
    game_data: &StaticData,
) -> Result<(), Problem> {
    let mut same_group = 0;
    let mut same_type = 0;

    for other in fitted {
        if other.type_id == module.id {
            same_type += 1;
        }

        let other_type = match game_data.types.get(&other.type_id) {
            Some(other_type) => other_type,
            None => continue,
        };

        if other_type.group_id == module.group_id {
            same_group += 1;
        }
    }

    for (attribute, count) in [(MOST_OF_GROUP, same_group), (MOST_OF_TYPE, same_type)] {
        let most = value(attributes, attribute) as i64;

        if most > 0 && count >= most {
            return Err(refused("This ship can't have more modules of this kind."));
        }
    }

    Ok(())
}
