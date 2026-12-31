//! Completing a config file whose settings are in sections, like `general` in `server.json`.

use serde_json::{Map, Value};

/// A setting that moved into a section.
#[derive(Debug, PartialEq)]
pub struct Moved {
    pub section: String,
    pub name: String,
}

/// Moves settings written outside a section into the one they belong to. Files from before there
/// were sections have all of them outside.
///
/// A setting that's also in its section stays outside, since either could be the right one.
pub fn move_into_sections(
    written: &mut Map<String, Value>,
    defaults: &Map<String, Value>,
) -> Vec<Moved> {
    let mut moved = Vec::new();

    for (section, default) in defaults {
        let settings = match default {
            Value::Object(settings) => settings,
            _ => continue,
        };

        let mut contents = match written.get(section) {
            Some(Value::Object(contents)) => contents.clone(),
            Some(_) => continue,
            None => Map::new(),
        };

        let moved_before = moved.len();

        for name in settings.keys() {
            if contents.contains_key(name) {
                continue;
            }

            // A plain remove would change the order of the others
            if let Some(value) = written.shift_remove(name) {
                contents.insert(name.clone(), value);

                moved.push(Moved {
                    section: section.clone(),
                    name: name.clone(),
                });
            }
        }

        if moved.len() > moved_before {
            written.insert(section.clone(), Value::Object(contents));
        }
    }

    moved
}

/// Adds each default setting the file doesn't have, after the ones it does. Returns the names
/// of the settings added, like `general.port` for one in a section.
pub fn add_missing(written: &mut Map<String, Value>, defaults: &Map<String, Value>) -> Vec<String> {
    let mut added = Vec::new();

    for (name, default) in defaults {
        match (written.get_mut(name), default) {
            (None, _) => {
                written.insert(name.clone(), default.clone());
                added.push(name.clone());
            }
            (Some(Value::Object(section)), Value::Object(settings)) => {
                for setting in add_missing(section, settings) {
                    added.push(format!("{name}.{setting}"));
                }
            }
            (Some(_), _) => {}
        }
    }

    added
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(object) => object,
            _ => panic!("{value} isn't an object"),
        }
    }

    fn defaults() -> Map<String, Value> {
        object(json!({
            "house": { "doors": 1, "windows": 4 },
            "garden": { "trees": 2 },
        }))
    }

    #[test]
    fn settings_move_into_their_sections() {
        let mut written = object(json!({ "trees": 9, "ponds": 1, "windows": 6 }));

        let moved = move_into_sections(&mut written, &defaults());

        assert_eq!(moved.len(), 2);

        // Nothing has ponds, so it stays where it was
        let expected = json!({ "ponds": 1, "house": { "windows": 6 }, "garden": { "trees": 9 } });
        assert_eq!(Value::Object(written), expected);
    }

    #[test]
    fn a_setting_already_in_its_section_does_not_move() {
        let mut written = object(json!({ "doors": 2, "house": { "doors": 3 } }));
        let before = written.clone();

        assert_eq!(move_into_sections(&mut written, &defaults()), Vec::new());
        assert_eq!(written, before);
    }

    #[test]
    fn missing_settings_are_added_inside_sections() {
        let mut written = object(json!({ "house": { "windows": 6 } }));

        let added = add_missing(&mut written, &defaults());

        assert_eq!(added, ["house.doors", "garden"]);

        let expected = json!({ "house": { "windows": 6, "doors": 1 }, "garden": { "trees": 2 } });
        assert_eq!(Value::Object(written), expected);
    }
}
