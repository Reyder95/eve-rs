//! Gives a character items, for `--give-item`. It works while the server is running, but a client
//! that's already in the game doesn't see them until the next login.

use config::GiveItem;
use rusqlite::Connection;
use static_data::{ItemType, StaticData};

use crate::characters::saved;
use crate::items;

/// Puts the items in the hangar of the station the character is in.
pub fn run(database: &Connection, game_data: &StaticData, gift: &GiveItem) -> Result<(), String> {
    if gift.quantity < 1 || gift.quantity > items::LARGEST_STACK {
        let largest = items::LARGEST_STACK;
        return Err(format!("the quantity has to be from 1 to {largest}"));
    }

    let character = match saved::find_by_name(database, gift.character.trim()) {
        Ok(Some(character)) => character,
        Ok(None) => return Err(format!("the character {} doesn't exist", gift.character)),
        Err(error) => return Err(error.to_string()),
    };

    let item_type = find_type(game_data, gift.item.trim())?;

    let given = items::create_stack(
        database,
        item_type.id,
        character.id,
        character.station_id,
        items::HANGAR_FLAG,
        gift.quantity,
    );

    if let Err(error) = given {
        return Err(error.to_string());
    }

    let station = match game_data.stations.get(&character.station_id) {
        Some(station) => station.name.clone(),
        None => format!("station {}", character.station_id),
    };

    println!(
        "Gave {} {} to {}, in {station}",
        gift.quantity, item_type.name, character.name
    );

    println!("A character that's in the game sees them after logging in again");
    Ok(())
}

/// By its ID or name. Capital letters don't matter. By name, it's only the types that players can
/// get, since others can have the same name.
pub fn find_type<'a>(game_data: &'a StaticData, wanted: &str) -> Result<&'a ItemType, String> {
    if let Ok(id) = wanted.parse::<i64>() {
        return match game_data.types.get(&id) {
            Some(item_type) => Ok(item_type),
            None => Err(format!("the item type {id} doesn't exist")),
        };
    }

    let wanted_name = wanted.to_lowercase();
    let mut found: Vec<&ItemType> = Vec::new();

    for item_type in game_data.types.values() {
        if item_type.published && item_type.name.to_lowercase() == wanted_name {
            found.push(item_type);
        }
    }

    match found.as_slice() {
        [] => Err(format!("the item {wanted} doesn't exist")),
        [item_type] => Ok(item_type),
        several => {
            let mut ids = Vec::new();

            for item_type in several {
                ids.push(item_type.id.to_string());
            }

            ids.sort();

            Err(format!(
                "several items are called {wanted}. Use an ID instead: {}",
                ids.join(", ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    fn gift(character: &str, item: &str, quantity: i64) -> GiveItem {
        GiveItem {
            character: character.to_string(),
            item: item.to_string(),
            quantity,
        }
    }

    #[test]
    fn items_are_given_by_name_or_id() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        run(&database, &game_data(), &gift("bob", "rope", 5)).unwrap();
        run(&database, &game_data(), &gift("Bob", "101", 7)).unwrap();

        let items = items::in_location(&database, 2000, bob).unwrap();

        // The first one is the ship
        assert_eq!(items.len(), 3);
        assert_eq!((items[1].type_id, items[1].quantity), (101, 5));
        assert_eq!((items[2].type_id, items[2].quantity), (101, 7));
        assert_eq!(items[1].flag_id, items::HANGAR_FLAG);
        assert!(!items[1].assembled);
    }

    #[test]
    fn mistakes_are_reported() {
        let database = database();
        create_character(&database, ACCOUNT_ID, "Bob");

        let mut game_data = game_data();
        let mut other_rope = game_data.types[&101].clone();
        other_rope.id = 102;
        game_data.types.insert(102, other_rope);

        let mistakes = [
            (gift("Ann", "101", 1), "the character Ann doesn't exist"),
            (gift("Bob", "String", 1), "the item String doesn't exist"),
            (gift("Bob", "9", 1), "the item type 9 doesn't exist"),
            (
                gift("Bob", "Rope", 1),
                "several items are called Rope. Use an ID instead: 101, 102",
            ),
            (
                gift("Bob", "101", 0),
                "the quantity has to be from 1 to 2147483647",
            ),
            (
                gift("Bob", "101", 2_147_483_648),
                "the quantity has to be from 1 to 2147483647",
            ),
        ];

        for (gift, expected) in mistakes {
            let result = run(&database, &game_data, &gift);
            assert_eq!(result, Err(expected.to_string()));
        }
    }
}
