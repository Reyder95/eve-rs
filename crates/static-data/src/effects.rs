//! What types change about other stats, such as a skill that adds to a ship's shield. EVE calls
//! these effects.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::StaticData;

pub const TABLES: &str = "
    CREATE TABLE effects (
        id INTEGER PRIMARY KEY,
        category_id INTEGER NOT NULL,
        name TEXT NOT NULL
    );
    CREATE TABLE modifiers (
        effect_id INTEGER NOT NULL REFERENCES effects (id),
        position INTEGER NOT NULL,
        owner TEXT NOT NULL,
        target TEXT NOT NULL,
        target_id INTEGER,
        attribute_id INTEGER NOT NULL,
        source_id INTEGER NOT NULL,
        operation INTEGER NOT NULL,
        PRIMARY KEY (effect_id, position)
    ) WITHOUT ROWID;
    CREATE TABLE type_effects (
        type_id INTEGER NOT NULL REFERENCES types (id),
        effect_id INTEGER NOT NULL REFERENCES effects (id),
        PRIMARY KEY (type_id, effect_id)
    ) WITHOUT ROWID;";

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub id: i64,
    /// When it applies. 0 is always, and the others wait for a module to be online or active.
    pub category_id: i64,
    pub name: String,
    pub modifiers: Vec<Modifier>,
}

/// One change to one stat.
#[derive(Debug, Clone, PartialEq)]
pub struct Modifier {
    pub owner: Owner,
    pub target: Target,
    /// The attribute that changes.
    pub attribute_id: i64,
    /// The attribute that says by how much. It's on the item with the effect.
    pub source_id: i64,
    /// How the two are combined, by the game's own number for it.
    pub operation: i64,
}

/// Whose stats change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Owner {
    /// The item with the effect.
    Item,
    Character,
    Ship,
    Structure,
    /// What a module is used on.
    Target,
    /// The ammunition in a module, or the module that ammunition is in.
    Other,
}

/// Which stats of the owner's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Itself,
    /// Everything fitted to it.
    Fitted,
    /// What's fitted to it from one group.
    FittedGroup(i64),
    /// What's fitted to it and needs this skill. None is the skill with the effect.
    FittedWithSkill(Option<i64>),
    /// What the character owns and needs this skill, such as drones. None is the skill with the
    /// effect.
    OwnedWithSkill(Option<i64>),
}

impl Owner {
    fn name(self) -> &'static str {
        match self {
            Owner::Item => "item",
            Owner::Character => "character",
            Owner::Ship => "ship",
            Owner::Structure => "structure",
            Owner::Target => "target",
            Owner::Other => "other",
        }
    }

    fn from_name(name: &str) -> Option<Owner> {
        match name {
            "item" => Some(Owner::Item),
            "character" => Some(Owner::Character),
            "ship" => Some(Owner::Ship),
            "structure" => Some(Owner::Structure),
            "target" => Some(Owner::Target),
            "other" => Some(Owner::Other),
            _ => None,
        }
    }
}

impl Target {
    /// The name and ID that go in the table.
    fn parts(self) -> (&'static str, Option<i64>) {
        match self {
            Target::Itself => ("itself", None),
            Target::Fitted => ("fitted", None),
            Target::FittedGroup(id) => ("fitted group", Some(id)),
            Target::FittedWithSkill(id) => ("fitted with skill", id),
            Target::OwnedWithSkill(id) => ("owned with skill", id),
        }
    }

    fn from_parts(name: &str, id: Option<i64>) -> Option<Target> {
        match (name, id) {
            ("itself", _) => Some(Target::Itself),
            ("fitted", _) => Some(Target::Fitted),
            ("fitted group", Some(id)) => Some(Target::FittedGroup(id)),
            ("fitted with skill", id) => Some(Target::FittedWithSkill(id)),
            ("owned with skill", id) => Some(Target::OwnedWithSkill(id)),
            _ => None,
        }
    }
}

pub fn fill(database: &Connection, data: &StaticData) -> rusqlite::Result<()> {
    let query = "INSERT INTO effects (id, category_id, name) VALUES (?1, ?2, ?3)";
    let mut insert_effect = database.prepare(query)?;

    let query = "INSERT INTO modifiers
        (effect_id, position, owner, target, target_id, attribute_id, source_id, operation)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

    let mut insert_modifier = database.prepare(query)?;

    for effect in data.effects.values() {
        insert_effect.execute((effect.id, effect.category_id, &effect.name))?;

        for (position, modifier) in effect.modifiers.iter().enumerate() {
            let (target, target_id) = modifier.target.parts();

            insert_modifier.execute((
                effect.id,
                position as i64,
                modifier.owner.name(),
                target,
                target_id,
                modifier.attribute_id,
                modifier.source_id,
                modifier.operation,
            ))?;
        }
    }

    let query = "INSERT INTO type_effects (type_id, effect_id) VALUES (?1, ?2)";
    let mut insert_type = database.prepare(query)?;

    for (type_id, effect_ids) in &data.type_effects {
        for effect_id in effect_ids {
            insert_type.execute((type_id, effect_id))?;
        }
    }

    Ok(())
}

pub fn read(database: &Connection) -> rusqlite::Result<HashMap<i64, Effect>> {
    let mut query = database.prepare("SELECT id, category_id, name FROM effects")?;
    let mut rows = query.query([])?;
    let mut effects = HashMap::new();

    while let Some(row) = rows.next()? {
        let effect = Effect {
            id: row.get(0)?,
            category_id: row.get(1)?,
            name: row.get(2)?,
            modifiers: Vec::new(),
        };

        effects.insert(effect.id, effect);
    }

    let query = "SELECT effect_id, owner, target, target_id, attribute_id, source_id, operation
        FROM modifiers ORDER BY effect_id, position";

    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;

    while let Some(row) = rows.next()? {
        let effect_id: i64 = row.get(0)?;
        let owner: String = row.get(1)?;
        let target: String = row.get(2)?;

        let owner = match Owner::from_name(&owner) {
            Some(owner) => owner,
            None => return Err(rusqlite::Error::InvalidColumnName(owner)),
        };

        let target = match Target::from_parts(&target, row.get(3)?) {
            Some(target) => target,
            None => return Err(rusqlite::Error::InvalidColumnName(target)),
        };

        let modifier = Modifier {
            owner,
            target,
            attribute_id: row.get(4)?,
            source_id: row.get(5)?,
            operation: row.get(6)?,
        };

        if let Some(effect) = effects.get_mut(&effect_id) {
            effect.modifiers.push(modifier);
        }
    }

    Ok(effects)
}

/// The effects of each type, by type ID.
pub fn read_types(database: &Connection) -> rusqlite::Result<HashMap<i64, Vec<i64>>> {
    let query = "SELECT type_id, effect_id FROM type_effects ORDER BY type_id, effect_id";
    let mut query = database.prepare(query)?;
    let mut rows = query.query([])?;
    let mut types: HashMap<i64, Vec<i64>> = HashMap::new();

    while let Some(row) = rows.next()? {
        types.entry(row.get(0)?).or_default().push(row.get(1)?);
    }

    Ok(types)
}
