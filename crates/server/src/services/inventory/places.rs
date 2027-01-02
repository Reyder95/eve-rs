//! What every change to items has to check: whose they are, whether they're in reach, and whether
//! they fit.

use rusqlite::Connection;
use static_data::{ItemType, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::skills;
use crate::items::{self, Change, Item};
use crate::services::dogma::{type_attributes, value};
use crate::services::inventory::bays::{self, FRIGATE_ESCAPE_BAY_FLAG, Kind};
use crate::services::inventory::containers::{contents_flag, is_container};
use crate::services::values::argument;
use crate::services::{Answer, fitting};

const SHIP_CATEGORY: i64 = 6;

/// The attribute for the size of a ship's cargo hold.
const CARGO_CAPACITY: i64 = 38;

/// The client sends this instead of a flag for "anywhere in there".
const NO_FLAG: i64 = 0;

/// How far over its capacity a hold can be, since adding up volumes isn't exact.
const VOLUME_ROUNDING: f64 = 0.000001;

/// Why items can't be changed.
#[derive(Debug)]
pub enum Problem {
    Refused(String),
    /// The room that's left, and how much the items take up. Both in cubic metres.
    NoSpace {
        available: f64,
        volume: f64,
    },
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Problem {
    fn from(error: rusqlite::Error) -> Self {
        Problem::Database(error)
    }
}

pub fn refused(reason: &str) -> Problem {
    Problem::Refused(reason.to_string())
}

/// The answer for calls where the client only needs to know what changed.
pub fn changed(result: Result<Vec<Change>, Problem>) -> Answer {
    match result {
        Ok(changes) => Answer::Changed {
            result: PyValue::PyNone,
            changes,
        },
        Err(problem) => refusal(problem),
    }
}

pub fn refusal(problem: Problem) -> Answer {
    match problem {
        Problem::Refused(reason) => Answer::Refused(reason),
        Problem::NoSpace { available, volume } => Answer::NoSpace { available, volume },
        Problem::Database(error) => {
            println!("Couldn't change items: {error}");
            Answer::Refused("The server couldn't change these items.".to_string())
        }
    }
}

/// A list of item IDs in a call's arguments. None if it's anything else.
pub fn item_ids(args: &PyValue, index: usize) -> Option<Vec<i64>> {
    let values = match argument(args, index) {
        Some(PyValue::PyList(values)) => values,
        _ => return None,
    };

    let mut ids = Vec::new();

    for value in values {
        match value {
            PyValue::PyInteger(id) => ids.push(*id),
            _ => return None,
        }
    }

    Some(ids)
}

/// Where items are kept.
pub struct Place {
    pub id: i64,
    pub flag_id: i64,
    /// In cubic metres. None for a hangar, which has no limit, and for a frigate escape bay, which
    /// holds one ship of any size.
    pub capacity: Option<f64>,
}

impl Place {
    pub fn holds(&self, item: &Item) -> bool {
        item.location_id == self.id && item.flag_id == self.flag_id
    }

    /// Refuses items that don't belong there, such as minerals in a fuel bay.
    pub fn check_takes(&self, item_type: &ItemType, game_data: &StaticData) -> Result<(), Problem> {
        let in_container = matches!(self.flag_id, items::CONTAINER_FLAG | items::UNLOCKED_FLAG);

        if in_container && is_container(item_type) {
            return Err(refused("Containers can't be put in other containers."));
        }

        let Some(bay) = bays::find(self.flag_id) else {
            return Ok(());
        };

        if (bay.takes)(&kind_of(item_type, game_data)?) {
            Ok(())
        } else {
            let name = &item_type.name;
            Err(Problem::Refused(format!(
                "{name} can't be put in this bay."
            )))
        }
    }
}

pub fn find_place(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place_id: i64,
    flag: Option<i64>,
) -> Result<Place, Problem> {
    let flag = flag.unwrap_or(NO_FLAG);

    if place_id == character.station_id {
        return match flag {
            NO_FLAG | items::HANGAR_FLAG => Ok(Place {
                id: place_id,
                flag_id: items::HANGAR_FLAG,
                capacity: None,
            }),
            _ => Err(refused("Items can't be put there yet.")),
        };
    }

    let ship = find_item(database, character, place_id)?;
    let ship_type = type_of(&ship, game_data)?;

    if is_container(ship_type) {
        return inside_container(&ship, ship_type, flag);
    }

    if !ship.assembled || !is_ship(ship_type, game_data) {
        return Err(refused("Items can't be put there yet."));
    }

    if ship.location_id != character.station_id {
        return Err(refused("This ship has to be in the hangar."));
    }

    if matches!(flag, NO_FLAG | items::CARGO_FLAG) {
        let size = ship_type.capacity;
        let capacity = capacity(database, game_data, character, &ship, CARGO_CAPACITY, size)?;

        return Ok(Place {
            id: place_id,
            flag_id: items::CARGO_FLAG,
            capacity: Some(capacity),
        });
    }

    let Some(bay) = bays::find(flag) else {
        return Err(refused("Items can't be put there yet."));
    };

    let size = value(&type_attributes(ship_type.id, game_data), bay.capacity_id);

    if size <= 0.0 {
        return Err(refused("This ship doesn't have that bay."));
    }

    if flag == FRIGATE_ESCAPE_BAY_FLAG {
        return Ok(Place {
            id: place_id,
            flag_id: flag,
            capacity: None,
        });
    }

    let capacity = capacity(database, game_data, character, &ship, bay.capacity_id, size)?;

    Ok(Place {
        id: place_id,
        flag_id: flag,
        capacity: Some(capacity),
    })
}

fn inside_container(
    container: &Item,
    container_type: &ItemType,
    flag: i64,
) -> Result<Place, Problem> {
    if !container.assembled {
        return Err(refused("This container has to be assembled first."));
    }

    let contents_flag = contents_flag(container_type);

    if flag != NO_FLAG && flag != contents_flag {
        return Err(refused("Items can't be put there yet."));
    }

    Ok(Place {
        id: container.id,
        flag_id: contents_flag,
        capacity: Some(container_type.capacity),
    })
}

/// The size of a ship's cargo hold or bay, from its attribute and its size without any bonuses.
/// Skills and modules only count for the ship the character is in. The client shows the others
/// without them.
fn capacity(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ship: &Item,
    capacity_id: i64,
    size: f64,
) -> Result<f64, Problem> {
    if character.ship_id != Some(ship.id) {
        return Ok(size);
    }

    let levels = skills::levels(database, character.id)?;
    let modules = fitting::modules(database, ship)?;
    let stats = fitting::stats::stats(ship, &modules, &levels, game_data);

    Ok(stats.ship.get(&capacity_id).copied().unwrap_or(size))
}

/// An item of the character's that they can reach: in their station, or in a ship or container
/// there.
pub fn find_item(database: &Connection, character: &Character, id: i64) -> Result<Item, Problem> {
    let item = match items::find(database, id)? {
        Some(item) => item,
        None => return Err(refused("This item doesn't exist.")),
    };

    if item.owner_id != character.id {
        return Err(refused("This item belongs to someone else."));
    }

    let mut location_id = item.location_id;

    // The deepest an item can be is in a container in a ship, or in a ship in another one's bay
    for _ in 0..2 {
        if location_id == character.station_id {
            break;
        }

        let Some(holder) = items::find(database, location_id)? else {
            break;
        };

        location_id = holder.location_id;
    }

    if location_id == character.station_id {
        Ok(item)
    } else {
        Err(refused("This item is somewhere else."))
    }
}

/// Whether the place can hold what's in it, after items with this much volume were moved in.
pub fn check_room(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
    added_volume: f64,
) -> Result<(), Problem> {
    let left = match room_left(database, game_data, character, place)? {
        Some(left) => left,
        None => return Ok(()),
    };

    if added_volume > 0.0 && left < -VOLUME_ROUNDING {
        return Err(Problem::NoSpace {
            available: rounded((left + added_volume).max(0.0)),
            volume: rounded(added_volume),
        });
    }

    Ok(())
}

/// A volume without the tiny remainder that adding up volumes can leave.
fn rounded(volume: f64) -> f64 {
    (volume * 1_000_000.0).round() / 1_000_000.0
}

/// In cubic metres. None for a hangar, which has no limit.
fn room_left(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
) -> Result<Option<f64>, Problem> {
    let capacity = match place.capacity {
        Some(capacity) => capacity,
        None => return Ok(None),
    };

    let mut used = 0.0;

    for item in items::in_location(database, place.id, character.id)? {
        if place.holds(&item) {
            let item_type = type_of(&item, game_data)?;
            used += unit_volume(&item, item_type) * item.quantity as f64;
        }
    }

    Ok(Some(capacity - used))
}

/// How many more items of this volume the place has room for.
pub fn how_many_fit(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
    volume: f64,
) -> Result<i64, Problem> {
    let left = match room_left(database, game_data, character, place)? {
        Some(left) => left,
        None => return Ok(i64::MAX),
    };

    if volume <= 0.0 {
        return Ok(i64::MAX);
    }

    Ok(((left + VOLUME_ROUNDING) / volume) as i64)
}

pub fn unit_volume(item: &Item, item_type: &ItemType) -> f64 {
    if item.assembled {
        item_type.volume
    } else {
        item_type.packaged_volume
    }
}

pub fn type_of<'a>(item: &Item, game_data: &'a StaticData) -> Result<&'a ItemType, Problem> {
    match game_data.types.get(&item.type_id) {
        Some(item_type) => Ok(item_type),
        None => Err(refused("This item's type doesn't exist.")),
    }
}

pub fn kind_of(item_type: &ItemType, game_data: &StaticData) -> Result<Kind, Problem> {
    let Some(group) = game_data.groups.get(&item_type.group_id) else {
        return Err(refused("This item's group doesn't exist."));
    };

    Ok(Kind {
        category: group.category_id,
        group: group.id,
        type_id: item_type.id,
    })
}

pub fn is_ship(item_type: &ItemType, game_data: &StaticData) -> bool {
    match game_data.groups.get(&item_type.group_id) {
        Some(group) => group.category_id == SHIP_CATEGORY,
        None => false,
    }
}
