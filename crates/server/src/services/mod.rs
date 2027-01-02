//! The services the client calls once it's logged in, found by name.

mod access_lists;
mod agents;
mod alert;
pub mod blueprint_manager;
mod browser_lockdown;
mod calendar;
mod campaigns;
mod char_unbound;
pub mod character;
pub mod character_details;
mod configuration;
mod contracts;
mod corporation;
mod corporation_details;
pub mod dogma;
mod exploration;
mod facility_manager;
mod factional_warfare;
pub mod fitting;
mod fleets;
mod industry;
mod insurance;
pub mod inventory;
mod machonet;
mod mail;
mod map;
mod map_filters;
mod market;
pub mod notifications;
mod population;
mod project_discovery;
mod proving_grounds;
mod raffle;
mod repair;
mod reprocessing;
mod search;
mod ship;
mod skill_bonuses;
mod slash;
pub mod station;
mod store;
mod subscription;
mod tutorial;
mod user;
pub mod values;
pub mod wallet;
mod xmpp_chat_mgr;

use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::training::Training;
use crate::client::Server;
use crate::items::Change;
use crate::packet::Call;

pub use crate::services::values::{command_error, no_space_error, question, user_error};

#[derive(Debug, PartialEq)]
pub enum Answer {
    Result(PyValue),
    /// The player picked this character, which enters the game.
    Entered(Character),
    /// The player logged the character off, and goes back to picking one.
    Left,
    /// A bound object for the items in one place. This is the place's ID.
    Inventory(i64),
    /// A bound object of the same service, for the client to make more calls to.
    Object,
    /// The player's items changed. The client has to know what changed before it gets the result.
    Changed {
        result: PyValue,
        changes: Vec<Change>,
    },
    /// The player's items changed, and it cost ISK. This is the new balance, in cents.
    Paid {
        result: PyValue,
        changes: Vec<Change>,
        balance: i64,
    },
    /// These items have new names, each with its ID. The client keeps the names it knows, so it
    /// needs them before it hears what else changed.
    Renamed {
        result: PyValue,
        names: Vec<(i64, String)>,
        changes: Vec<Change>,
    },
    /// The player boarded another ship. This is the character as it is now. The client has to know
    /// before it gets the result.
    Boarded {
        character: Character,
        /// The new ship, if it was just made. The client has to have it before it's boarded.
        created: Vec<Change>,
        /// The old ship, if it was destroyed. The client can only lose it after it's left.
        removed: Vec<Change>,
        result: PyValue,
    },
    /// No items changed, but the stats of the character's ship did. The client has to know the new
    /// ones before it gets the result.
    StatsChanged(PyValue),
    /// The character's skills or skill queue changed. The client has to know what's different before
    /// it gets the result.
    Trained {
        result: PyValue,
        training: Training,
    },
    /// The client has to know about something else before it gets the result: the notification's
    /// name and arguments.
    Notified {
        result: PyValue,
        name: &'static str,
        args: PyValue,
    },
    /// The client can show notifications now. Before this call it has no place to show them.
    NotificationsReady,
    /// The player can't do this. The client shows them the text.
    Refused(String),
    /// A GM command didn't work. The client shows the text where the command was typed.
    CommandFailed(String),
    /// The player has to agree to this first. This is the client's name for the question. The
    /// client sends the call again if the answer is yes.
    Question(&'static str),
    /// The items don't fit: the room that's left, and how much they take up, in cubic metres. The
    /// client offers to move as many as do fit.
    NoSpace {
        available: f64,
        volume: f64,
    },
    /// The client reported an error of its own. This is the report, for the log.
    ClientError(String),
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
    pub gm: bool,
    /// The character that's in the game, once the player has picked one.
    pub character: Option<Character>,
}

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.service.as_str() {
        "machoNet" => machonet::call(call),
        "pingService" => machonet::call(call),
        "charUnboundMgr" => char_unbound::call(call, caller, server),
        "config" => configuration::call(call, server),
        "invbroker" => inventory::call(call, caller, server),
        "repackagingSvc" => inventory::call(call, caller, server),
        "insuranceSvc" => insurance::call(call),
        "dogmaIM" => dogma::call(call, caller, server),
        "charFittingMgr" => fitting::saved::call(call, caller, server),
        "corpFittingMgr" => fitting::saved::call(call, caller, server),
        "blueprintManager" => blueprint_manager::call(call, caller, server),
        "alert" => alert::call(call),
        "raffleProxy" => raffle::call(call),
        "subscriptionMgr" => subscription::call(call, caller),
        "loginCampaignManager" => campaigns::call(call),
        "seasonalLoginCampaignManager" => campaigns::call(call),
        "air_npe" => tutorial::call(call),
        "ProjectDiscovery" => project_discovery::call(call),
        "map" => map::call(call, caller, server),
        "securityMgr" => map::call(call, caller, server),
        "structureDirectory" => map::call(call, caller, server),
        "fwWarzoneSolarsystem" => map::call(call, caller, server),
        "dynamicBountyMgr" => map::call(call, caller, server),
        "RWManager" => map::call(call, caller, server),
        "dungeonInstanceCacheMgr" => map_filters::call(call, server),
        "dynamicResourceCacheMgr" => map_filters::call(call, server),
        "fwVictoryPointMgr" => map_filters::call(call, server),
        "insurgencySolarsystem" => map_filters::call(call, server),
        "solarsystemInterferenceMgr" => map_filters::call(call, server),
        "devIndexManager" => map_filters::call(call, server),
        "planetMgr" => map_filters::call(call, server),
        "taleMgr" => map_filters::call(call, server),
        "userSvc" => user::call(call, caller, server),
        "populationCap" => population::call(call, caller, server),
        "charMgr" => character::manager::call(call, caller, server),
        "onlineStatus" => character::contacts::call(call, caller, server),
        "structureAssetSafety" => character::assets::safety(call),
        "home_station" => character::home_station::call(call, caller, server),
        "jumpCloneSvc" => character::jump_clones::call(call),
        "paperDollServer" => character::appearance::call(call, server),
        "photoUploadSvc" => character::portrait_upload::call(call, caller, server),
        "skillMgr2" => character::skills::call(call, caller, server),
        "expertSystemMgr" => character::skills::call(call, caller, server),
        "standingMgr" => character::standings::call(call),
        "monolithTaskTrackerMgr" => character::achievements::call(call),
        "accessGroupBookmarkMgr" => character::bookmarks::call(call),
        "crimewatch" | "jumpTimers" => character::crimewatch::call(call),
        "bountyProxy" => character::bounties::call(call),
        "facWarMgr" => character::decorations::call(call),
        "corpRegistry" => corporation::call(call, caller, server),
        "corporationSvc" => corporation::call(call, caller, server),
        "corpmgr" => corporation::call(call, caller, server),
        "officeManager" => corporation::call(call, caller, server),
        "warRegistry" => corporation::call(call, caller, server),
        "warsInfoMgr" => corporation::call(call, caller, server),
        "itemLocking" => corporation::call(call, caller, server),
        "voteManager" => corporation::call(call, caller, server),
        "peaceTreatyMgr" => corporation::call(call, caller, server),
        "corpRecProxy" => corporation::call(call, caller, server),
        "allianceRegistry" => corporation::call(call, caller, server),
        "fwCharacterEnlistmentMgr" => factional_warfare::call(call),
        "pvpFilamentMgr" => proving_grounds::call(call),
        "scanMgr" | "dungeonExplorationMgr" => exploration::call(call),
        "agentMgr" => agents::call(call),
        "station" | "stationSvc" | "corpStationMgr" => station::call(call, caller, server),
        "ship" => ship::call(call, caller, server),
        "fighterMgr" => ship::call(call, caller, server),
        "shipKillCounter" => ship::call(call, caller, server),
        "shipCosmeticsMgr" => ship::call(call, caller, server),
        "contractProxy" => contracts::call(call, caller, server),
        "notificationMgr" => notifications::call(call, caller, server),
        "calendarProxy" | "calendarMgr" => calendar::call(call),
        "mailMgr" | "mailingListsMgr" => mail::call(call),
        "ownerGroupManager" => access_lists::call(call),
        "fleetObjectHandler" | "fleetProxy" => fleets::call(call),
        "industryManager" | "industryMonitor" => industry::call(call, caller, server),
        "characterMiningLedger" => industry::call(call, caller, server),
        "facilityManager" => facility_manager::call(call, caller, server),
        "reprocessingSvc" => reprocessing::call(call, caller, server),
        "repairSvc" => repair::call(call),
        "storeManager" | "FastCheckoutService" => store::call(call),
        "account" => wallet::call(call, caller, server),
        "LPSvc" => wallet::call(call, caller, server),
        "rewardMgr" => wallet::call(call, caller, server),
        "LPStoreMgr" => wallet::call(call, caller, server),
        "marketProxy" => market::call(call),
        "search" | "lookupSvc" => search::call(call, server),
        "slash" => slash::call(call, caller, server),
        "XmppChatMgr" => xmpp_chat_mgr::call(call, caller, server),
        "chatAuthenticationService" => xmpp_chat_mgr::call(call, caller, server),
        "browserLockdownSvc" => browser_lockdown::call(call),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;

    use config::ServerConfig;
    use rusqlite::Connection;
    use static_data::{
        Attributes, Bloodline, Constellation, Corporation, Group, ItemType, Position, Race, School,
        SolarSystem, StaticData, Station,
    };

    use crate::accounts;
    use crate::characters::creation::{self, Choices};
    use crate::characters::saved;
    use crate::chat::Chat;
    use crate::database;
    use crate::guests::Guests;
    use crate::launcher::codes::LoginCodes;
    use crate::players::Players;
    use crate::presence::Presence;

    pub const ACCOUNT_ID: i64 = 1;

    /// A database with one account in it, which is the caller's.
    pub fn database() -> Connection {
        let mut database = Connection::open_in_memory().unwrap();

        database.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        database::migrate(&mut database, database::MIGRATIONS).unwrap();
        accounts::create(&database, "Scarlet", b"hash", true).unwrap();
        database
    }

    /// Choices that go together in the game data below.
    pub fn choices(name: &str) -> Choices {
        Choices {
            name: name.to_string(),
            race_id: 2,
            bloodline_id: 14,
            gender: 0,
            ancestry_id: 64,
            school_id: 30,
            appearance: vec![1, 2, 3],
            portrait: vec![4, 5],
        }
    }

    pub fn create_character(database: &Connection, account_id: i64, name: &str) -> i64 {
        let starting_isk = ServerConfig::default().account.starting_isk;
        let choices = choices(name);

        creation::create(database, &game_data(), account_id, starting_isk, &choices).unwrap()
    }

    /// Two races with a bloodline each. The first race has a school to start at, and another
    /// one without a station. The school's station is in a solar system of its own.
    #[expect(clippy::too_many_lines, reason = "test data")]
    pub fn game_data() -> StaticData {
        let group = Group {
            id: 10,
            category_id: 6,
            name: "Rowing Boat".to_string(),
            published: true,
        };

        let ship = ItemType {
            id: 100,
            group_id: 10,
            name: "Dinghy".to_string(),
            published: true,
            mass: 80.5,
            volume: 6.0,
            packaged_volume: 2.0,
            capacity: 1.5,
            radius: 3.0,
            portion_size: 1,
            base_price: 250.0,
            market_group_id: None,
        };

        let rope_group = Group {
            id: 11,
            category_id: 4,
            name: "Supplies".to_string(),
            published: true,
        };

        let rope = ItemType {
            id: 101,
            group_id: 11,
            name: "Rope".to_string(),
            published: true,
            mass: 1.0,
            volume: 0.5,
            packaged_volume: 0.5,
            capacity: 0.0,
            radius: 1.0,
            portion_size: 1,
            base_price: 2.0,
            market_group_id: None,
        };

        let skill_group = Group {
            id: 12,
            category_id: 16,
            name: "Boating".to_string(),
            published: true,
        };

        let rowing = ItemType {
            id: 102,
            group_id: 12,
            name: "Rowing".to_string(),
            ..rope.clone()
        };

        let sailing = ItemType {
            id: 103,
            group_id: 12,
            name: "Sailing".to_string(),
            ..rope.clone()
        };

        // Turrets, shield and capacitor
        let ship_attributes = Attributes::from([(102, 2.0), (263, 175.0), (482, 125.0)]);

        // How long it takes to train
        let rowing_attributes = Attributes::from([(275, 2.0)]);

        let constellation = Constellation {
            id: 20,
            region_id: 1,
            name: "North Shore".to_string(),
        };

        let system = SolarSystem {
            id: 200,
            constellation_id: 20,
            name: "Little Bay".to_string(),
            security: 0.9,
        };

        let station = Station {
            id: 2000,
            solar_system_id: 200,
            type_id: 100,
            owner_id: 5,
            operation_id: 6,
            name: "Little Bay II - Boat Club".to_string(),
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        };

        let corporation = Corporation {
            id: 5,
            name: "Boat Club".to_string(),
            ticker: "BOAT".to_string(),
            faction_id: Some(50),
            headquarters_id: Some(2001),
            ceo_id: None,
            shares: 1000,
            tax_rate: 0.25,
            closed: false,
        };

        let mut races = HashMap::new();
        let mut bloodlines = HashMap::new();
        let mut schools = HashMap::new();

        for (id, name) in [(2, "Lakelander"), (3, "Islander")] {
            let race = Race {
                id,
                name: name.to_string(),
                ship_type_id: Some(100),
                skills: BTreeMap::from([(102, 3), (103, 0)]),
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
            groups: HashMap::from([(10, group), (11, rope_group), (12, skill_group)]),
            types: HashMap::from([(100, ship), (101, rope), (102, rowing), (103, sailing)]),
            attributes: HashMap::from([(100, ship_attributes), (102, rowing_attributes)]),
            attribute_rules: HashMap::new(),
            effects: HashMap::new(),
            type_effects: HashMap::new(),
            materials: HashMap::new(),
            regions: HashMap::new(),
            constellations: HashMap::from([(20, constellation)]),
            solar_systems: HashMap::from([(200, system)]),
            stations: HashMap::from([(2000, station)]),
            corporations: HashMap::from([(5, corporation)]),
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
            id: "test server".to_string(),
            login_codes: LoginCodes::default(),
            players: Players::default(),
            guests: Guests::default(),
            presence: Presence::default(),
            chat: Chat::default(),
        }
    }

    pub fn caller() -> Caller {
        Caller {
            account_id: ACCOUNT_ID,
            account_name: "Scarlet".to_string(),
            created: 134_400_000_000_000_000,
            omega: true,
            gm: false,
            character: None,
        }
    }

    /// A server with Bob in the game, and Bob's player.
    pub fn bob_in_game() -> (Server, Caller) {
        let server = server();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let character = saved::find(&server.lock_database(), id).unwrap();

        let caller = Caller {
            character,
            ..caller()
        };

        (server, caller)
    }

    /// The answer to a player whose character is in the game, as text.
    pub fn answer_in_game(service: &str, method: &str) -> String {
        let (server, caller) = bob_in_game();

        let answer = match super::call(&call_to(service, method), &caller, &server) {
            Answer::Result(answer) => answer,
            other => panic!("expected a result, got {other:?}"),
        };

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
        answer.to_string()
    }

    pub fn call_to(service: &str, method: &str) -> Call {
        Call {
            service: service.to_string(),
            method: method.to_string(),
            args: PyValue::PyTuple(vec![]),
            kwargs: PyValue::PyDict(vec![]),
            inventory: None,
        }
    }

    #[test]
    fn unknown_services_are_unhandled() {
        let call = call_to("noSuchService", "GetTimers");

        assert_eq!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }

    #[test]
    fn calls_find_their_service() {
        let call = call_to("charUnboundMgr", "GetCharacterSelectionData");

        assert_ne!(super::call(&call, &caller(), &server()), Answer::Unhandled);
    }
}
