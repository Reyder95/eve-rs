//! Which ships can be put in the bays of other ships.

use rusqlite::Connection;
use static_data::{ItemType, StaticData};

use crate::characters::saved::Character;
use crate::items::{self, Item};
use crate::services::dogma::{type_attributes, value};
use crate::services::inventory::bays::{self, FRIGATE_ESCAPE_BAY_FLAG, Kind};
use crate::services::inventory::places::{
    Place, Problem, find_item, is_ship, kind_of, refused, type_of,
};

/// The group of the Rorqual, which only takes ships with this attribute.
const CAPITAL_INDUSTRIAL_SHIP: i64 = 883;
const FITS_IN_INDUSTRIAL_SHIPS: i64 = 1891;

const LIQUID_OZONE: i64 = 16273;
const STRONTIUM_CLATHRATES: i64 = 16275;

/// Refuses an assembled ship anywhere except the hangar and ship bays, and everything that can't
/// be in a ship bay. Whether it's the right kind of ship is up to `Place::check_takes`.
pub fn check_can_park(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
    item: &Item,
    item_type: &ItemType,
) -> Result<(), Problem> {
    let in_hangar = place.id == character.station_id;
    let in_ship_bay = bays::find(place.flag_id).is_some_and(bays::Bay::holds_ships);

    if in_hangar {
        return Ok(());
    }

    if !in_ship_bay {
        return if item.assembled && is_ship(item_type, game_data) {
            Err(refused("An assembled ship can't be put there."))
        } else {
            Ok(())
        };
    }

    if !item.assembled {
        return Err(refused("This ship has to be assembled first."));
    }

    if character.ship_id == Some(item.id) {
        return Err(refused("The ship you're in can't be put there."));
    }

    if item.id == place.id {
        return Err(refused("A ship can't be put in its own bay."));
    }

    let host = find_item(database, character, place.id)?;
    let fits = value(
        &type_attributes(item_type.id, game_data),
        FITS_IN_INDUSTRIAL_SHIPS,
    );

    if type_of(&host, game_data)?.group_id == CAPITAL_INDUSTRIAL_SHIP && fits <= 0.0 {
        let name = &item_type.name;
        return Err(Problem::Refused(format!(
            "{name} can't be put in this bay."
        )));
    }

    if place.flag_id == FRIGATE_ESCAPE_BAY_FLAG {
        let others = items::in_location(database, place.id, character.id)?;

        if others.iter().any(|other| place.holds(other)) {
            return Err(refused("This bay only holds one ship."));
        }
    }

    check_contents(database, game_data, character, item)
}

fn check_contents(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    ship: &Item,
) -> Result<(), Problem> {
    for content in items::in_location(database, ship.id, character.id)? {
        let content_type = type_of(&content, game_data)?;

        if !can_stay_inside(&kind_of(content_type, game_data)?) {
            let name = &content_type.name;
            return Err(Problem::Refused(format!(
                "A ship with {name} in it can't be put in this bay."
            )));
        }
    }

    Ok(())
}

/// Modules, charges, drones, implants and boosters, deployables, subsystems, filaments, and fuel
/// for jump portals and siege modules. Since ships aren't in it, a ship in a bay is never carrying
/// another one.
fn can_stay_inside(kind: &Kind) -> bool {
    matches!(kind.category, 7 | 8 | 18 | 20 | 22 | 32)
        || matches!(kind.group, 1979 | 4041 | 4050 | 4087)
        || matches!(kind.type_id, LIQUID_OZONE | STRONTIUM_CLATHRATES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Server;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::inventory::bays::SHIP_MAINTENANCE_BAY_FLAG;
    use crate::services::inventory::moving::tests::{
        SHIP_ID, STATION_ID, add_call, ask, bob, bob_with_rope, changes, give_rope, number,
        refused_with, saved,
    };
    use crate::services::{Answer, Caller};

    const DINGHY: i64 = 100;

    /// Bob and three ships in the hangar besides the one he's in, which has both kinds of bay. The
    /// maintenance bay has room for two dinghies.
    fn bob_with_ships() -> (Server, Caller, [i64; 3]) {
        let (mut server, caller, _) = bob_with_rope(1);
        let attributes = server.game_data.attributes.get_mut(&DINGHY).unwrap();

        attributes.insert(908, 13.0);
        attributes.insert(3020, 1.0);

        let owner = bob(&caller).id;
        let ships = [(); 3].map(|()| {
            let database = server.lock_database();
            items::create_assembled(&database, DINGHY, owner, STATION_ID, HANGAR_FLAG).unwrap()
        });

        (server, caller, ships)
    }

    fn park(server: &Server, caller: &Caller, host: i64, ship: i64, flag: i64) -> Answer {
        ask(&add_call(host, ship, 1, number(flag)), caller, server)
    }

    #[test]
    fn ships_go_in_and_out_until_the_bay_is_full() {
        let (server, caller, ships) = bob_with_ships();
        let bay = SHIP_MAINTENANCE_BAY_FLAG;

        for ship in [ships[0], ships[1]] {
            let parked = changes(park(&server, &caller, SHIP_ID, ship, bay));
            assert_eq!(parked[0].after.location_id, SHIP_ID);
            assert!(parked[0].after.assembled);
        }

        let no_space = Answer::NoSpace {
            available: 1.0,
            volume: 6.0,
        };

        assert_eq!(park(&server, &caller, SHIP_ID, ships[2], bay), no_space);

        changes(park(&server, &caller, STATION_ID, ships[0], HANGAR_FLAG));
        assert_eq!(saved(&server, ships[0]).location_id, STATION_ID);
    }

    #[test]
    fn some_ships_cannot_be_parked() {
        let (server, caller, ships) = bob_with_ships();
        let owner = bob(&caller).id;
        let bay = SHIP_MAINTENANCE_BAY_FLAG;
        let packaged = items::create_stack(
            &server.lock_database(),
            DINGHY,
            owner,
            STATION_ID,
            HANGAR_FLAG,
            1,
        )
        .unwrap();

        give_rope(&server, owner, ships[0], CARGO_FLAG, 1);

        let cases = [
            (SHIP_ID, packaged.id, "This ship has to be assembled first."),
            (ships[1], SHIP_ID, "The ship you're in can't be put there."),
            (ships[1], ships[1], "A ship can't be put in its own bay."),
            (
                SHIP_ID,
                ships[0],
                "A ship with Rope in it can't be put in this bay.",
            ),
        ];

        for (host, ship, reason) in cases {
            let answer = park(&server, &caller, host, ship, bay);
            assert_eq!(answer, refused_with(reason));
        }
    }

    #[test]
    fn nothing_goes_into_a_parked_ship() {
        let (server, caller, ships) = bob_with_ships();
        let rope = give_rope(&server, bob(&caller).id, STATION_ID, HANGAR_FLAG, 1);

        changes(park(
            &server,
            &caller,
            SHIP_ID,
            ships[0],
            SHIP_MAINTENANCE_BAY_FLAG,
        ));

        let call = add_call(ships[0], rope.id, 1, number(CARGO_FLAG));
        let refused = refused_with("This ship has to be in the hangar.");

        assert_eq!(ask(&call, &caller, &server), refused);
    }

    #[test]
    fn the_escape_bay_holds_one_frigate() {
        let (mut server, caller, ships) = bob_with_ships();
        let bay = FRIGATE_ESCAPE_BAY_FLAG;

        let wrong_kind = refused_with("Dinghy can't be put in this bay.");
        assert_eq!(park(&server, &caller, SHIP_ID, ships[0], bay), wrong_kind);

        // Dinghies become frigates
        let mut frigates = server.game_data.groups[&10].clone();
        frigates.id = 25;
        server.game_data.groups.insert(25, frigates);
        server.game_data.types.get_mut(&DINGHY).unwrap().group_id = 25;

        let full = refused_with("This bay only holds one ship.");

        assert_eq!(
            changes(park(&server, &caller, SHIP_ID, ships[0], bay)).len(),
            1
        );
        assert_eq!(park(&server, &caller, SHIP_ID, ships[1], bay), full);
    }

    #[test]
    fn a_rorqual_only_takes_some_ships() {
        let (mut server, caller, ships) = bob_with_ships();
        let bay = SHIP_MAINTENANCE_BAY_FLAG;

        let mut rorquals = server.game_data.groups[&10].clone();
        rorquals.id = CAPITAL_INDUSTRIAL_SHIP;
        server
            .game_data
            .groups
            .insert(CAPITAL_INDUSTRIAL_SHIP, rorquals);
        server.game_data.types.get_mut(&DINGHY).unwrap().group_id = CAPITAL_INDUSTRIAL_SHIP;

        let wrong_kind = refused_with("Dinghy can't be put in this bay.");
        assert_eq!(park(&server, &caller, SHIP_ID, ships[0], bay), wrong_kind);

        let attributes = server.game_data.attributes.get_mut(&DINGHY).unwrap();
        attributes.insert(FITS_IN_INDUSTRIAL_SHIPS, 1.0);

        assert_eq!(
            changes(park(&server, &caller, SHIP_ID, ships[0], bay)).len(),
            1
        );
    }
}
