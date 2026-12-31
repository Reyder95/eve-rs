//! The stats of the character and their ship. EVE calls this dogma.
//!
//! Skills and modules are included, but not what modules do while they're active.

use dogma::{Levels, Stats};
use rusqlite::Connection;
use static_data::{Attributes, StaticData};
use wire::{DbType, PyValue};

use crate::characters::saved::Character;
use crate::characters::{skills, training};
use crate::client::Server;
use crate::clock;
use crate::items::{self, Item};
use crate::packet::Call;
use crate::services::character_details::{character_type, integer_or_none};
use crate::services::fitting::{self, Module, ammo, ammo_info, online};
use crate::services::inventory::places::{Problem, find_item, refusal};
use crate::services::inventory::rows::item_row;
use crate::services::values::{argument, columns, integer_at, key_val};
use crate::services::{Answer, Caller, skill_bonuses};

const IS_ONLINE: i64 = 2;
const CAPACITOR_CHARGE: i64 = 18;
const SHIELD_CAPACITY: i64 = 263;
const SHIELD_CHARGE: i64 = 264;
const ARMOR_DAMAGE: i64 = 266;
const CAPACITOR_CAPACITY: i64 = 482;

/// How much the modules in one row of slots heat each other up when they're overloaded.
const HEAT_GENERATION: i64 = 1224;

/// For the high, medium and low slots: the attributes for their heat, the most heat they can
/// have, and how fast it goes away.
const HEAT: [(i64, i64, i64); 3] = [(1175, 1178, 1179), (1176, 1199, 1196), (1177, 1200, 1198)];

/// What a new character has: charisma, intelligence, memory, perception and willpower.
pub const NEW_CHARACTER: [(i64, f64); 5] = [
    (164, 19.0),
    (165, 20.0),
    (166, 20.0),
    (167, 20.0),
    (168, 20.0),
];

const STATE_COLUMNS: &[(&str, DbType)] = &[
    ("instanceID", DbType::I8),
    ("online", DbType::Bool),
    ("damage", DbType::R8),
    ("charge", DbType::R8),
    ("skillPoints", DbType::I4),
    ("armorDamage", DbType::R8),
    ("shieldCharge", DbType::R8),
    ("incapacitated", DbType::Bool),
];

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::Unhandled,
    };

    match call.method.as_str() {
        "GetAllInfo" => all_info(call, character, server),
        "ItemGetInfo" => one_item(call, character, server),
        "SetModuleOnline" => online::set_module(call, character, server, true),
        "TakeModuleOffline" => online::set_module(call, character, server, false),
        "LoadAmmo" => ammo::load_ammo(call, character, server),
        "UnloadAmmo" => ammo::unload_ammo(call, character, server),
        _ => Answer::Unhandled,
    }
}

/// Everything the client needs to work out stats by itself. It says whether it wants the
/// character's too, which it does when it enters the game but not when it changes places.
fn all_info(call: &Call, character: &Character, server: &Server) -> Answer {
    let (ship, modules, levels) = match ship_and_levels(character, server) {
        Ok(found) => found,
        Err(error) => {
            println!("Couldn't load the ship of {}: {error}", character.id);
            return Answer::Refused("The server couldn't load your ship.".to_string());
        }
    };

    let nothing = PyValue::PyDict(vec![]);
    let game_data = &server.game_data;

    let character_info = match argument(&call.args, 0) {
        Some(PyValue::PyBool(true)) => character_info(character, &levels, server),
        _ => nothing.clone(),
    };

    let mut ship_info = Vec::new();
    let mut ship_state = state(character, None, &modules);

    if let Some(ship) = &ship {
        let stats = undamaged(ship, &modules, &levels, game_data);

        ship_info = ship_and_modules(ship, &modules, &stats, game_data);
        ship_state = state(character, Some((ship, &stats)), &modules);
    }

    Answer::Result(key_val(vec![
        ("systemWideEffectsOnShip", nothing.clone()),
        ("shipModifiedCharAttribs", PyValue::PyNone),
        ("structureInfo", nothing.clone()),
        ("locationInfo", nothing),
        ("shipInfo", PyValue::PyDict(ship_info)),
        ("activeShipID", integer_or_none(character.ship_id)),
        ("shipState", ship_state),
        ("charInfo", character_info),
    ]))
}

/// The ship, each module and their ammo, with their stats.
fn ship_and_modules(
    ship: &Item,
    modules: &[Module],
    stats: &Stats,
    game_data: &StaticData,
) -> Vec<(PyValue, PyValue)> {
    let info = item_info(ship, &stats.ship, Vec::new(), game_data);
    let mut infos = vec![(PyValue::PyInteger(ship.id), info)];

    for (module, module_stats) in modules.iter().zip(&stats.modules) {
        let id = PyValue::PyInteger(module.item.id);
        let info = module_info(module, module_stats.module.clone(), game_data);
        infos.push((id, info));

        if let (Some(ammo), Some(attributes)) = (&module.ammo, &module_stats.ammo) {
            infos.push((ammo_info::key(ammo), ammo_info::info(ammo, attributes)));
        }
    }

    infos
}

/// The ship the character is in, its modules, and the levels of the character's skills.
pub fn ship_and_levels(
    character: &Character,
    server: &Server,
) -> rusqlite::Result<(Option<Item>, Vec<Module>, Levels)> {
    let database = server.lock_database();
    let levels = skills::levels(&database, character.id)?;

    let ship = match character.ship_id {
        Some(ship_id) => items::find(&database, ship_id)?,
        None => None,
    };

    let modules = match &ship {
        Some(ship) => fitting::modules(&database, ship)?,
        None => Vec::new(),
    };

    Ok((ship, modules, levels))
}

/// One module and its stats: (item). The client asks for each one that's fitted while it's
/// running.
fn one_item(call: &Call, character: &Character, server: &Server) -> Answer {
    let item_id = match integer_at(&call.args, 0) {
        Some(item_id) => item_id,
        None => return Answer::Unhandled,
    };

    let found = find_module(
        &server.lock_database(),
        &server.game_data,
        character,
        item_id,
    );

    match found {
        Ok((module, attributes)) => {
            Answer::Result(module_info(&module, attributes, &server.game_data))
        }
        Err(problem) => refusal(problem),
    }
}

/// The module and its stats. An item that isn't fitted has the stats of its type.
fn find_module(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    item_id: i64,
) -> Result<(Module, Attributes), Problem> {
    let item = find_item(database, character, item_id)?;

    if let Some(ship) = items::find(database, item.location_id)? {
        let modules = fitting::modules(database, &ship)?;
        let levels = skills::levels(database, character.id)?;
        let stats = fitting::stats::stats(&ship, &modules, &levels, game_data);

        for (module, module_stats) in modules.into_iter().zip(stats.modules) {
            if module.item.id == item_id {
                return Ok((module, module_stats.module));
            }
        }
    }

    let attributes = type_attributes(item.type_id, game_data);

    let module = Module {
        item,
        online: false,
        ammo: None,
    };

    Ok((module, attributes))
}

/// The stats of the ship and its modules. Ships are always undamaged for now, with a full shield
/// and capacitor.
pub fn undamaged(
    ship: &Item,
    modules: &[Module],
    levels: &Levels,
    game_data: &StaticData,
) -> Stats {
    let mut stats = fitting::stats::stats(ship, modules, levels, game_data);
    let attributes = &mut stats.ship;

    let shield = value(attributes, SHIELD_CAPACITY);
    let capacitor = value(attributes, CAPACITOR_CAPACITY);

    attributes.insert(SHIELD_CHARGE, shield);
    attributes.insert(CAPACITOR_CHARGE, capacitor);
    attributes.insert(ARMOR_DAMAGE, 0.0);

    stats
}

pub fn type_attributes(type_id: i64, game_data: &StaticData) -> Attributes {
    match game_data.attributes.get(&type_id) {
        Some(attributes) => attributes.clone(),
        None => Attributes::new(),
    }
}

/// One of the stats, or 0 if the type doesn't have it.
pub fn value(attributes: &Attributes, id: i64) -> f64 {
    match attributes.get(&id) {
        Some(value) => *value,
        None => 0.0,
    }
}

/// The character as an item, followed by what their skills change.
fn character_info(character: &Character, levels: &Levels, server: &Server) -> PyValue {
    let game_data = &server.game_data;

    let location_id = match character.ship_id {
        Some(ship_id) => ship_id,
        None => character.station_id,
    };

    let item = Item {
        id: character.id,
        type_id: character_type(character.bloodline_id),
        owner_id: character.id,
        location_id,
        flag_id: items::PILOT_FLAG,
        quantity: 1,
        assembled: true,
    };

    let mut attributes = type_attributes(item.type_id, game_data);
    attributes.extend(training::attributes_shown(&server.config));

    let info = item_info(&item, &attributes, Vec::new(), game_data);
    let bonuses = skill_bonuses::all(character, levels, game_data);

    PyValue::PyTuple(vec![by_id(character.id, info), bonuses])
}

fn module_info(module: &Module, attributes: Attributes, game_data: &StaticData) -> PyValue {
    let item = &module.item;
    let mut attributes = attributes;
    let mut effects = Vec::new();

    attributes.insert(IS_ONLINE, f64::from(module.online));

    if module.online {
        // The module, its owner and its ship, no target or ammunition, no area, the effect, when
        // it started, and that it goes on until it's stopped
        let effect = PyValue::PyList(vec![
            PyValue::PyInteger(item.id),
            PyValue::PyInteger(item.owner_id),
            PyValue::PyInteger(item.location_id),
            PyValue::PyNone,
            PyValue::PyNone,
            PyValue::PyList(vec![]),
            PyValue::PyInteger(online::ONLINE),
            PyValue::PyInteger(clock::now()),
            PyValue::PyInteger(-1),
            PyValue::PyInteger(1),
        ]);

        effects.push((PyValue::PyInteger(online::ONLINE), effect));
    }

    item_info(item, &attributes, effects, game_data)
}

/// One item, its stats and its active effects.
fn item_info(
    item: &Item,
    attributes: &Attributes,
    effects: Vec<(PyValue, PyValue)>,
    game_data: &StaticData,
) -> PyValue {
    let now = PyValue::PyInteger(clock::now());
    let mut values = Vec::new();

    for (id, value) in attributes {
        values.push((PyValue::PyInteger(*id), PyValue::PyFloat(*value)));
    }

    key_val(vec![
        ("itemID", PyValue::PyInteger(item.id)),
        ("invItem", item_row(item, game_data)),
        ("activeEffects", PyValue::PyDict(effects)),
        ("time", now.clone()),
        ("attributes", PyValue::PyDict(values)),
        ("wallclockTime", now),
    ])
}

/// The damage and charge of the ship, its modules and the character, the ammunition in the
/// modules, a dict that's empty in the recording, and the heat of the ship's slots.
pub fn state(character: &Character, ship: Option<(&Item, &Stats)>, modules: &[Module]) -> PyValue {
    let mut states = vec![(
        PyValue::PyInteger(character.id),
        state_row(character.id, false, 0.0, 0.0),
    )];

    let mut loaded = Vec::new();

    for module in modules {
        let id = module.item.id;
        let row = state_row(id, module.online, 0.0, 0.0);
        states.push((PyValue::PyInteger(id), row));

        if let Some(ammo) = &module.ammo {
            let flag = PyValue::PyInteger(ammo.flag_id);
            loaded.push((flag, ammo_info::quantity_row(ammo)));
        }
    }

    let mut ammunition = PyValue::PyDict(vec![]);
    let mut heat = PyValue::PyDict(vec![]);

    if let Some((ship, stats)) = ship {
        let capacitor = value(&stats.ship, CAPACITOR_CHARGE);
        let shield = value(&stats.ship, SHIELD_CHARGE);

        states.push((
            PyValue::PyInteger(ship.id),
            state_row(ship.id, false, capacitor, shield),
        ));

        ammunition = by_id(ship.id, PyValue::PyDict(loaded));
        heat = slot_heat(&stats.ship);
    }

    PyValue::PyTuple(vec![
        PyValue::PyDict(states),
        ammunition,
        PyValue::PyDict(vec![]),
        heat,
    ])
}

fn state_row(id: i64, online: bool, capacitor: f64, shield: f64) -> PyValue {
    PyValue::PyPackedRow {
        columns: columns(STATE_COLUMNS),
        virtual_columns: Vec::new(),
        values: vec![
            PyValue::PyInteger(id),
            PyValue::PyBool(online),
            PyValue::PyFloat(0.0),
            PyValue::PyFloat(capacitor),
            PyValue::PyInteger(0),
            PyValue::PyFloat(0.0),
            PyValue::PyFloat(shield),
            PyValue::PyBool(false),
        ],
    }
}

/// Each row of slots with its heat, the most it can have, the heat coming in, how much modules
/// heat each other up, how fast the heat goes away, and when this was the case.
fn slot_heat(attributes: &Attributes) -> PyValue {
    let mut slots = Vec::new();

    for (heat, capacity, cooling) in HEAT {
        let state = PyValue::PyTuple(vec![
            PyValue::PyFloat(0.0),
            PyValue::PyFloat(value(attributes, capacity)),
            PyValue::PyInteger(0),
            PyValue::PyFloat(value(attributes, HEAT_GENERATION)),
            PyValue::PyFloat(value(attributes, cooling)),
            PyValue::PyInteger(clock::now()),
        ]);

        slots.push((PyValue::PyInteger(heat), state));
    }

    PyValue::PyDict(slots)
}

/// A dict with one thing in it.
fn by_id(id: i64, value: PyValue) -> PyValue {
    PyValue::PyDict(vec![(PyValue::PyInteger(id), value)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, call_to};
    use static_data::{Effect, Modifier, Owner, Target};

    fn ask(with_character: bool) -> String {
        let (server, caller) = bob_in_game();
        ask_server(&server, &caller, with_character)
    }

    fn ask_server(server: &Server, caller: &Caller, with_character: bool) -> String {
        let call = Call {
            args: PyValue::PyTuple(vec![
                PyValue::PyBool(with_character),
                PyValue::PyBool(true),
                PyValue::PyNone,
            ]),
            ..call_to("dogmaIM", "GetAllInfo")
        };

        let answer = match super::call(&call, caller, server) {
            Answer::Result(answer) => answer,
            other => panic!("expected a result, got {other:?}"),
        };

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
        answer.to_string()
    }

    // The three below are shaped like the recording's #86
    #[test]
    fn the_ship_has_its_stats() {
        let answer = ask(true);

        let start = "util.KeyVal({b\"systemWideEffectsOnShip\": {}, \
            b\"shipModifiedCharAttribs\": None, b\"structureInfo\": {}, b\"locationInfo\": {}, \
            b\"shipInfo\": {1000000000001: util.KeyVal({b\"itemID\": 1000000000001, \
            b\"invItem\": Row(itemID=1000000000001, typeID=100,";

        // Mass, capacitor, cargo, turrets, volume, radius, shield twice, armor damage, capacitor
        let attributes = "b\"attributes\": {4: 80.5, 18: 125.0, 38: 1.5, 102: 2.0, 161: 6.0, \
            162: 3.0, 263: 175.0, 264: 175.0, 266: 0.0, 482: 125.0}";

        assert!(answer.starts_with(start), "{answer}");
        assert!(answer.contains(attributes), "{answer}");
        assert!(answer.contains("b\"activeShipID\": 1000000000001"));
    }

    #[test]
    fn the_ship_is_undamaged() {
        let state = "1000000000001: Row(instanceID=1000000000001, online=False, damage=0.0, \
            charge=125.0, skillPoints=0, armorDamage=0.0, shieldCharge=175.0, \
            incapacitated=False)}, {1000000000001: {}}, {}, {1175: (0.0, ";

        let answer = ask(true);

        assert!(answer.contains(state), "{answer}");
    }

    #[test]
    fn the_character_is_in_the_ship() {
        let item = "b\"charInfo\": ({90000001: util.KeyVal({b\"itemID\": 90000001, \
            b\"invItem\": Row(itemID=90000001, typeID=1386, ownerID=90000001, \
            locationID=1000000000001, flagID=57, quantity=-1,";

        let answer = ask(true);

        assert!(answer.contains(item), "{answer}");
        assert!(answer.contains("{164: 19.0, 165: 20.0, 166: 20.0,"));
        assert!(answer.ends_with("}, (0, [], [], []))})"), "{answer}");
    }

    #[test]
    fn a_skill_changes_the_ship() {
        let (mut server, caller) = bob_in_game();

        // Bob has Rowing at level 3, which now multiplies the shield by its level
        let modifier = Modifier {
            owner: Owner::Ship,
            target: Target::Itself,
            attribute_id: SHIELD_CAPACITY,
            source_id: 280,
            operation: 0,
        };

        let effect = Effect {
            id: 1,
            category_id: 0,
            name: "rowing".to_string(),
            modifiers: vec![modifier],
        };

        server.game_data.effects.insert(1, effect);
        server.game_data.type_effects.insert(102, vec![1]);

        let answer = ask_server(&server, &caller, true);

        assert!(answer.contains("263: 525.0, 264: 525.0"), "{answer}");
        assert!(answer.contains("shieldCharge=525.0"), "{answer}");
        assert!(answer.contains("b\"value\": 3.0, b\"toItemID\": 1000000000001"));
    }

    #[test]
    fn the_character_is_left_out_when_not_asked_for() {
        let answer = ask(false);

        assert!(answer.ends_with("b\"charInfo\": {}})"), "{answer}");
    }
}
