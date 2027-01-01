//! Making new characters.

use std::fmt;

use rusqlite::Connection;
use static_data::{School, StaticData};

use crate::characters::names::{self, NameCheck};
use crate::characters::{ships, skills, wallet};
use crate::clock;

/// The most characters an account can have.
pub const SLOTS: i64 = 3;

/// Manifest V - AIR Laboratories Trade Center, in the middle of Exordium. Everyone starts here, so
/// the few players on a server start together.
const STARTING_STATION: i64 = 60_015_249;

/// What the player chose.
#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub name: String,
    pub race_id: i64,
    pub bloodline_id: i64,
    pub gender: i64,
    pub ancestry_id: i64,
    pub school_id: i64,
    /// The face, body and clothes, encoded the way the client sent them.
    pub appearance: Vec<u8>,
    /// The portrait's pose, camera and lights, also encoded.
    pub portrait: Vec<u8>,
}

#[derive(Debug)]
pub enum Refused {
    Name(NameCheck),
    NoFreeSlot,
    /// The race, bloodline and school don't go together, or can't be played.
    Origin,
    Database(rusqlite::Error),
}

/// The player sees this text.
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::Name(NameCheck::Unavailable) => write!(f, "This name is already in use."),
            Refused::Name(_) => write!(f, "This name isn't valid."),
            Refused::NoFreeSlot => write!(f, "An account can have up to {SLOTS} characters."),
            Refused::Origin => write!(f, "This race, bloodline and school can't be combined."),
            Refused::Database(_) => write!(f, "The server couldn't save the character."),
        }
    }
}

/// The name's rules, then whether another character has it.
pub fn check_name(database: &Connection, name: &str) -> rusqlite::Result<NameCheck> {
    let check = names::check(name);

    if check != NameCheck::Valid {
        return Ok(check);
    }

    let query = "SELECT count(*) FROM characters WHERE name = ?1";
    let count: i64 = database.query_row(query, [name.trim()], |row| row.get(0))?;

    if count > 0 {
        return Ok(NameCheck::Unavailable);
    }

    Ok(NameCheck::Valid)
}

/// Saves the new character, and returns its ID.
pub fn create(
    database: &Connection,
    game_data: &StaticData,
    account_id: i64,
    starting_isk: u64,
    choices: &Choices,
) -> Result<i64, Refused> {
    match check_name(database, &choices.name) {
        Ok(NameCheck::Valid) => {}
        Ok(check) => return Err(Refused::Name(check)),
        Err(error) => return Err(Refused::Database(error)),
    }

    let start = match find_start(game_data, starting_isk, choices) {
        Some(start) => start,
        None => return Err(Refused::Origin),
    };

    let count = match count_for(database, account_id) {
        Ok(count) => count,
        Err(error) => return Err(Refused::Database(error)),
    };

    if count >= SLOTS {
        return Err(Refused::NoFreeSlot);
    }

    match insert(database, game_data, account_id, choices, &start) {
        Ok(id) => Ok(id),
        Err(error) => Err(Refused::Database(error)),
    }
}

/// Where a new character starts, and what they have.
struct Start {
    corporation_id: i64,
    station_id: i64,
    ship_type_id: i64,
    isk_cents: i64,
}

/// Where characters of a school start, which is also their home. It's the school's own station if
/// the game data doesn't have the starting station. None if the school can't be played.
pub fn starting_station(game_data: &StaticData, school: &School) -> Option<i64> {
    let school_station = school.station_id?;

    if game_data.stations.contains_key(&STARTING_STATION) {
        return Some(STARTING_STATION);
    }

    Some(school_station)
}

/// None if the race can't be played, or the bloodline or school isn't one of its own.
fn find_start(game_data: &StaticData, starting_isk: u64, choices: &Choices) -> Option<Start> {
    let race = game_data.races.get(&choices.race_id)?;
    let bloodline = game_data.bloodlines.get(&choices.bloodline_id)?;
    let school = game_data.schools.get(&choices.school_id)?;
    let station_id = starting_station(game_data, school)?;
    let ship_type_id = race.ship_type_id?;

    if bloodline.race_id != race.id || school.race_id != race.id {
        return None;
    }

    Some(Start {
        corporation_id: school.corporation_id,
        station_id,
        ship_type_id,
        isk_cents: wallet::to_cents(starting_isk),
    })
}

fn count_for(database: &Connection, account_id: i64) -> rusqlite::Result<i64> {
    let query = "SELECT count(*) FROM characters WHERE account_id = ?1";
    database.query_row(query, [account_id], |row| row.get(0))
}

fn insert(
    database: &Connection,
    game_data: &StaticData,
    account_id: i64,
    choices: &Choices,
    start: &Start,
) -> rusqlite::Result<i64> {
    let insert = "INSERT INTO characters (account_id, name, race_id, bloodline_id, gender,
            ancestry_id, school_id, corporation_id, station_id, appearance, portrait, created_at,
            isk_cents)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)";

    let values = (
        account_id,
        choices.name.trim(),
        choices.race_id,
        choices.bloodline_id,
        choices.gender,
        choices.ancestry_id,
        choices.school_id,
        start.corporation_id,
        start.station_id,
        &choices.appearance,
        &choices.portrait,
        clock::unix_seconds(),
        start.isk_cents,
    );

    // The character, its ship and its skills are saved together, or none of them are
    let transaction = database.unchecked_transaction()?;
    transaction.execute(insert, values)?;

    let id = transaction.last_insert_rowid();
    ships::give(&transaction, id, start.ship_type_id, start.station_id)?;
    skills::give_starting(&transaction, id, choices.race_id, game_data)?;
    transaction.commit()?;

    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, choices, database, game_data};

    const STARTING_ISK: u64 = 500;

    #[test]
    fn a_new_character_is_saved() {
        let database = database();
        let id = create(
            &database,
            &game_data(),
            ACCOUNT_ID,
            STARTING_ISK,
            &choices(" Bob "),
        )
        .unwrap();

        let query = "SELECT name, corporation_id, station_id, appearance, portrait
            FROM characters WHERE id = ?1";

        let saved: (String, i64, i64, Vec<u8>, Vec<u8>) = database
            .query_row(query, [id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap();

        let expected = ("Bob".to_string(), 5, 2000, vec![1, 2, 3], vec![4, 5]);

        assert_eq!(id, 90_000_001);
        assert_eq!(saved, expected);
        assert_eq!(wallet::find_balance(&database, id).unwrap(), 50_000);
    }

    #[test]
    fn everyone_starts_at_the_starting_station() {
        let mut game_data = game_data();
        let mut station = game_data.stations[&2000].clone();

        station.id = STARTING_STATION;
        game_data.stations.insert(station.id, station);

        let start = find_start(&game_data, STARTING_ISK, &choices("Bob")).unwrap();

        assert_eq!(start.station_id, STARTING_STATION);
        assert_eq!(start.corporation_id, 5);

        // This school can't be played
        assert_eq!(starting_station(&game_data, &game_data.schools[&31]), None);
    }

    #[test]
    fn a_name_can_only_be_used_once() {
        let database = database();
        let game_data = game_data();
        create(
            &database,
            &game_data,
            ACCOUNT_ID,
            STARTING_ISK,
            &choices("Bob"),
        )
        .unwrap();

        assert_eq!(
            check_name(&database, "bOB ").unwrap(),
            NameCheck::Unavailable
        );

        assert_eq!(check_name(&database, "Bobby").unwrap(), NameCheck::Valid);

        match create(
            &database,
            &game_data,
            ACCOUNT_ID,
            STARTING_ISK,
            &choices("BOB"),
        ) {
            Err(Refused::Name(NameCheck::Unavailable)) => {}
            other => panic!("expected the name to be refused, got {other:?}"),
        }
    }

    #[test]
    fn a_name_that_breaks_the_rules_is_refused() {
        match create(
            &database(),
            &game_data(),
            ACCOUNT_ID,
            STARTING_ISK,
            &choices("Al"),
        ) {
            Err(Refused::Name(NameCheck::TooShort)) => {}
            other => panic!("expected the name to be refused, got {other:?}"),
        }
    }

    #[test]
    fn an_account_has_three_slots() {
        let database = database();
        let game_data = game_data();

        for name in ["One", "Two", "Three"] {
            create(
                &database,
                &game_data,
                ACCOUNT_ID,
                STARTING_ISK,
                &choices(name),
            )
            .unwrap();
        }

        match create(
            &database,
            &game_data,
            ACCOUNT_ID,
            STARTING_ISK,
            &choices("Four"),
        ) {
            Err(Refused::NoFreeSlot) => {}
            other => panic!("expected no free slot, got {other:?}"),
        }
    }

    #[test]
    fn the_race_bloodline_and_school_go_together() {
        let other_race = Choices {
            race_id: 3,
            ..choices("Bob")
        };

        let other_bloodline = Choices {
            bloodline_id: 15,
            ..choices("Bob")
        };

        let no_station = Choices {
            school_id: 31,
            ..choices("Bob")
        };

        let unknown_school = Choices {
            school_id: 99,
            ..choices("Bob")
        };

        for choices in [other_race, other_bloodline, no_station, unknown_school] {
            match create(
                &database(),
                &game_data(),
                ACCOUNT_ID,
                STARTING_ISK,
                &choices,
            ) {
                Err(Refused::Origin) => {}
                other => panic!("expected {choices:?} to be refused, got {other:?}"),
            }
        }
    }
}
