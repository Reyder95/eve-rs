//! The services the client calls once it's logged in, found by name.

mod alert;
mod campaigns;
mod char_unbound;
mod configuration;
mod invbroker;
mod machonet;
mod raffle;
mod subscription;
mod tutorial;
mod values;

use wire::PyValue;

use crate::client::Server;
use crate::packet::Call;

pub use crate::services::values::user_error;

#[derive(Debug, PartialEq)]
pub enum Answer {
    Result(PyValue),
    /// The player can't do this. The client shows them the text.
    Refused(String),
    /// The server doesn't have this service or method yet.
    Unhandled,
}

/// The account a call comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Caller {
    pub account_id: i64,
    pub account_name: String,
    /// When the account was made, in EVE time.
    pub created: i64,
    /// Omega, or Alpha with its limits.
    pub omega: bool,
}

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.service.as_str() {
        "machoNet" => machonet::call(call),
        "charUnboundMgr" => char_unbound::call(call, caller, server),
        "config" => configuration::call(call),
        "invbroker" => invbroker::call(call),
        "alert" => alert::call(call),
        "raffleProxy" => raffle::call(call),
        "subscriptionMgr" => subscription::call(call, caller),
        "loginCampaignManager" => campaigns::call(call),
        "seasonalLoginCampaignManager" => campaigns::call(call),
        "air_npe" => tutorial::call(call),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use config::ServerConfig;
    use rusqlite::Connection;
    use static_data::{Bloodline, Race, School, StaticData};

    use crate::accounts;
    use crate::database;

    pub const ACCOUNT_ID: i64 = 1;

    /// A database with one account in it, which is the caller's.
    pub fn database() -> Connection {
        let mut database = Connection::open_in_memory().unwrap();

        database.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        database::migrate(&mut database, database::MIGRATIONS).unwrap();
        accounts::create(&database, "Scarlet", b"hash", true).unwrap();
        database
    }

    /// Two races with a bloodline each. The first race has a school to start at, and another
    /// one without a station.
    pub fn game_data() -> StaticData {
        let mut races = HashMap::new();
        let mut bloodlines = HashMap::new();
        let mut schools = HashMap::new();

        for (id, name) in [(2, "Lakelander"), (3, "Islander")] {
            let race = Race {
                id,
                name: name.to_string(),
                ship_type_id: Some(100),
            };

            races.insert(id, race);
        }

        for (id, race_id, name) in [(14, 2, "Rower"), (15, 3, "Sailor")] {
            let bloodline = Bloodline {
                id,
                race_id,
                name: name.to_string(),
            };

            bloodlines.insert(id, bloodline);
        }

        for (id, station_id) in [(30, Some(2000)), (31, None)] {
            let school = School {
                id,
                race_id: 2,
                corporation_id: 5,
                station_id,
                name: "Boat School".to_string(),
            };

            schools.insert(id, school);
        }

        StaticData {
            build: 7,
            categories: HashMap::new(),
            groups: HashMap::new(),
            types: HashMap::new(),
            regions: HashMap::new(),
            constellations: HashMap::new(),
            solar_systems: HashMap::new(),
            stations: HashMap::new(),
            races,
            bloodlines,
            schools,
        }
    }

    pub fn server() -> Server {
        Server {
            config: ServerConfig::default(),
            database: Mutex::new(database()),
            game_data: game_data(),
            first_session_id: 1,
        }
    }

    pub fn caller() -> Caller {
        Caller {
            account_id: ACCOUNT_ID,
            account_name: "Scarlet".to_string(),
            created: 134_400_000_000_000_000,
            omega: true,
        }
    }

    pub fn call_to(service: &str, method: &str) -> Call {
        Call {
            service: service.to_string(),
            method: method.to_string(),
            args: PyValue::PyTuple(vec![]),
            kwargs: PyValue::PyDict(vec![]),
        }
    }

    #[test]
    fn unknown_services_are_unhandled() {
        let call = call_to("jumpTimers", "GetTimers");

        assert_eq!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }

    #[test]
    fn calls_find_their_service() {
        let call = call_to("charUnboundMgr", "GetCharacterSelectionData");

        assert_ne!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }
}
