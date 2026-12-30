//! The stats of each type. The SDE calls them dogma attributes.

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::Attributes;
use zip::ZipArchive;

use crate::read_lines;

#[derive(Deserialize)]
struct TypeLine {
    #[serde(rename = "_key")]
    type_id: i64,
    #[serde(rename = "dogmaAttributes", default)]
    attributes: Vec<AttributeValue>,
}

#[derive(Deserialize)]
struct AttributeValue {
    #[serde(rename = "attributeID")]
    id: i64,
    value: f64,
}

pub fn read<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Attributes>, String> {
    let lines: Vec<TypeLine> = read_lines(archive, "typeDogma.jsonl")?;
    let mut types = HashMap::new();

    for line in lines {
        let mut attributes = Attributes::new();

        for attribute in line.attributes {
            attributes.insert(attribute.id, attribute.value);
        }

        // Some types only have effects, which aren't read yet
        if !attributes.is_empty() {
            types.insert(line.type_id, attributes);
        }
    }

    Ok(types)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    #[test]
    fn each_type_has_its_own_attributes() {
        let lines = r#"{"_key": 100, "dogmaAttributes": [{"attributeID": 9, "value": 150.0}, {"attributeID": 70, "value": 4.35}], "dogmaEffects": [{"effectID": 11, "isDefault": false}]}
{"_key": 101, "dogmaEffects": [{"effectID": 11, "isDefault": true}]}"#;

        let mut sde = archive(&[("typeDogma.jsonl", lines.to_string())]);

        let dinghy = Attributes::from([(9, 150.0), (70, 4.35)]);

        assert_eq!(read(&mut sde).unwrap(), HashMap::from([(100, dinghy)]));
    }
}
