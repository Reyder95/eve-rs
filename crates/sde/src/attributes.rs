//! The stats and effects of each type. The SDE calls the stats dogma attributes.

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::{AttributeRule, Attributes};
use zip::ZipArchive;

use crate::read_lines;

#[derive(Deserialize)]
struct TypeLine {
    #[serde(rename = "_key")]
    type_id: i64,
    #[serde(rename = "dogmaAttributes", default)]
    attributes: Vec<AttributeValue>,
    #[serde(rename = "dogmaEffects", default)]
    effects: Vec<EffectId>,
}

#[derive(Deserialize)]
struct AttributeValue {
    #[serde(rename = "attributeID")]
    id: i64,
    value: f64,
}

#[derive(Deserialize)]
struct EffectId {
    #[serde(rename = "effectID")]
    id: i64,
}

#[derive(Deserialize)]
struct RuleLine {
    #[serde(rename = "_key")]
    id: i64,
    #[serde(rename = "defaultValue")]
    default: f64,
    #[serde(rename = "stackable")]
    stacks: bool,
    #[serde(rename = "maxAttributeID")]
    highest_id: Option<i64>,
    #[serde(rename = "minAttributeID")]
    lowest_id: Option<i64>,
}

/// Both by type ID. Types without any stats or effects are left out.
pub struct TypeStats {
    pub attributes: HashMap<i64, Attributes>,
    pub effects: HashMap<i64, Vec<i64>>,
}

pub fn read<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<TypeStats, String> {
    let lines: Vec<TypeLine> = read_lines(archive, "typeDogma.jsonl")?;

    let mut stats = TypeStats {
        attributes: HashMap::new(),
        effects: HashMap::new(),
    };

    for line in lines {
        let mut attributes = Attributes::new();

        for attribute in line.attributes {
            attributes.insert(attribute.id, attribute.value);
        }

        if !attributes.is_empty() {
            stats.attributes.insert(line.type_id, attributes);
        }

        let mut effects = Vec::new();

        for effect in line.effects {
            effects.push(effect.id);
        }

        effects.sort();

        if !effects.is_empty() {
            stats.effects.insert(line.type_id, effects);
        }
    }

    Ok(stats)
}

pub fn read_rules<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, AttributeRule>, String> {
    let lines: Vec<RuleLine> = read_lines(archive, "dogmaAttributes.jsonl")?;
    let mut rules = HashMap::new();

    for line in lines {
        let rule = AttributeRule {
            default: line.default,
            stacks: line.stacks,
            highest_id: line.highest_id,
            lowest_id: line.lowest_id,
        };

        rules.insert(line.id, rule);
    }

    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    #[test]
    fn each_type_has_its_own_stats() {
        let lines = r#"{"_key": 100, "dogmaAttributes": [{"attributeID": 9, "value": 150.0}, {"attributeID": 70, "value": 4.35}], "dogmaEffects": [{"effectID": 12, "isDefault": false}, {"effectID": 11, "isDefault": false}]}
{"_key": 101, "dogmaEffects": [{"effectID": 11, "isDefault": true}]}"#;

        let mut sde = archive(&[("typeDogma.jsonl", lines.to_string())]);

        let dinghy = Attributes::from([(9, 150.0), (70, 4.35)]);

        let effects = HashMap::from([(100, vec![11, 12]), (101, vec![11])]);

        let stats = read(&mut sde).unwrap();

        assert_eq!(stats.attributes, HashMap::from([(100, dinghy)]));
        assert_eq!(stats.effects, effects);
    }

    #[test]
    fn each_attribute_has_its_rule() {
        let lines = r#"{"_key": 9, "dataType": 4, "defaultValue": 0.5, "name": "hp", "stackable": true}
{"_key": 37, "dataType": 5, "defaultValue": 0.0, "name": "speed", "stackable": false, "maxAttributeID": 2033, "minAttributeID": 8}"#;

        let mut sde = archive(&[("dogmaAttributes.jsonl", lines.to_string())]);

        let hp = AttributeRule {
            default: 0.5,
            stacks: true,
            highest_id: None,
            lowest_id: None,
        };

        let speed = AttributeRule {
            default: 0.0,
            stacks: false,
            highest_id: Some(2033),
            lowest_id: Some(8),
        };

        let expected = HashMap::from([(9, hp), (37, speed)]);
        assert_eq!(read_rules(&mut sde).unwrap(), expected);
    }
}
