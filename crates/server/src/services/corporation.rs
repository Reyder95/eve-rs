//! The character's corporation: its members, offices and wars.

use wire::{DbType, PyValue};

use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::services::character::asked_about;
use crate::services::character::decorations::medals;
use crate::services::corporation_details;
use crate::services::values::{empty_table, rowset, set, text};
use crate::services::{Answer, Caller};

const OFFICE_COLUMNS: &[(&str, DbType)] = &[
    ("leaseID", DbType::I8),
    ("stationID", DbType::I8),
    ("rentorID", DbType::I4),
    ("startDate", DbType::FileTime),
    ("rentalPeriod", DbType::I2),
    ("rentalPrice", DbType::Currency),
    ("billID", DbType::I4),
    ("dueDate", DbType::FileTime),
    ("officeID", DbType::I8),
    ("stationTypeID", DbType::I4),
    ("solarsystemID", DbType::I8),
];

/// The shares a character or corporation owns, with a row for each corporation they're from.
const SHARE_COLUMNS: &[&str] = &["corporationID", "shares"];

/// How many titles a corporation can give its members.
const TITLES: i64 = 16;

/// Answers for `corpRegistry`, `corporationSvc`, `corpmgr`, `officeManager`, `warRegistry`,
/// `warsInfoMgr`, `peaceTreatyMgr`, `itemLocking`, `voteManager`, `corpRecProxy` and
/// `allianceRegistry`.
pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "GetPublicInfo" => corporation_details::public_info(call, server),
        "GetCorporations" => corporation_details::corporation_row(call, server),
        "GetCorporation" => corporation_details::own_corporation_row(caller, server),
        // What an NPC corporation buys and sells on the market. Nothing yet
        "GetCorpInfo" => Answer::Result(PyValue::PyList(vec![])),
        "GetCorporationIDForCharacter" => match asked_about(call, server) {
            Ok(character) => Answer::Result(PyValue::PyInteger(character.corporation_id)),
            Err(answer) => *answer,
        },
        "GetInfoWindowDataForChar" => membership(call, server),
        "GetEmployementRecordAndCharacterTransfers" => employment(call, server),
        // Corporations award medals
        "GetMedalsReceived" => Answer::Result(medals()),
        // The names of the corporation's members. An NPC corporation doesn't list its members
        // yet
        "GetEveOwners" => Answer::Result(PyValue::PyList(vec![])),
        "GetAggressionSettings" => Answer::Result(aggression_settings()),
        "GetMyCorporationsOffices" => Answer::Result(empty_table(OFFICE_COLUMNS)),
        // Where the corporation has offices or items
        "GetAssetInventory" => Answer::Result(PyValue::PyList(vec![])),
        // The labels for the corporation's contacts
        "GetLabels" => Answer::Result(PyValue::PyDict(vec![])),
        // The fights its members won and lost
        "GetRecentKills" => Answer::Result(PyValue::PyList(vec![])),
        "GetRecentLosses" => Answer::Result(PyValue::PyList(vec![])),
        // Only shareholders and directors can, and an NPC corporation has neither
        "CanViewVotes" => Answer::Result(PyValue::PyBool(false)),
        "GetWars" => Answer::Result(PyValue::PyDict(vec![])),
        "GetWarsByOwnerID" => Answer::Result(PyValue::PyList(vec![])),
        "GetWarsByOwners" => Answer::Result(PyValue::PyDict(vec![])),
        // Offers to surrender, or to join a war as an ally
        "GetNegotiations" => Answer::Result(PyValue::PyList(vec![])),
        // The ones the corporation has to keep, then the ones others have to keep with it
        "GetPeaceTreatiesForSession" => {
            Answer::Result(PyValue::PyTuple(vec![PyValue::PyList(vec![]); 2]))
        }
        // The largest alliances
        "GetRankedAlliances" => Answer::Result(PyValue::PyList(vec![])),
        // Ads to recruit players: the ones a search finds, then the ones of a corporation
        "SearchCorpAds" => Answer::Result(PyValue::PyList(vec![])),
        "GetRecruitmentAdsByCorpID" => Answer::Result(PyValue::PyList(vec![])),
        "GetRecruitmentAdsForCorporation" => Answer::Result(PyValue::PyList(vec![])),
        // Nobody owns shares yet
        "GetSharesByShareholder" => Answer::Result(rowset(SHARE_COLUMNS, vec![])),
        // To join other corporations
        "GetMyApplications" => Answer::Result(PyValue::PyDict(vec![])),
        // The items the corporation has locked in a station, by their IDs. The client looks in
        // here before it moves any item, and None stops the move
        "GetItemsByLocation" => Answer::Result(PyValue::PyDict(vec![])),
        "GetLockedItemLocations" => Answer::Result(set(vec![])),
        _ => Answer::Unhandled,
    }
}

/// A character's corporation and their titles in it. None is a title they don't have.
fn membership(call: &Call, server: &Server) -> Answer {
    let character = match asked_about(call, server) {
        Ok(character) => character,
        Err(answer) => return *answer,
    };

    let corporation = PyValue::PyInteger(character.corporation_id);

    let mut fields = vec![
        (text("corpID"), corporation),
        (text("allianceID"), PyValue::PyNone),
        (text("factionID"), PyValue::PyNone),
        (text("title"), text("")),
    ];

    for number in 1..=TITLES {
        fields.push((text(&format!("title{number}")), PyValue::PyNone));
    }

    Answer::Result(PyValue::PyObject {
        name: "util.KeyVal".to_string(),
        args: Box::new(PyValue::PyDict(fields)),
    })
}

/// The corporations a character has been in, newest first, then the times the character was sold
/// to another account. Nobody can change corporations yet, so there's only the first one.
fn employment(call: &Call, server: &Server) -> Answer {
    let character = match asked_about(call, server) {
        Ok(character) => character,
        Err(answer) => return *answer,
    };

    let joined = clock::from_unix_seconds(character.created_at);

    // The last one is whether the corporation has closed
    let columns = ["corporationID", "startDate", "deleted"];

    let first = vec![
        PyValue::PyInteger(character.corporation_id),
        PyValue::PyInteger(joined),
        PyValue::PyInteger(0),
    ];

    Answer::Result(PyValue::PyTuple(vec![
        rowset(&columns, vec![first]),
        PyValue::PyList(vec![]),
    ]))
}

/// Whether members can attack each other. These values are the recording's, which is also an NPC
/// corporation.
fn aggression_settings() -> PyValue {
    let fields = vec![
        (text("_enableAfter"), PyValue::PyNone),
        (text("_disableAfter"), PyValue::PyInteger(0)),
    ];

    PyValue::PyObject {
        name: "crimewatch.corp_aggression.settings.AggressionSettings".to_string(),
        args: Box::new(PyValue::PyDict(fields)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    fn ask_about_bob(service: &str, method: &str) -> String {
        let (server, caller) = bob_in_game();

        server
            .lock_database()
            .execute("UPDATE characters SET created_at = 0", [])
            .unwrap();

        let mut call = call_to(service, method);
        call.args = PyValue::PyTuple(vec![PyValue::PyInteger(90_000_001)]);

        match super::call(&call, &caller, &server) {
            Answer::Result(answer) => answer.to_string(),
            other => panic!("expected a result, got {other:?}"),
        }
    }

    #[test]
    fn a_character_has_a_corporation_without_titles() {
        let answer = ask_about_bob("corpRegistry", "GetInfoWindowDataForChar");
        let start = "util.KeyVal({b\"corpID\": 5, b\"allianceID\": None, b\"factionID\": None, \
            b\"title\": b\"\", b\"title1\": None, ";

        assert!(answer.starts_with(start), "{answer}");
        assert!(answer.ends_with("b\"title16\": None})"), "{answer}");

        let corporation = ask_about_bob("corpmgr", "GetCorporationIDForCharacter");
        assert_eq!(corporation, "5");
    }

    #[test]
    fn a_character_has_only_been_in_their_first_corporation() {
        assert_eq!(
            ask_about_bob(
                "corporationSvc",
                "GetEmployementRecordAndCharacterTransfers"
            ),
            "(eve.common.script.sys.rowset.Rowset({b\"header\": [b\"corporationID\", \
             b\"startDate\", b\"deleted\"], b\"RowClass\": util.Row, \
             b\"lines\": [[5, 116444736000000000, 0]]}), [])"
        );
    }

    // The recording's #114
    #[test]
    fn the_aggression_settings_are_the_recordings() {
        assert_eq!(
            answer_in_game("corpRegistry", "GetAggressionSettings"),
            "crimewatch.corp_aggression.settings.AggressionSettings(\
             {b\"_enableAfter\": None, b\"_disableAfter\": 0})"
        );
    }

    #[test]
    fn no_items_are_locked() {
        let locations = answer_in_game("itemLocking", "GetLockedItemLocations");

        assert_eq!(answer_in_game("itemLocking", "GetItemsByLocation"), "{}");
        assert_eq!(locations, "ObjectEx1((__builtin__.set, ([],)))");
    }

    #[test]
    fn there_are_no_fights_or_votes() {
        assert_eq!(answer_in_game("corpRegistry", "GetRecentKills"), "[]");
        assert_eq!(answer_in_game("corpRegistry", "GetRecentLosses"), "[]");
        assert_eq!(answer_in_game("voteManager", "CanViewVotes"), "False");
    }

    #[test]
    fn there_are_no_alliances_ads_or_treaties() {
        let alliances = answer_in_game("allianceRegistry", "GetRankedAlliances");
        let treaties = answer_in_game("peaceTreatyMgr", "GetPeaceTreatiesForSession");

        assert_eq!(alliances, "[]");
        assert_eq!(treaties, "([], [])");
        assert_eq!(answer_in_game("corpRecProxy", "SearchCorpAds"), "[]");
        assert_eq!(answer_in_game("warRegistry", "GetNegotiations"), "[]");
        assert_eq!(answer_in_game("warsInfoMgr", "GetWarsByOwners"), "{}");
    }

    #[test]
    fn nobody_owns_shares() {
        assert_eq!(
            answer_in_game("corpRegistry", "GetSharesByShareholder"),
            "eve.common.script.sys.rowset.Rowset({b\"header\": [b\"corporationID\", \
             b\"shares\"], b\"RowClass\": util.Row, b\"lines\": []})"
        );
    }

    // The recording's #144
    #[test]
    fn there_are_no_offices_or_wars() {
        let offices = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"leaseID\", 20), \
            (b\"stationID\", 20), (b\"rentorID\", 3), (b\"startDate\", 64), \
            (b\"rentalPeriod\", 2), (b\"rentalPrice\", 6), (b\"billID\", 3), \
            (b\"dueDate\", 64), (b\"officeID\", 20), (b\"stationTypeID\", 3), \
            (b\"solarsystemID\", 20)),)))}))";

        assert_eq!(
            answer_in_game("officeManager", "GetMyCorporationsOffices"),
            offices
        );

        assert_eq!(answer_in_game("warRegistry", "GetWars"), "{}");
        assert_eq!(answer_in_game("warsInfoMgr", "GetWarsByOwnerID"), "[]");
        assert_eq!(answer_in_game("corporationSvc", "GetCorpInfo"), "[]");
    }
}
