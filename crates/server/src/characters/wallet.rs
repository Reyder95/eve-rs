//! Each character's ISK, and what their items are worth. ISK is saved in cents, hundredths of an
//! ISK, because adding up decimals isn't exact.

use rusqlite::Connection;
use static_data::StaticData;

use crate::items;

pub const BLUEPRINT_CATEGORY: i64 = 9;

/// How many cents this is. An amount that's too large becomes the largest one that can be saved.
pub fn to_cents(isk: u64) -> i64 {
    let cents = isk.saturating_mul(100);
    i64::try_from(cents).unwrap_or(i64::MAX)
}

/// The amount the way the client reads it.
pub fn to_isk(cents: i64) -> f64 {
    cents as f64 / 100.0
}

/// In cents.
pub fn find_balance(database: &Connection, character_id: i64) -> rusqlite::Result<i64> {
    let query = "SELECT isk_cents FROM characters WHERE id = ?1";
    database.query_row(query, [character_id], |row| row.get(0))
}

/// Adds to the character's balance, and returns the new one. Both are in cents. The balance stops
/// at the largest one that can be saved.
pub fn deposit(database: &Connection, character_id: i64, cents: i64) -> rusqlite::Result<i64> {
    let balance = find_balance(database, character_id)?.saturating_add(cents);
    save_balance(database, character_id, balance)?;

    Ok(balance)
}

/// Takes from the character's balance, and returns the new one. Both are in cents. None if the
/// character has less than that, and then nothing changes.
pub fn withdraw(
    database: &Connection,
    character_id: i64,
    cents: i64,
) -> rusqlite::Result<Option<i64>> {
    let balance = find_balance(database, character_id)?;

    if cents > balance {
        return Ok(None);
    }

    save_balance(database, character_id, balance - cents)?;
    Ok(Some(balance - cents))
}

fn save_balance(database: &Connection, character_id: i64, cents: i64) -> rusqlite::Result<()> {
    let update = "UPDATE characters SET isk_cents = ?1 WHERE id = ?2";
    database.execute(update, (cents, character_id))?;

    Ok(())
}

/// The base price of everything the character owns, in ISK. Blueprints aren't counted.
pub fn asset_worth(
    database: &Connection,
    game_data: &StaticData,
    character_id: i64,
) -> rusqlite::Result<f64> {
    let mut worth = 0.0;

    for (type_id, quantity) in items::totals(database, character_id)? {
        let item_type = match game_data.types.get(&type_id) {
            Some(item_type) => item_type,
            None => continue,
        };

        let category_id = match game_data.groups.get(&item_type.group_id) {
            Some(group) => group.category_id,
            None => continue,
        };

        if category_id != BLUEPRINT_CATEGORY {
            worth += item_type.unit_price() * quantity as f64;
        }
    }

    Ok(worth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::HANGAR_FLAG;
    use crate::services::tests::{ACCOUNT_ID, create_character, database, game_data};

    const ROPE: i64 = 101;
    const STATION_ID: i64 = 2000;

    #[test]
    fn isk_is_saved_in_cents() {
        assert_eq!(to_cents(100_000), 10_000_000);
        assert_eq!(to_cents(u64::MAX), i64::MAX);
        assert_eq!(to_isk(12_345), 123.45);
    }

    #[test]
    fn a_deposit_adds_to_one_wallet() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        assert_eq!(deposit(&database, bob, 50).unwrap(), 10_000_050);
        assert_eq!(find_balance(&database, bob).unwrap(), 10_000_050);
        assert_eq!(find_balance(&database, ann).unwrap(), 10_000_000);

        assert_eq!(deposit(&database, bob, i64::MAX).unwrap(), i64::MAX);
        assert_eq!(find_balance(&database, bob).unwrap(), i64::MAX);
    }

    #[test]
    fn a_withdrawal_needs_enough_isk() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        assert_eq!(withdraw(&database, bob, 10_000_001).unwrap(), None);
        assert_eq!(find_balance(&database, bob).unwrap(), 10_000_000);

        assert_eq!(withdraw(&database, bob, 9_999_999).unwrap(), Some(1));
        assert_eq!(withdraw(&database, bob, 1).unwrap(), Some(0));
        assert_eq!(find_balance(&database, bob).unwrap(), 0);
    }

    #[test]
    fn assets_are_worth_their_base_price() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");

        // Bob's dinghy
        assert_eq!(asset_worth(&database, &game_data(), bob).unwrap(), 250.0);

        items::create_stack(&database, ROPE, bob, STATION_ID, HANGAR_FLAG, 40).unwrap();
        items::create_stack(&database, ROPE, bob, STATION_ID, HANGAR_FLAG, 10).unwrap();

        assert_eq!(asset_worth(&database, &game_data(), bob).unwrap(), 350.0);

        // The price is for a portion, so 50 rope are now worth 10 ISK
        let mut in_portions = game_data();
        in_portions.types.get_mut(&ROPE).unwrap().portion_size = 10;

        assert_eq!(asset_worth(&database, &in_portions, bob).unwrap(), 260.0);
    }
}
