//! The `search` and `lookupSvc` services: find characters, corporations, places and items by name.

use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved;
use crate::client::Server;
use crate::packet::Call;
use crate::services::Answer;
use crate::services::character_details::character_type;
use crate::services::values::{argument, integer_named, key_val, named, text, text_at};

/// The kinds of result, by the client's numbers. Agents, alliances, factions and structures don't
/// exist yet.
const CHARACTER: i64 = 2;
const CORPORATION: i64 = 3;
const CONSTELLATION: i64 = 6;
const SOLAR_SYSTEM: i64 = 7;
const REGION: i64 = 8;
const STATION: i64 = 9;
const ITEM_TYPE: i64 = 10;

/// The item type of every corporation.
const CORPORATION_TYPE: i64 = 2;

/// The most results of one kind. The client says there are too many from this number on.
const MOST_RESULTS: usize = 500;

/// Places with these IDs and up are only used for the Abyss and other instances.
const FIRST_HIDDEN_REGION: i64 = 12_000_000;
const FIRST_HIDDEN_CONSTELLATION: i64 = 22_000_000;
const FIRST_HIDDEN_SOLAR_SYSTEM: i64 = 32_000_000;

/// How a name has to match, chosen by the player in some windows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Rule {
    /// Each word typed is the start of a word in the name.
    WordStarts,
    /// Each word typed is a word in the name.
    Words,
    /// The words typed are in the name, next to each other and in the same order.
    Phrase,
    /// The words typed are the whole name.
    WholeName,
}

/// What the player typed.
struct Search {
    words: Vec<String>,
    rule: Rule,
}

pub fn call(call: &Call, server: &Server) -> Answer {
    match call.method.as_str() {
        "Query" => by_kind(call, server),
        "QuickQuery" => all_together(call, server),
        // The ones the player can declare war on. NPC corporations can't be, and there are no
        // others yet
        "LookupWarableCorporationsOrAlliances" => Answer::Result(PyValue::PyList(vec![])),
        "LookupOwners" => owners(call, server),
        _ => Answer::Unhandled,
    }
}

/// The characters and corporations with a name, for windows where the player picks one.
fn owners(call: &Call, server: &Server) -> Answer {
    let Some(typed) = text_at(&call.args, 0) else {
        return Answer::Unhandled;
    };

    let search = Search::new(&typed, Rule::WordStarts);

    let owner = |id: i64, name: &str, type_id: i64| {
        key_val(vec![
            ("ownerID", PyValue::PyInteger(id)),
            ("ownerName", text(name)),
            ("typeID", PyValue::PyInteger(type_id)),
        ])
    };

    let mut owners = Vec::new();
    let character_ids = find(CHARACTER, &search, server);
    let database = server.lock_database();

    for id in character_ids {
        match saved::find(&database, id) {
            Ok(Some(character)) => {
                let type_id = character_type(character.bloodline_id);
                owners.push(owner(id, &character.name, type_id));
            }
            Ok(None) => {}
            Err(error) => println!("Couldn't load character {id}: {error}"),
        }
    }

    for id in find(CORPORATION, &search, server) {
        if let Some(corporation) = server.game_data.corporations.get(&id) {
            owners.push(owner(id, &corporation.name, CORPORATION_TYPE));
        }
    }

    Answer::Result(PyValue::PyList(owners))
}

/// A list of IDs for each kind. The client sorts them by name.
fn by_kind(call: &Call, server: &Server) -> Answer {
    let (search, kinds) = match read_call(call) {
        Some(parts) => parts,
        None => return Answer::Unhandled,
    };

    let mut results = Vec::new();

    for kind in kinds {
        let found = find(kind, &search, server);

        if !found.is_empty() {
            results.push((PyValue::PyInteger(kind), id_list(found)));
        }
    }

    Answer::Result(PyValue::PyDict(results))
}

/// One list with the IDs of every kind.
fn all_together(call: &Call, server: &Server) -> Answer {
    let (search, kinds) = match read_call(call) {
        Some(parts) => parts,
        None => return Answer::Unhandled,
    };

    // Every corporation is an NPC corporation so far
    let hide_npcs = match named(&call.kwargs, "hideNPC") {
        Some(PyValue::PyInteger(hide)) => *hide != 0,
        Some(PyValue::PyBool(hide)) => *hide,
        _ => false,
    };

    let mut results = Vec::new();

    for kind in kinds {
        if kind == CORPORATION && hide_npcs {
            continue;
        }

        results.extend(find(kind, &search, server));
    }

    Answer::Result(id_list(results))
}

/// The search and the kinds to look for.
fn read_call(call: &Call) -> Option<(Search, Vec<i64>)> {
    let typed = text_at(&call.args, 0)?;

    let rule = match integer_named(&call.kwargs, "exact") {
        None | Some(0) => Rule::WordStarts,
        Some(1) => Rule::Words,
        Some(2) => Rule::Phrase,
        Some(3) => Rule::WholeName,
        Some(_) => return None,
    };

    let items = match argument(&call.args, 1) {
        Some(PyValue::PyList(items)) => items,
        Some(PyValue::PyTuple(items)) => items,
        _ => return None,
    };

    let mut kinds = Vec::new();

    for item in items {
        if let PyValue::PyInteger(kind) = item {
            kinds.push(*kind);
        }
    }

    Some((Search::new(&typed, rule), kinds))
}

fn find(kind: i64, search: &Search, server: &Server) -> Vec<i64> {
    let mut found = match kind {
        CHARACTER => characters(search, server),
        CORPORATION => corporations(search, &server.game_data),
        CONSTELLATION => constellations(search, &server.game_data),
        SOLAR_SYSTEM => solar_systems(search, &server.game_data),
        REGION => regions(search, &server.game_data),
        STATION => stations(search, &server.game_data),
        ITEM_TYPE => item_types(search, &server.game_data),
        _ => Vec::new(),
    };

    found.sort();
    found.truncate(MOST_RESULTS);
    found
}

fn characters(search: &Search, server: &Server) -> Vec<i64> {
    let names = saved::names(&server.lock_database());

    let names = match names {
        Ok(names) => names,
        Err(error) => {
            println!("Couldn't search the characters: {error}");
            return Vec::new();
        }
    };

    let mut found = Vec::new();

    for (id, name) in names {
        if search.matches(&name) {
            found.push(id);
        }
    }

    found
}

fn corporations(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for corporation in game_data.corporations.values() {
        if !corporation.closed && search.matches(&corporation.name) {
            found.push(corporation.id);
        }
    }

    found
}

fn constellations(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for constellation in game_data.constellations.values() {
        let hidden = constellation.id >= FIRST_HIDDEN_CONSTELLATION;

        if !hidden && search.matches(&constellation.name) {
            found.push(constellation.id);
        }
    }

    found
}

/// Wormhole systems are included here. The client has a kind for them, but never lists it.
fn solar_systems(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for system in game_data.solar_systems.values() {
        let hidden = system.id >= FIRST_HIDDEN_SOLAR_SYSTEM;

        if !hidden && search.matches(&system.name) {
            found.push(system.id);
        }
    }

    found
}

fn regions(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for region in game_data.regions.values() {
        let hidden = region.id >= FIRST_HIDDEN_REGION;

        if !hidden && search.matches(&region.name) {
            found.push(region.id);
        }
    }

    found
}

fn stations(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for station in game_data.stations.values() {
        if search.matches(&station.name) {
            found.push(station.id);
        }
    }

    found
}

fn item_types(search: &Search, game_data: &StaticData) -> Vec<i64> {
    let mut found = Vec::new();

    for item_type in game_data.types.values() {
        if item_type.published && search.matches(&item_type.name) {
            found.push(item_type.id);
        }
    }

    found
}

fn id_list(ids: Vec<i64>) -> PyValue {
    let mut list = Vec::new();

    for id in ids {
        list.push(PyValue::PyInteger(id));
    }

    PyValue::PyList(list)
}

impl Search {
    fn new(typed: &str, rule: Rule) -> Search {
        let mut words = Vec::new();

        for word in typed.to_lowercase().split_whitespace() {
            words.push(word.to_string());
        }

        Search { words, rule }
    }

    /// Capital letters don't matter. An empty search matches nothing.
    fn matches(&self, name: &str) -> bool {
        if self.words.is_empty() {
            return false;
        }

        let name = name.to_lowercase();
        let name_words: Vec<&str> = name.split_whitespace().collect();

        match self.rule {
            Rule::WordStarts => self
                .words
                .iter()
                .all(|typed| name_words.iter().any(|word| word.starts_with(typed))),
            Rule::Words => self
                .words
                .iter()
                .all(|typed| name_words.iter().any(|word| word == typed)),
            Rule::Phrase => name_words
                .windows(self.words.len())
                .any(|part| part == self.words),
            Rule::WholeName => name_words == self.words,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, call_to, create_character, server};

    fn ask(server: &Server, method: &str, typed: &str, kinds: Vec<i64>) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(vec![text(typed), id_list(kinds)]),
            kwargs: PyValue::PyDict(vec![(text("exact"), PyValue::PyInteger(0))]),
            ..call_to("search", method)
        };

        super::call(&call, server)
    }

    #[test]
    fn every_kind_is_found_by_name() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Little Bob");

        let cases = [
            ("bob", CHARACTER, bob),
            ("BOAT", CORPORATION, 5),
            ("north", CONSTELLATION, 20),
            ("bay", SOLAR_SYSTEM, 200),
            ("bay club", STATION, 2000),
            ("ding", ITEM_TYPE, 100),
        ];

        for (typed, kind, id) in cases {
            let expected = vec![(PyValue::PyInteger(kind), id_list(vec![id]))];
            let expected = Answer::Result(PyValue::PyDict(expected));

            assert_eq!(ask(&server, "Query", typed, vec![kind]), expected);
        }

        // Only the kinds with results are in the answer
        let all = (1..=13).collect();
        let expected = vec![
            (PyValue::PyInteger(CHARACTER), id_list(vec![bob])),
            (PyValue::PyInteger(SOLAR_SYSTEM), id_list(vec![200])),
            (PyValue::PyInteger(STATION), id_list(vec![2000])),
        ];
        let expected = Answer::Result(PyValue::PyDict(expected));

        assert_eq!(ask(&server, "Query", "little", all), expected);
    }

    #[test]
    fn a_quick_search_is_one_list() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Boat Bob");
        let kinds = vec![CHARACTER, CORPORATION];

        let found = ask(&server, "QuickQuery", "boat", kinds.clone());
        assert_eq!(found, Answer::Result(id_list(vec![bob, 5])));

        let call = Call {
            args: PyValue::PyTuple(vec![text("boat"), id_list(kinds)]),
            kwargs: PyValue::PyDict(vec![(text("hideNPC"), PyValue::PyInteger(1))]),
            ..call_to("search", "QuickQuery")
        };

        let without_npcs = super::call(&call, &server);
        assert_eq!(without_npcs, Answer::Result(id_list(vec![bob])));
    }

    #[test]
    fn owners_have_a_name_and_a_type() {
        let server = server();
        create_character(&server.lock_database(), ACCOUNT_ID, "Boat Bob");

        let lookup = |args| {
            let call = Call {
                args: PyValue::PyTuple(args),
                ..call_to("lookupSvc", "LookupOwners")
            };

            super::call(&call, &server)
        };

        let Answer::Result(PyValue::PyList(found)) = lookup(vec![text("boat")]) else {
            panic!("there's no list");
        };

        assert_eq!(found.len(), 2);
        assert!(found[0].to_string().contains("b\"Boat Bob\""));
        assert!(found[1].to_string().contains("b\"Boat Club\""));

        let nobody = lookup(vec![text("nobody")]);
        assert_eq!(nobody, Answer::Result(PyValue::PyList(vec![])));
        assert_eq!(lookup(vec![]), Answer::Unhandled);
    }

    #[test]
    fn some_things_are_not_found() {
        let mut server = server();
        let data = &mut server.game_data;

        data.types.get_mut(&100).unwrap().published = false;
        data.corporations.get_mut(&5).unwrap().closed = true;

        let mut system = data.solar_systems[&200].clone();
        system.id = FIRST_HIDDEN_SOLAR_SYSTEM;
        system.name = "Deep Water".to_string();
        data.solar_systems.insert(system.id, system);

        let nothing = Answer::Result(PyValue::PyDict(vec![]));

        for typed in ["dinghy", "boat club", "deep", "nobody", ""] {
            let kinds = vec![CHARACTER, CORPORATION, SOLAR_SYSTEM, ITEM_TYPE];
            assert_eq!(ask(&server, "Query", typed, kinds), nothing);
        }
    }

    #[test]
    fn the_rule_decides_what_matches() {
        let name = "Jita IV - Moon 4";

        let cases = [
            (Rule::WordStarts, "moo jit", true),
            (Rule::WordStarts, "oon", false),
            (Rule::Words, "moon jita", true),
            (Rule::Words, "moo jita", false),
            (Rule::Phrase, "moon 4", true),
            (Rule::Phrase, "4 moon", false),
            (Rule::WholeName, "jita iv - moon 4", true),
            (Rule::WholeName, "jita iv", false),
        ];

        for (rule, typed, expected) in cases {
            let search = Search::new(typed, rule);
            assert_eq!(search.matches(name), expected, "{rule:?}: {typed}");
        }
    }

    #[test]
    fn there_is_a_most_to_find() {
        let mut server = server();
        let rope = server.game_data.types[&101].clone();

        for id in 1000..2000 {
            let mut copy = rope.clone();
            copy.id = id;
            server.game_data.types.insert(id, copy);
        }

        let search = Search::new("rope", Rule::WordStarts);
        assert_eq!(find(ITEM_TYPE, &search, &server).len(), MOST_RESULTS);
    }
}
