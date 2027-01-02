//! The `reprocessingSvc` service, for the Reprocessing Plant: breaking items down into what they're
//! made of.

use std::collections::BTreeMap;

use dogma::Levels;
use rusqlite::Connection;
use static_data::{Material, StaticData};
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::{skills, wallet};
use crate::client::Server;
use crate::items::{self, Change, Item};
use crate::packet::Call;
use crate::services::fitting::slots::Slot;
use crate::services::inventory::places::{
    Place, Problem, check_room, find_item, find_place, item_ids, refusal, refused, type_of,
    unit_volume,
};
use crate::services::inventory::trash::remove_contents;
use crate::services::market::average_price;
use crate::services::values::{argument, entries, integer_at, key_val};
use crate::services::{Answer, Caller};

/// The part of the materials an NPC station gets out of an item, before skills.
const STATION_YIELD: f64 = 0.5;

/// The part of what comes out that the station is paid for, in ISK. Standings will lower it.
const STATION_TAX: f64 = 0.05;

const REPROCESSING: i64 = 3385;
const REPROCESSING_EFFICIENCY: i64 = 3389;
const SCRAPMETAL_PROCESSING: i64 = 12196;

/// The attribute for how many percent a skill adds to the yield with each level.
const YIELD_BONUS: i64 = 379;

/// The attribute for the skill an ore has of its own. Everything else is scrap metal.
const ORE_SKILL: i64 = 790;

/// Makes up for decimals that aren't exact, such as 114.99999999999999 instead of 115.
const ROUNDING: f64 = 0.000001;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    match call.method.as_str() {
        "GetQuotes" => quotes(call, character, server),
        "Reprocess" => reprocess(call, character, server),
        _ => Answer::Unhandled,
    }
}

/// What an item gives when it's reprocessed.
struct Quote {
    portions: i64,
    /// How many of the stack don't make up a whole portion. They stay as they are.
    left_over: i64,
    /// The part of the materials the character gets. 1 is all of them.
    efficiency: f64,
    recovered: Vec<Recovered>,
}

struct Recovered {
    type_id: i64,
    received: i64,
    lost: i64,
    /// In cents.
    tax: i64,
}

impl Quote {
    /// In cents.
    fn tax(&self) -> i64 {
        self.recovered
            .iter()
            .fold(0, |total, material| total.saturating_add(material.tax))
    }
}

/// None if the character would get nothing for it.
fn quote(item: &Item, levels: &Levels, game_data: &StaticData) -> Option<Quote> {
    let item_type = game_data.types.get(&item.type_id)?;
    let materials = game_data.materials.get(&item.type_id)?;

    let portion = item_type.portion_size.max(1);
    let portions = item.quantity / portion;
    let efficiency = efficiency(item.type_id, levels, game_data);

    let recovered: Vec<Recovered> = materials
        .iter()
        .map(|material| recover(material, portions, efficiency, game_data))
        .collect();

    let gives_something = recovered.iter().any(|material| material.received > 0);

    gives_something.then_some(Quote {
        portions,
        left_over: item.quantity % portion,
        efficiency,
        recovered,
    })
}

fn recover(
    material: &Material,
    portions: i64,
    efficiency: f64,
    game_data: &StaticData,
) -> Recovered {
    let all = material.quantity.saturating_mul(portions);
    let received = (all as f64 * efficiency + ROUNDING) as i64;

    let price = game_data.types.get(&material.type_id);
    let price = price.and_then(average_price).unwrap_or(0.0);
    let tax = received as f64 * price * STATION_TAX;

    Recovered {
        type_id: material.type_id,
        received,
        lost: all - received,
        tax: (tax * 100.0).round() as i64,
    }
}

/// The station's yield with the character's skills. The client works out the same number to show it.
fn efficiency(type_id: i64, levels: &Levels, game_data: &StaticData) -> f64 {
    let attribute = |type_id, attribute_id| {
        let attributes = game_data.attributes.get(&type_id)?;
        attributes.get(&attribute_id).copied()
    };

    let skills = match attribute(type_id, ORE_SKILL) {
        Some(skill) => vec![REPROCESSING, REPROCESSING_EFFICIENCY, skill as i64],
        None => vec![SCRAPMETAL_PROCESSING],
    };

    let bonuses = skills.into_iter().map(|skill| {
        let level = levels.get(&skill).copied().unwrap_or(0);
        let percent = attribute(skill, YIELD_BONUS).unwrap_or(0.0);

        1.0 + level as f64 * percent / 100.0
    });

    (STATION_YIELD * bonuses.product::<f64>()).min(1.0)
}

/// What the items give: (items by ID, the ship the character is in). The answer is the tax, the
/// station's yield for each type, and a quote for each item that can be reprocessed.
fn quotes(call: &Call, character: &Character, server: &Server) -> Answer {
    let Some(asked) = argument(&call.args, 0) else {
        return Answer::Unhandled;
    };

    match find_quotes(asked, character, server) {
        Ok(quotes) => {
            // None is for the types that aren't listed
            let station_yield = vec![(PyValue::PyNone, PyValue::PyFloat(STATION_YIELD))];

            Answer::Result(PyValue::PyTuple(vec![
                PyValue::PyFloat(STATION_TAX),
                PyValue::PyDict(station_yield),
                PyValue::PyDict(quotes),
            ]))
        }
        Err(problem) => refusal(problem),
    }
}

fn find_quotes(
    asked: &PyValue,
    character: &Character,
    server: &Server,
) -> Result<Vec<(PyValue, PyValue)>, Problem> {
    let database = server.lock_database();
    let levels = skills::levels(&database, character.id)?;
    let mut quotes = Vec::new();

    for (id, _) in entries(asked) {
        let PyValue::PyInteger(id) = id else {
            continue;
        };

        // An item that's out of reach can't be reprocessed, and the others still can
        let item = match find_item(&database, character, *id) {
            Ok(item) => item,
            Err(Problem::Refused(_)) => continue,
            Err(problem) => return Err(problem),
        };

        if let Some(quote) = quote(&item, &levels, &server.game_data) {
            quotes.push((PyValue::PyInteger(item.id), quote_values(&item, &quote)));
        }
    }

    Ok(quotes)
}

fn quote_values(item: &Item, quote: &Quote) -> PyValue {
    let recovered = quote.recovered.iter().map(|material| {
        key_val(vec![
            ("typeID", PyValue::PyInteger(material.type_id)),
            ("client", PyValue::PyInteger(material.received)),
            ("unrecoverable", PyValue::PyInteger(material.lost)),
            ("iskCost", PyValue::PyFloat(wallet::to_isk(material.tax))),
        ])
    });

    let processed = item.quantity - quote.left_over;

    key_val(vec![
        ("itemID", PyValue::PyInteger(item.id)),
        ("typeID", PyValue::PyInteger(item.type_id)),
        ("quantityToProcess", PyValue::PyInteger(processed)),
        ("leftOvers", PyValue::PyInteger(quote.left_over)),
        ("portions", PyValue::PyInteger(quote.portions)),
        ("efficiency", PyValue::PyFloat(quote.efficiency)),
        ("recoverables", PyValue::PyList(recovered.collect())),
        (
            "totalISKCost",
            PyValue::PyFloat(wallet::to_isk(quote.tax())),
        ),
    ])
}

/// What reprocessing did.
struct Outcome {
    /// The items that were reprocessed.
    ids: Vec<i64>,
    /// How many the character got of each type.
    received: BTreeMap<i64, i64>,
    changes: Vec<Change>,
    /// In cents.
    balance: i64,
}

/// Reprocesses the items: (items, where they are, owner, where the materials go, its flag). The
/// answer is the items that were reprocessed, and how many came out of each type.
fn reprocess(call: &Call, character: &Character, server: &Server) -> Answer {
    let Some(ids) = item_ids(&call.args, 0) else {
        return Answer::Unhandled;
    };

    let owner = integer_at(&call.args, 2);

    if owner.is_some_and(|owner| owner != character.id) {
        return Answer::Refused("The materials can't go to another owner.".to_string());
    }

    let output = integer_at(&call.args, 3).zip(integer_at(&call.args, 4));

    let outcome = run(
        &mut server.lock_database(),
        &server.game_data,
        character,
        &ids,
        output,
    );

    match outcome {
        Ok(outcome) => {
            let ids = outcome.ids.into_iter().map(PyValue::PyInteger).collect();

            let received = outcome
                .received
                .into_iter()
                .map(|(type_id, count)| (PyValue::PyInteger(type_id), PyValue::PyInteger(count)))
                .collect();

            Answer::Paid {
                result: PyValue::PyTuple(vec![PyValue::PyList(ids), PyValue::PyDict(received)]),
                changes: outcome.changes,
                balance: outcome.balance,
            }
        }
        Err(problem) => refusal(problem),
    }
}

/// The materials go to the place and flag in `output`, or to where the first item was. When one of
/// the items can't be reprocessed, such as the ship the character is in, none of them are.
fn run(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    ids: &[i64],
    output: Option<(i64, i64)>,
) -> Result<Outcome, Problem> {
    // Nothing is saved until the commit
    let transaction = database.transaction()?;
    let levels = skills::levels(&transaction, character.id)?;

    let mut output = output;
    let mut processed = Vec::new();
    let mut received = BTreeMap::new();
    let mut changes = Vec::new();
    let mut tax: i64 = 0;

    for id in ids {
        let item = find_item(&transaction, character, *id)?;
        check_can_reprocess(&transaction, character, &item)?;

        // Items that give nothing are left alone
        let Some(quote) = quote(&item, &levels, game_data) else {
            continue;
        };

        output.get_or_insert((item.location_id, item.flag_id));
        processed.push(item.id);
        tax = tax.saturating_add(quote.tax());

        for material in &quote.recovered {
            let total: &mut i64 = received.entry(material.type_id).or_insert(0);
            *total = total.saturating_add(material.received);
        }

        // Only rigs can still be in there
        remove_contents(&transaction, character, item.id, &mut changes)?;

        changes.push(if quote.left_over > 0 {
            items::change_quantity(&transaction, &item, quote.left_over)?
        } else {
            items::remove(&transaction, &item)?
        });
    }

    let Some((place_id, flag_id)) = output.filter(|_| !processed.is_empty()) else {
        return Err(refused("These items can't be reprocessed."));
    };

    received.retain(|_, quantity| *quantity > 0);

    let place = find_place(&transaction, game_data, character, place_id, Some(flag_id))?;
    let added = add_materials(&transaction, game_data, character, &place, &received)?;

    for change in added {
        items::record(&mut changes, change);
    }

    let Some(balance) = wallet::withdraw(&transaction, character.id, tax)? else {
        let tax = wallet::to_isk(tax);
        let reason = format!("You don't have the {tax:.2} ISK this costs.");

        return Err(Problem::Refused(reason));
    };

    transaction.commit()?;

    Ok(Outcome {
        ids: processed,
        received,
        changes,
        balance,
    })
}

fn check_can_reprocess(
    database: &Connection,
    character: &Character,
    item: &Item,
) -> Result<(), Problem> {
    if character.ship_id == Some(item.id) {
        return Err(refused("The ship you're in can't be reprocessed."));
    }

    if Slot::of_flag(item.flag_id).is_some() {
        return Err(refused("Fitted items can't be reprocessed."));
    }

    let contents = items::in_location(database, item.id, character.id)?;

    // Rigs can't be taken out, so they're destroyed with the ship
    if contents
        .iter()
        .all(|content| Slot::of_flag(content.flag_id) == Some(Slot::Rig))
    {
        Ok(())
    } else {
        Err(refused(
            "There are items in this ship. Take them out first.",
        ))
    }
}

/// Puts the materials with the ones of the same type that are already there.
fn add_materials(
    database: &Connection,
    game_data: &StaticData,
    character: &Character,
    place: &Place,
    received: &BTreeMap<i64, i64>,
) -> Result<Vec<Change>, Problem> {
    let mut changes = Vec::new();
    let mut volume = 0.0;

    for (&type_id, &quantity) in received {
        if quantity > items::LARGEST_STACK {
            return Err(refused(
                "This gives more than one stack can hold. Reprocess fewer items at once.",
            ));
        }

        let stacks = items::of_type(database, type_id, character.id, place.id, place.flag_id)?;

        let stack = stacks
            .into_iter()
            .find(|stack| !stack.assembled && stack.quantity <= items::LARGEST_STACK - quantity);

        let change = match stack {
            Some(stack) => items::change_quantity(database, &stack, stack.quantity + quantity)?,
            None => Change {
                before: None,
                after: items::create_stack(
                    database,
                    type_id,
                    character.id,
                    place.id,
                    place.flag_id,
                    quantity,
                )?,
            },
        };

        let material = type_of(&change.after, game_data)?;
        place.check_takes(material, game_data)?;
        volume += unit_volume(&change.after, material) * quantity as f64;

        changes.push(change);
    }

    check_room(database, game_data, character, place, volume)?;
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::inventory::moving::tests::{SHIP_ID, STATION_ID, bob, number};
    use crate::services::tests::{bob_in_game, call_to};
    use static_data::Attributes;

    const DINGHY: i64 = 100;
    const ROPE: i64 = 101;
    const RIG_FLAG: i64 = 92;

    /// Bob, in a game where a dinghy is made of 11 rope.
    fn bob_with_materials() -> (Server, Caller) {
        let (mut server, caller) = bob_in_game();

        let rope = Material {
            type_id: ROPE,
            quantity: 11,
        };

        server.game_data.materials.insert(DINGHY, vec![rope]);
        (server, caller)
    }

    fn give(server: &Server, type_id: i64, owner: i64, quantity: i64) -> i64 {
        let database = server.lock_database();
        let item =
            items::create_stack(&database, type_id, owner, STATION_ID, HANGAR_FLAG, quantity);

        item.unwrap().id
    }

    fn saved(server: &Server, id: i64) -> Option<Item> {
        items::find(&server.lock_database(), id).unwrap()
    }

    fn balance(server: &Server, caller: &Caller) -> i64 {
        wallet::find_balance(&server.lock_database(), bob(caller).id).unwrap()
    }

    fn reprocess_call(ids: &[i64], owner: PyValue, place: PyValue, flag: PyValue) -> Call {
        let ids = ids.iter().copied().map(number).collect();

        Call {
            args: PyValue::PyTuple(vec![
                PyValue::PyList(ids),
                number(STATION_ID),
                owner,
                place,
                flag,
            ]),
            ..call_to("reprocessingSvc", "Reprocess")
        }
    }

    /// Reprocesses into the hangar.
    fn to_hangar(ids: &[i64], caller: &Caller, server: &Server) -> Answer {
        let owner = number(bob(caller).id);
        let call = reprocess_call(ids, owner, number(STATION_ID), number(HANGAR_FLAG));

        super::call(&call, caller, server)
    }

    fn refused_with(reason: &str) -> Answer {
        Answer::Refused(reason.to_string())
    }

    #[test]
    fn skills_raise_the_yield() {
        let (mut server, _) = bob_in_game();

        let skills = [
            (REPROCESSING, 3.0),
            (REPROCESSING_EFFICIENCY, 2.0),
            (SCRAPMETAL_PROCESSING, 2.0),
            (700, 2.0),
        ];

        for (skill, bonus) in skills {
            let attributes = Attributes::from([(YIELD_BONUS, bonus)]);
            server.game_data.attributes.insert(skill, attributes);
        }

        let ore = Attributes::from([(ORE_SKILL, 700.0)]);
        server.game_data.attributes.insert(ROPE, ore);

        let all_at_five: Levels = skills.iter().map(|(skill, _)| (*skill, 5)).collect();
        let game_data = &server.game_data;

        assert_eq!(efficiency(ROPE, &Levels::new(), game_data), 0.5);
        assert_eq!(efficiency(DINGHY, &all_at_five, game_data), 0.55);

        // 50% with 15%, 10% and 10% more
        let of_ore = efficiency(ROPE, &all_at_five, game_data);
        assert!((of_ore - 0.69575).abs() < ROUNDING, "{of_ore}");
    }

    #[test]
    fn a_quote_says_what_comes_out() {
        let (server, caller) = bob_with_materials();
        let bob_id = bob(&caller).id;

        let dinghies = give(&server, DINGHY, bob_id, 3);
        let rope = give(&server, ROPE, bob_id, 3);
        let theirs = give(&server, DINGHY, 999, 3);

        let asked = [dinghies, rope, theirs].map(|id| (number(id), PyValue::PyNone));

        let call = Call {
            args: PyValue::PyTuple(vec![PyValue::PyDict(asked.to_vec()), number(SHIP_ID)]),
            ..call_to("reprocessingSvc", "GetQuotes")
        };

        let Answer::Result(answer) = super::call(&call, &caller, &server) else {
            panic!("expected a result");
        };

        assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);

        // Half of 33 rope, rounded down. A rope costs 2 ISK, and the station takes 5%
        let expected = format!(
            "(0.05, {{None: 0.5}}, {{{dinghies}: util.KeyVal({{b\"itemID\": {dinghies}, \
            b\"typeID\": 100, b\"quantityToProcess\": 3, b\"leftOvers\": 0, b\"portions\": 3, \
            b\"efficiency\": 0.5, b\"recoverables\": [util.KeyVal({{b\"typeID\": 101, \
            b\"client\": 16, b\"unrecoverable\": 17, b\"iskCost\": 1.6}})], \
            b\"totalISKCost\": 1.6}})}})"
        );

        assert_eq!(answer.to_string(), expected);
    }

    #[test]
    fn items_become_materials_for_isk() {
        let (server, caller) = bob_with_materials();
        let bob_id = bob(&caller).id;

        let dinghies = give(&server, DINGHY, bob_id, 3);
        let rope = give(&server, ROPE, bob_id, 4);

        let Answer::Paid {
            result,
            changes,
            balance: left,
        } = to_hangar(&[dinghies, rope], &caller, &server)
        else {
            panic!("expected it to be paid");
        };

        assert_eq!(result.to_string(), format!("([{dinghies}], {{101: 16}})"));
        assert_eq!(changes.len(), 2);

        assert_eq!(saved(&server, dinghies), None);
        assert_eq!(saved(&server, rope).unwrap().quantity, 20);

        assert_eq!(left, 10_000_000 - 160);
        assert_eq!(balance(&server, &caller), left);
    }

    #[test]
    fn a_part_of_a_portion_stays() {
        let (mut server, caller) = bob_with_materials();
        let dinghy = server.game_data.types.get_mut(&DINGHY).unwrap();
        dinghy.portion_size = 2;

        let dinghies = give(&server, DINGHY, bob(&caller).id, 5);
        let single = give(&server, DINGHY, bob(&caller).id, 1);

        let Answer::Paid { result, .. } = to_hangar(&[dinghies, single], &caller, &server) else {
            panic!("expected it to be paid");
        };

        assert_eq!(result.to_string(), format!("([{dinghies}], {{101: 11}})"));
        assert_eq!(saved(&server, dinghies).unwrap().quantity, 1);
        assert_eq!(saved(&server, single).unwrap().quantity, 1);
    }

    #[test]
    fn without_a_place_the_materials_stay_where_the_item_was() {
        let (server, caller) = bob_with_materials();
        let bob_id = bob(&caller).id;

        let dinghy = {
            let database = server.lock_database();
            items::create_stack(&database, DINGHY, bob_id, SHIP_ID, CARGO_FLAG, 1).unwrap()
        };

        let call = reprocess_call(
            &[dinghy.id],
            number(bob_id),
            PyValue::PyNone,
            PyValue::PyNone,
        );

        // 5 rope take up 2.5 m³, and the ship has room for 1.5
        let answer = super::call(&call, &caller, &server);
        assert!(matches!(answer, Answer::NoSpace { .. }), "{answer:?}");
        assert_eq!(saved(&server, dinghy.id), Some(dinghy));
        assert_eq!(balance(&server, &caller), 10_000_000);
    }

    #[test]
    fn it_has_to_be_paid() {
        let (server, caller) = bob_with_materials();
        let dinghies = give(&server, DINGHY, bob(&caller).id, 3);

        let all_but_one = balance(&server, &caller) - 159;
        wallet::withdraw(&server.lock_database(), bob(&caller).id, all_but_one).unwrap();

        let refused = refused_with("You don't have the 1.60 ISK this costs.");

        assert_eq!(to_hangar(&[dinghies], &caller, &server), refused);
        assert_eq!(saved(&server, dinghies).unwrap().quantity, 3);
        assert_eq!(balance(&server, &caller), 159);
    }

    #[test]
    fn only_rigs_are_destroyed_with_a_ship() {
        let (server, caller) = bob_with_materials();
        let bob_id = bob(&caller).id;

        let (ship, rig, cargo) = {
            let database = server.lock_database();
            let ship = items::create_assembled(&database, DINGHY, bob_id, STATION_ID, HANGAR_FLAG);
            let ship = ship.unwrap();
            let rig = items::create_assembled(&database, ROPE, bob_id, ship, RIG_FLAG).unwrap();
            let cargo = items::create_stack(&database, ROPE, bob_id, ship, CARGO_FLAG, 1).unwrap();

            (ship, rig, cargo)
        };

        let refused = refused_with("There are items in this ship. Take them out first.");
        assert_eq!(to_hangar(&[ship], &caller, &server), refused);

        items::remove(&server.lock_database(), &cargo).unwrap();

        let answer = to_hangar(&[ship], &caller, &server);
        assert!(matches!(answer, Answer::Paid { .. }), "{answer:?}");
        assert_eq!(saved(&server, ship), None);
        assert_eq!(saved(&server, rig), None);
    }

    #[test]
    fn some_items_are_refused() {
        let (server, caller) = bob_with_materials();
        let bob_id = bob(&caller).id;

        let dinghy = give(&server, DINGHY, bob_id, 1);
        let rope = give(&server, ROPE, bob_id, 1);
        let theirs = give(&server, DINGHY, 999, 1);

        let refusals = [
            (vec![], "These items can't be reprocessed."),
            (vec![rope], "These items can't be reprocessed."),
            (vec![SHIP_ID], "The ship you're in can't be reprocessed."),
            (vec![dinghy, theirs], "This item belongs to someone else."),
            (vec![dinghy, dinghy], "This item doesn't exist."),
        ];

        for (ids, reason) in refusals {
            assert_eq!(to_hangar(&ids, &caller, &server), refused_with(reason));
        }

        let hangar = number(HANGAR_FLAG);
        let other_owner = reprocess_call(&[dinghy], number(999), number(STATION_ID), hangar);

        assert_eq!(
            super::call(&other_owner, &caller, &server),
            refused_with("The materials can't go to another owner.")
        );

        // Nothing was lost along the way
        assert_eq!(saved(&server, dinghy).unwrap().quantity, 1);
        assert_eq!(balance(&server, &caller), 10_000_000);
    }

    #[test]
    fn too_much_at_once_is_refused() {
        let (server, caller) = bob_with_materials();
        let dinghies = give(&server, DINGHY, bob(&caller).id, items::LARGEST_STACK);

        let reason = "This gives more than one stack can hold. Reprocess fewer items at once.";

        assert_eq!(
            to_hangar(&[dinghies], &caller, &server),
            refused_with(reason)
        );
    }
}
