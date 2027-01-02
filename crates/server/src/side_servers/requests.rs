//! The requests the client makes over the public gateway.
//!
//! Each request comes in an envelope with an ID, and the answer carries the same ID back. The
//! client waits a few seconds for each answer, and some of what it draws waits with it.

use super::protobuf::{Fields, Message};
use super::skill_plans;
use crate::accounts;
use crate::client::Server;

const OK: u64 = 200;
pub const BAD_REQUEST: u64 = 400;
pub const NOT_FOUND: u64 = 404;
pub const INVALID_DATA: u64 = 412;
pub const SERVER_ERROR: u64 = 500;

/// Comes before the name of each message, as the client sends it.
const TYPE_PREFIX: &str = "type.evetech.net/";

const INSURGENCY_STAGES: u64 = 5;

/// 2100-01-01, in seconds since 1970. An Omega account is subscribed for good.
const SUBSCRIPTION_END: u64 = 4_102_444_800;

/// A request, taken out of its envelope.
#[derive(Debug, PartialEq)]
pub struct Request {
    id: Vec<u8>,
    /// The character that's asking, or 0 before one is selected. The client fills this in, so it
    /// isn't proof of who's asking.
    pub character_id: u64,
    pub name: String,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Answer {
    Done(Vec<u8>),
    /// One of the statuses above. Each part of the client has its own messages for them.
    Failed(u64),
    Unhandled,
}

impl Request {
    /// `None` if the envelope is damaged.
    pub fn read(envelope: &[u8]) -> Option<Request> {
        let envelope = Fields::read(envelope)?;
        let payload = envelope.message(3)?;
        let context = envelope.message(6)?;
        let identity = context.message(10)?;
        let character = identity.message(1)?;

        let kind = String::from_utf8_lossy(payload.bytes(1)).into_owned();
        let name = match kind.rsplit_once('/') {
            Some((_, name)) => name.to_string(),
            None => kind,
        };

        Some(Request {
            id: envelope.bytes(2).to_vec(),
            character_id: character.number(1),
            name,
            body: payload.bytes(2).to_vec(),
        })
    }

    /// The answer in its envelope, or `None` for a request that isn't handled.
    pub fn answer(&self, server: &Server) -> Option<Vec<u8>> {
        match self.decide(server) {
            Answer::Done(body) => Some(self.envelope(OK, &body)),
            Answer::Failed(status) => Some(self.envelope(status, b"")),
            Answer::Unhandled => None,
        }
    }

    fn decide(&self, server: &Server) -> Answer {
        if let Some(wanted) = self.name.strip_prefix(skill_plans::PREFIX) {
            return skill_plans::answer(wanted, self, server);
        }

        match self.name.as_str() {
            "eve_public.cosmetic.ship.api.GetRequest" => match self.ship_skin() {
                Some(skin) => Answer::Done(skin),
                None => Answer::Unhandled,
            },
            "eve_public.user.license.api.GetRequest" => self.omega_license(server),
            // Whether the subscription renews itself
            "eve_public.payment.schedule.api.GetActiveByTypeRequest" => Answer::Failed(NOT_FOUND),
            // What Omega costs. An empty answer means it isn't for sale
            "eve_public.store.offer.api.GetAllByTagRequest" => nothing(),
            "eve_public.plex.vault.api.BalanceRequest" => Answer::Done(plex_balance()),
            // The wallet's PLEX tabs. An empty answer means no transactions
            "eve_public.plex.vault.transaction.api.GetAllLoggedForUserRequest" => nothing(),
            "eve_public.plex.vault.transaction.api.GetStatisticsRequest" => nothing(),
            // The corporation's skill plans. An empty answer means none
            "eve_public.corporation.skill.plan.GetAllRequest" => nothing(),
            // The logos the character can put on their ships. An empty answer means none
            "eve_public.entitlement.character.GetAllRequest" => nothing(),
            // The SKINs made by players that the character has. A ship's SKINs tab waits for this.
            // An empty answer means none
            "eve_public.cosmetic.ship.skin.thirdparty.license.api.GetOwnedRequest" => nothing(),
            // SKINR, where players design SKINs and sell them. An empty answer means no designs, no
            // room to save any, nothing in production and nothing for sale
            "eve_public.cosmetic.ship.skin.thirdparty.draft.api.GetAllSavedRequest" => nothing(),
            "eve_public.cosmetic.ship.skin.thirdparty.draft.api.GetSaveCapacityRequest" => {
                nothing()
            }
            "eve_public.cosmetic.ship.skin.thirdparty.sequencing.job.api.GetAllActiveRequest" => {
                nothing()
            }
            "eve_public.cosmetic.market.skin.listing.api.GetAllRequest" => nothing(),
            "eve_public.cosmetic.market.skin.listing.api.GetAllOwnedRequest" => nothing(),
            // One of the map's filters. An empty answer means no solar systems
            "eve_public.sovereignty.skyhook.api.GetSolarSystemsWithTheftVulnerableSkyhooksRequest" => {
                nothing()
            }
            // The system's name on the left of the screen waits for the first of these
            "eve_public.pirate.corruption.api.GetSystemInfoRequest" => {
                Answer::Done(no_insurgency([1, 2, 3]))
            }
            "eve_public.pirate.suppression.api.GetSystemInfoRequest" => {
                Answer::Done(no_insurgency([1, 3, 4]))
            }
            "eve_public.pirate.corruption.api.GetStageThresholdsRequest" => {
                Answer::Done(insurgency_stages())
            }
            "eve_public.pirate.suppression.api.GetStageThresholdsRequest" => {
                Answer::Done(insurgency_stages())
            }
            // Asked while entering the game. An empty answer means none
            "eve_public.sovereignty.mercenaryden.activity.api.GetAllRequest" => nothing(),
            "eve_public.stargate.lock.api.GetRestrictedSystemsRequest" => nothing(),
            "eve_public.achievement.reward.api.GetUnclaimedRequest" => nothing(),
            "eve_public.corporationgoal.api.GetMineWithRewardsRequest" => nothing(),
            "eve_public.dailygoal.api.GetAllWithRewardsRequest" => nothing(),
            "eve_public.campaign.api.GetAllRequest" => nothing(),
            // The Opportunities window. An empty answer means none
            "eve_public.dailygoal.api.GetAllCurrentRequest" => nothing(),
            "eve_public.freelance.project.api.GetAllCommittedRequest" => nothing(),
            "eve_public.freelance.project.api.GetAllUnredeemedRequest" => nothing(),
            "eve_public.freelance.project.api.GetAllBroadcastedRequest" => nothing(),
            // The character's Mercenary Dens, in the Planetary Industry window
            "eve_public.sovereignty.mercenaryden.api.GetAllOwnedRequest" => nothing(),
            _ => Answer::Unhandled,
        }
    }

    /// Every answer has the name of its request, ending in "Response" instead.
    fn envelope(&self, status: u64, body: &[u8]) -> Vec<u8> {
        let name = match self.name.strip_suffix("Request") {
            Some(start) => format!("{start}Response"),
            None => self.name.clone(),
        };

        let kind = format!("{TYPE_PREFIX}{name}");
        let payload = Message::new().bytes(1, kind.as_bytes()).bytes(2, body);

        Message::new()
            .bytes(2, &self.id)
            .number(3, status)
            .bytes(5, &payload.finish())
            .finish()
    }

    /// When the account's Omega subscription ends. The client shows a button to buy Omega if the
    /// account doesn't have it, or if this isn't answered.
    fn omega_license(&self, server: &Server) -> Answer {
        let omega = accounts::is_omega(&server.lock_database(), self.character_id as i64);

        match omega {
            Ok(true) => {
                let end = Message::new().number(1, SUBSCRIPTION_END).finish();
                let license = Message::new().bytes(2, &end).finish();

                Answer::Done(Message::new().bytes(1, &license).finish())
            }
            Ok(false) => Answer::Failed(NOT_FOUND),
            Err(error) => {
                println!(
                    "Couldn't load the clone grade of {}: {error}",
                    self.character_id
                );

                Answer::Unhandled
            }
        }
    }

    /// The SKIN on a ship. SKINs aren't built yet, so every ship has none. The client asks
    /// each time it loads a ship until it gets an answer, then remembers it.
    fn ship_skin(&self) -> Option<Vec<u8>> {
        let request = Fields::read(&self.body)?;
        let ship_id = request.message(1)?.number(1);

        let character = Message::new().number(1, self.character_id).finish();
        let ship = Message::new().number(1, ship_id).finish();
        let no_skin = Message::new().number(3, 1).finish();

        let state = Message::new()
            .bytes(1, &character)
            .bytes(2, &ship)
            .bytes(3, &no_skin)
            .finish();

        Some(Message::new().bytes(1, &state).finish())
    }
}

/// The account's PLEX, in hundredths. There's no PLEX yet. The character sheet's Pilot's Services
/// tab is stuck until this is answered.
fn plex_balance() -> Vec<u8> {
    let balance = Message::new().number(1, 0).finish();

    Message::new().bytes(1, &balance).finish()
}

/// How far a pirate insurgency is in a solar system, which is nowhere yet. `fields` are the numbers
/// of the total and the two parts of it. The stage is left out, which means 0.
fn no_insurgency(fields: [u64; 3]) -> Vec<u8> {
    let mut progress = Message::new();

    for field in fields {
        progress = progress.bytes(field, &fraction(0, 1));
    }

    progress.finish()
}

/// How far an insurgency has to be for each of its stages. The client compares the system's stage
/// with how many there are, and without any, every system would be taken over by pirates.
fn insurgency_stages() -> Vec<u8> {
    let mut stages = Message::new();

    for stage in 1..=INSURGENCY_STAGES {
        stages = stages.bytes(1, &fraction(stage, INSURGENCY_STAGES));
    }

    stages.finish()
}

fn fraction(numerator: u64, denominator: u64) -> Vec<u8> {
    Message::new()
        .number(1, numerator)
        .number(2, denominator)
        .finish()
}

fn nothing() -> Answer {
    Answer::Done(Vec::new())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::services::tests::{bob_in_game, server};

    /// A request as the client sends it, from character 90000001.
    pub fn envelope(name: &str, body: &[u8]) -> Vec<u8> {
        let kind = format!("{TYPE_PREFIX}{name}");
        let payload = Message::new().bytes(1, kind.as_bytes()).bytes(2, body);
        let character = Message::new().number(1, 90000001).finish();
        let identity = Message::new().bytes(1, &character).finish();
        let context = Message::new().bytes(10, &identity).finish();

        Message::new()
            .bytes(2, b"request 1")
            .bytes(3, &payload.finish())
            .bytes(6, &context)
            .finish()
    }

    /// The client asking for the SKIN on ship 1000000000001.
    pub fn skin_request() -> Vec<u8> {
        let ship = Message::new().number(1, 1_000_000_000_001).finish();
        let body = Message::new().bytes(1, &ship).finish();

        envelope("eve_public.cosmetic.ship.api.GetRequest", &body)
    }

    #[test]
    fn a_ship_has_no_skin() {
        let request = Request::read(&skin_request()).unwrap();
        let answer = Fields::read(&request.answer(&server()).unwrap()).unwrap();

        assert_eq!(answer.bytes(2), b"request 1");
        assert_eq!(answer.number(3), 200);

        let payload = answer.message(5).unwrap();
        let kind = b"type.evetech.net/eve_public.cosmetic.ship.api.GetResponse";
        assert_eq!(payload.bytes(1), kind);

        let body = payload.message(2).unwrap();
        let state = body.message(1).unwrap();
        assert_eq!(state.message(1).unwrap().number(1), 90000001);
        assert_eq!(state.message(2).unwrap().number(1), 1_000_000_000_001);
        assert_eq!(state.message(3).unwrap().number(3), 1);
    }

    #[test]
    fn only_omega_accounts_have_a_license() {
        let (server, _) = bob_in_game();
        let request = envelope("eve_public.user.license.api.GetRequest", b"");
        let request = Request::read(&request).unwrap();

        let Answer::Done(body) = request.decide(&server) else {
            panic!("expected a license");
        };

        let license = Fields::read(&body).unwrap().message(1).unwrap();
        assert_eq!(license.message(2).unwrap().number(1), SUBSCRIPTION_END);

        let alpha = "UPDATE accounts SET omega = 0";
        server.lock_database().execute(alpha, []).unwrap();
        assert_eq!(request.decide(&server), Answer::Failed(NOT_FOUND));
    }

    #[test]
    fn there_is_no_plex() {
        let request = envelope("eve_public.plex.vault.api.BalanceRequest", b"");
        let request = Request::read(&request).unwrap();
        let answer = Fields::read(&request.answer(&server()).unwrap()).unwrap();

        let payload = answer.message(5).unwrap();
        let kind = b"type.evetech.net/eve_public.plex.vault.api.BalanceResponse";
        assert_eq!(payload.bytes(1), kind);

        let balance = payload.message(2).unwrap().message(1).unwrap();
        assert_eq!(balance.number(1), 0);
    }

    #[test]
    fn no_system_has_an_insurgency() {
        // The fields with the progress, and the field with the stage
        let cases = [("corruption", [1, 2, 3], 4), ("suppression", [1, 3, 4], 2)];

        for (kind, fields, stage) in cases {
            let name = format!("eve_public.pirate.{kind}.api.GetSystemInfoRequest");
            let request = Request::read(&envelope(&name, b"")).unwrap();
            let answer = Fields::read(&request.answer(&server()).unwrap()).unwrap();
            let body = answer.message(5).unwrap().message(2).unwrap();

            assert_eq!(answer.number(3), 200);
            assert_eq!(body.number(stage), 0);

            for field in fields {
                let progress = body.message(field).unwrap();
                assert_eq!((progress.number(1), progress.number(2)), (0, 1));
            }
        }

        assert_eq!(
            insurgency_stages(),
            [
                10, 4, 8, 1, 16, 5, 10, 4, 8, 2, 16, 5, 10, 4, 8, 3, 16, 5, 10, 4, 8, 4, 16, 5, 10,
                4, 8, 5, 16, 5
            ]
        );
    }

    #[test]
    fn a_failed_request_is_answered_with_its_status() {
        // Nobody is in the game
        let request = envelope("eve_public.character.skill.plan.GetAllRequest", b"");
        let request = Request::read(&request).unwrap();
        let answer = Fields::read(&request.answer(&server()).unwrap()).unwrap();

        let payload = answer.message(5).unwrap();
        let kind = b"type.evetech.net/eve_public.character.skill.plan.GetAllResponse";

        assert_eq!(answer.bytes(2), b"request 1");
        assert_eq!(answer.number(3), BAD_REQUEST);
        assert_eq!(payload.bytes(1), kind);
        assert_eq!(payload.bytes(2), b"");
    }

    #[test]
    fn some_requests_have_an_empty_answer() {
        let names = [
            "eve_public.plex.vault.transaction.api.GetAllLoggedForUser",
            "eve_public.plex.vault.transaction.api.GetStatistics",
            "eve_public.corporation.skill.plan.GetAll",
            "eve_public.entitlement.character.GetAll",
            "eve_public.sovereignty.skyhook.api.GetSolarSystemsWithTheftVulnerableSkyhooks",
            "eve_public.sovereignty.mercenaryden.activity.api.GetAll",
            "eve_public.stargate.lock.api.GetRestrictedSystems",
            "eve_public.achievement.reward.api.GetUnclaimed",
            "eve_public.corporationgoal.api.GetMineWithRewards",
            "eve_public.dailygoal.api.GetAllWithRewards",
            "eve_public.campaign.api.GetAll",
            "eve_public.cosmetic.ship.skin.thirdparty.license.api.GetOwned",
            "eve_public.cosmetic.ship.skin.thirdparty.draft.api.GetAllSaved",
            "eve_public.cosmetic.ship.skin.thirdparty.draft.api.GetSaveCapacity",
            "eve_public.cosmetic.ship.skin.thirdparty.sequencing.job.api.GetAllActive",
            "eve_public.cosmetic.market.skin.listing.api.GetAll",
            "eve_public.cosmetic.market.skin.listing.api.GetAllOwned",
            "eve_public.store.offer.api.GetAllByTag",
            "eve_public.dailygoal.api.GetAllCurrent",
            "eve_public.freelance.project.api.GetAllCommitted",
            "eve_public.freelance.project.api.GetAllUnredeemed",
            "eve_public.freelance.project.api.GetAllBroadcasted",
            "eve_public.sovereignty.mercenaryden.api.GetAllOwned",
        ];

        for name in names {
            let request = Request::read(&envelope(&format!("{name}Request"), b"")).unwrap();
            let answer = Fields::read(&request.answer(&server()).unwrap()).unwrap();

            let payload = answer.message(5).unwrap();
            let kind = format!("type.evetech.net/{name}Response");

            assert_eq!(answer.number(3), 200);
            assert_eq!(payload.bytes(1), kind.as_bytes());
            assert_eq!(payload.bytes(2), b"");
        }
    }

    #[test]
    fn other_requests_are_not_answered() {
        let request = Request::read(&envelope("eve_public.made.up.GetRequest", b"")).unwrap();

        assert_eq!(request.name, "eve_public.made.up.GetRequest");
        assert_eq!(request.answer(&server()), None);
    }

    #[test]
    fn a_request_before_a_character_is_selected_can_be_read() {
        let payload = Message::new().bytes(1, b"type.evetech.net/a.B").finish();
        let request = Request::read(&Message::new().bytes(3, &payload).finish()).unwrap();

        assert_eq!(request.name, "a.B");
        assert_eq!(request.character_id, 0);
    }
}
