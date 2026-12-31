//! What types change about other stats. The SDE calls them dogma effects.

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::{Effect, Modifier, Owner, Target};
use zip::ZipArchive;

use crate::read_lines;

const DAMAGE_MULTIPLIER_BONUS: i64 = 292;
const RATE_OF_FIRE_BONUS: i64 = 293;
const CLOAKING_DELAY_BONUS: i64 = 619;

/// Adds a percentage.
const PERCENT: i64 = 6;

/// The skill effects the SDE lists without what they do, because the client has code for them.
/// Each one is for what needs the skill it's on: whose stats change, which attribute, and the
/// one that says by how much.
const MISSING: [(i64, Owner, i64, i64); 7] = [
    // Missiles: EM, explosive, thermal and kinetic damage
    (660, Owner::Character, 114, DAMAGE_MULTIPLIER_BONUS),
    (661, Owner::Character, 116, DAMAGE_MULTIPLIER_BONUS),
    (662, Owner::Character, 118, DAMAGE_MULTIPLIER_BONUS),
    (668, Owner::Character, 117, DAMAGE_MULTIPLIER_BONUS),
    // The damage of drones
    (1730, Owner::Character, 64, DAMAGE_MULTIPLIER_BONUS),
    // The time between shots
    (1851, Owner::Ship, 51, RATE_OF_FIRE_BONUS),
    // The wait before targeting after a cloak
    (848, Owner::Ship, 560, CLOAKING_DELAY_BONUS),
];

#[derive(Deserialize)]
struct EffectLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "effectCategoryID")]
    category_id: i64,
    name: String,
    #[serde(rename = "modifierInfo", default)]
    modifiers: Vec<ModifierLine>,
}

#[derive(Deserialize)]
struct ModifierLine {
    func: String,
    domain: String,
    #[serde(rename = "modifiedAttributeID")]
    attribute_id: Option<i64>,
    #[serde(rename = "modifyingAttributeID")]
    source_id: Option<i64>,
    operation: Option<i64>,
    #[serde(rename = "groupID")]
    group_id: Option<i64>,
    #[serde(rename = "skillTypeID")]
    skill_id: Option<i64>,
}

pub fn read<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<HashMap<i64, Effect>, String> {
    let lines: Vec<EffectLine> = read_lines(archive, "dogmaEffects.jsonl")?;
    let mut effects = HashMap::new();

    for line in lines {
        let mut modifiers = Vec::new();

        for modifier in &line.modifiers {
            // This stops another effect instead of changing a stat, which isn't used yet
            if modifier.func == "EffectStopper" {
                continue;
            }

            match read_modifier(modifier) {
                Some(modifier) => modifiers.push(modifier),
                None => {
                    return Err(format!(
                        "effect {} in the SDE has an unknown modifier: {} on {}",
                        line.id, modifier.func, modifier.domain
                    ));
                }
            }
        }

        if modifiers.is_empty() {
            modifiers = missing(line.id);
        }

        let effect = Effect {
            id: line.id,
            category_id: line.category_id,
            name: line.name,
            modifiers,
        };

        effects.insert(effect.id, effect);
    }

    Ok(effects)
}

/// None if it isn't one the server knows.
fn read_modifier(line: &ModifierLine) -> Option<Modifier> {
    let owner = match line.domain.as_str() {
        "itemID" => Owner::Item,
        "charID" => Owner::Character,
        "shipID" => Owner::Ship,
        "structureID" => Owner::Structure,
        "targetID" => Owner::Target,
        "otherID" => Owner::Other,
        _ => return None,
    };

    let target = match (line.func.as_str(), line.group_id, line.skill_id) {
        ("ItemModifier", _, _) => Target::Itself,
        ("LocationModifier", _, _) => Target::Fitted,
        ("LocationGroupModifier", Some(id), _) => Target::FittedGroup(id),
        ("LocationRequiredSkillModifier", _, Some(id)) => Target::FittedWithSkill(Some(id)),
        ("OwnerRequiredSkillModifier", _, Some(id)) => Target::OwnedWithSkill(Some(id)),
        _ => return None,
    };

    Some(Modifier {
        owner,
        target,
        attribute_id: line.attribute_id?,
        source_id: line.source_id?,
        operation: line.operation?,
    })
}

/// What the client's code for this effect does. Empty for any other effect.
fn missing(effect_id: i64) -> Vec<Modifier> {
    for (id, owner, attribute_id, source_id) in MISSING {
        if id != effect_id {
            continue;
        }

        let target = match owner {
            Owner::Character => Target::OwnedWithSkill(None),
            _ => Target::FittedWithSkill(None),
        };

        return vec![Modifier {
            owner,
            target,
            attribute_id,
            source_id,
            operation: PERCENT,
        }];
    }

    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    fn read_line(line: &str) -> Result<HashMap<i64, Effect>, String> {
        read(&mut archive(&[("dogmaEffects.jsonl", line.to_string())]))
    }

    #[test]
    fn an_effect_has_its_modifiers() {
        let line = r#"{"_key": 11, "effectCategoryID": 0, "name": "rowing", "modifierInfo": [{"domain": "shipID", "func": "ItemModifier", "modifiedAttributeID": 9, "modifyingAttributeID": 70, "operation": 6}, {"domain": "charID", "func": "OwnerRequiredSkillModifier", "modifiedAttributeID": 9, "modifyingAttributeID": 70, "operation": 0, "skillTypeID": 102}, {"domain": "target", "func": "EffectStopper", "effectID": 12}]}"#;

        let rowing = Effect {
            id: 11,
            category_id: 0,
            name: "rowing".to_string(),
            modifiers: vec![
                Modifier {
                    owner: Owner::Ship,
                    target: Target::Itself,
                    attribute_id: 9,
                    source_id: 70,
                    operation: 6,
                },
                Modifier {
                    owner: Owner::Character,
                    target: Target::OwnedWithSkill(Some(102)),
                    attribute_id: 9,
                    source_id: 70,
                    operation: 0,
                },
            ],
        };

        assert_eq!(read_line(line).unwrap(), HashMap::from([(11, rowing)]));
    }

    #[test]
    fn an_effect_the_sde_does_not_describe_is_filled_in() {
        let line = r#"{"_key": 1730, "effectCategoryID": 0, "name": "droneDmgBonus"}"#;

        let expected = Modifier {
            owner: Owner::Character,
            target: Target::OwnedWithSkill(None),
            attribute_id: 64,
            source_id: 292,
            operation: 6,
        };

        assert_eq!(read_line(line).unwrap()[&1730].modifiers, vec![expected]);
    }

    #[test]
    fn an_unknown_modifier_is_an_error() {
        let line = r#"{"_key": 11, "effectCategoryID": 0, "name": "rowing", "modifierInfo": [{"domain": "shipID", "func": "Sink"}]}"#;
        let error = read_line(line).unwrap_err();

        assert!(error.contains("effect 11"), "{error}");
    }
}
