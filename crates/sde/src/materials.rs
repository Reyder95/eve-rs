//! The SDE's materials: what each item is made of.

use std::collections::HashMap;
use std::io::{Read, Seek};

use serde::Deserialize;
use static_data::Material;
use zip::ZipArchive;

use crate::read_lines;

/// A few types give random materials, which the SDE has in another list. Those aren't read.
#[derive(Deserialize)]
struct MaterialsLine {
    #[serde(rename = "_key")]
    type_id: i64,
    #[serde(default)]
    materials: Vec<MaterialLine>,
}

#[derive(Deserialize)]
struct MaterialLine {
    #[serde(rename = "materialTypeID")]
    type_id: i64,
    quantity: i64,
}

/// By type ID. Types that aren't made of anything aren't in it.
pub fn read<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<HashMap<i64, Vec<Material>>, String> {
    let lines: Vec<MaterialsLine> = read_lines(archive, "typeMaterials.jsonl")?;
    let mut materials = HashMap::new();

    for line in lines {
        if line.materials.is_empty() {
            continue;
        }

        let of_type = line.materials.into_iter().map(|material| Material {
            type_id: material.type_id,
            quantity: material.quantity,
        });

        materials.insert(line.type_id, of_type.collect());
    }

    Ok(materials)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::archive;

    #[test]
    fn random_materials_are_left_out() {
        let lines = r#"{"_key": 100, "materials": [{"materialTypeID": 101, "quantity": 7}, {"materialTypeID": 102, "quantity": 1}]}
{"_key": 200, "randomizedMaterials": [{"materialTypeID": 101, "quantityMin": 1, "quantityMax": 9}]}"#;

        let mut sde = archive(&[("typeMaterials.jsonl", lines.to_string())]);

        let of_dinghy = [(101, 7), (102, 1)]
            .map(|(type_id, quantity)| Material { type_id, quantity })
            .to_vec();

        assert_eq!(read(&mut sde).unwrap(), HashMap::from([(100, of_dinghy)]));
    }
}
