//! The requests the client makes over the public gateway.
//!
//! Each request comes in an envelope with an ID, and the answer carries the same ID back. The
//! client waits a few seconds for each answer, and some of what it draws waits with it.

use super::protobuf::{Fields, Message};

const OK: u64 = 200;

/// Comes before the name of each message, as the client sends it.
const TYPE_PREFIX: &str = "type.evetech.net/";

/// A request, taken out of its envelope.
#[derive(Debug, PartialEq)]
pub struct Request {
    id: Vec<u8>,
    /// The character that's asking, or 0 before one is selected.
    character_id: u64,
    pub name: String,
    body: Vec<u8>,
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
    pub fn answer(&self) -> Option<Vec<u8>> {
        match self.name.as_str() {
            "eve_public.cosmetic.ship.api.GetRequest" => {
                let body = self.ship_skin()?;
                Some(self.envelope("eve_public.cosmetic.ship.api.GetResponse", &body))
            }
            "eve_public.plex.vault.api.BalanceRequest" => {
                let name = "eve_public.plex.vault.api.BalanceResponse";
                Some(self.envelope(name, &plex_balance()))
            }
            // The wallet's PLEX tabs. An empty answer means no transactions
            "eve_public.plex.vault.transaction.api.GetAllLoggedForUserRequest" => {
                let name = "eve_public.plex.vault.transaction.api.GetAllLoggedForUserResponse";
                Some(self.envelope(name, b""))
            }
            "eve_public.plex.vault.transaction.api.GetStatisticsRequest" => {
                let name = "eve_public.plex.vault.transaction.api.GetStatisticsResponse";
                Some(self.envelope(name, b""))
            }
            "eve_public.character.skill.plan.GetActiveRequest" => {
                let name = "eve_public.character.skill.plan.GetActiveResponse";
                Some(self.envelope(name, &no_active_skill_plan()))
            }
            // The logos the character can put on their ships. An empty answer means none
            "eve_public.entitlement.character.GetAllRequest" => {
                let name = "eve_public.entitlement.character.GetAllResponse";
                Some(self.envelope(name, b""))
            }
            // One of the map's filters. An empty answer means no solar systems
            "eve_public.sovereignty.skyhook.api.GetSolarSystemsWithTheftVulnerableSkyhooksRequest" =>
            {
                let name = "eve_public.sovereignty.skyhook.api.\
                    GetSolarSystemsWithTheftVulnerableSkyhooksResponse";
                Some(self.envelope(name, b""))
            }
            _ => None,
        }
    }

    fn envelope(&self, name: &str, body: &[u8]) -> Vec<u8> {
        let kind = format!("{TYPE_PREFIX}{name}");
        let payload = Message::new().bytes(1, kind.as_bytes()).bytes(2, body);

        Message::new()
            .bytes(2, &self.id)
            .number(3, OK)
            .bytes(5, &payload.finish())
            .finish()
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

/// Skill plans aren't built yet. The client reads an ID of all zeros as no plan. Its Skills button
/// shows nothing in training until this is answered.
fn no_active_skill_plan() -> Vec<u8> {
    let plan = Message::new().bytes(1, &[0; 16]).finish();

    Message::new().bytes(1, &plan).finish()
}

#[cfg(test)]
pub mod tests {
    use super::*;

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
        let answer = Fields::read(&request.answer().unwrap()).unwrap();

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
    fn there_is_no_plex() {
        let request = envelope("eve_public.plex.vault.api.BalanceRequest", b"");
        let request = Request::read(&request).unwrap();
        let answer = Fields::read(&request.answer().unwrap()).unwrap();

        let payload = answer.message(5).unwrap();
        let kind = b"type.evetech.net/eve_public.plex.vault.api.BalanceResponse";
        assert_eq!(payload.bytes(1), kind);

        let balance = payload.message(2).unwrap().message(1).unwrap();
        assert_eq!(balance.number(1), 0);
    }

    #[test]
    fn there_is_no_active_skill_plan() {
        let request = envelope("eve_public.character.skill.plan.GetActiveRequest", b"");
        let request = Request::read(&request).unwrap();
        let answer = Fields::read(&request.answer().unwrap()).unwrap();

        let payload = answer.message(5).unwrap();
        let kind = b"type.evetech.net/eve_public.character.skill.plan.GetActiveResponse";
        assert_eq!(payload.bytes(1), kind);

        let plan = payload.message(2).unwrap().message(1).unwrap();
        assert_eq!(plan.bytes(1), [0; 16]);
    }

    #[test]
    fn some_requests_have_an_empty_answer() {
        let names = [
            "eve_public.plex.vault.transaction.api.GetAllLoggedForUser",
            "eve_public.plex.vault.transaction.api.GetStatistics",
            "eve_public.entitlement.character.GetAll",
            "eve_public.sovereignty.skyhook.api.GetSolarSystemsWithTheftVulnerableSkyhooks",
        ];

        for name in names {
            let request = Request::read(&envelope(&format!("{name}Request"), b"")).unwrap();
            let answer = Fields::read(&request.answer().unwrap()).unwrap();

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
        assert_eq!(request.answer(), None);
    }

    #[test]
    fn a_request_before_a_character_is_selected_can_be_read() {
        let payload = Message::new().bytes(1, b"type.evetech.net/a.B").finish();
        let request = Request::read(&Message::new().bytes(3, &payload).finish()).unwrap();

        assert_eq!(request.name, "a.B");
        assert_eq!(request.character_id, 0);
    }
}
