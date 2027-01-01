//! GM commands, such as `/create 34 1000`. They come from the client's GM menus, or from its Slash
//! Console, where they're typed.

use rusqlite::Connection;
use static_data::StaticData;
use wire::PyValue;

use crate::characters::saved::Character;
use crate::characters::training::giving::give;
use crate::characters::{skills, training, wallet};
use crate::client::Server;
use crate::clock;
use crate::giving;
use crate::items::{self, Change};
use crate::packet::Call;
use crate::services::inventory::places::{self, Problem};
use crate::services::values::{text, text_at};
use crate::services::{Answer, Caller, dogma, fitting};

/// `createitem` is what the client's own `/createitem` sends, after finding the item by part of
/// its name.
const COMMANDS: [&str; 6] = [
    "create",
    "createitem",
    "giveisk",
    "giveskill",
    "load",
    "stats",
];

const HIGHEST_SKILL_LEVEL: i64 = 5;

/// The balance of a character's own wallet, in the client's notification.
const CASH: &str = "cash";

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    if call.method != "SlashCmd" {
        return Answer::Unhandled;
    }

    if !caller.gm {
        println!(
            "{} isn't a GM and tried to use a command",
            caller.account_name
        );

        return Answer::Refused("Only GMs can use commands.".to_string());
    }

    let typed = match text_at(&call.args, 0) {
        Some(typed) => typed,
        None => return Answer::Unhandled,
    };

    let words: Vec<&str> = typed.split_whitespace().collect();
    let command = words.join(" ");

    // The client asks for the commands this way, and reads them from the error
    if command == "/" {
        return Answer::CommandFailed(format!("Commands: {COMMANDS:?}"));
    }

    let character = match &caller.character {
        Some(character) => character,
        None => return Answer::CommandFailed("no character is in the game".to_string()),
    };

    println!(
        "GM {} ({}) used {command}",
        character.name, caller.account_name
    );

    match run(&command, character, caller.omega, server) {
        Ok(answer) => answer,
        Err(reason) => Answer::CommandFailed(reason),
    }
}

fn run(
    command: &str,
    character: &Character,
    omega: bool,
    server: &Server,
) -> Result<Answer, String> {
    let (name, rest) = match command.split_once(' ') {
        Some((name, rest)) => (name, rest),
        None => (command, ""),
    };

    match name.to_lowercase().as_str() {
        "/create" => create(rest, character, server),
        "/createitem" => create(rest, character, server),
        "/load" => load(rest, character, server),
        "/giveisk" => give_isk(rest, character, server),
        "/giveskill" => give_skill(rest, character, omega, server),
        "/stats" => stats(character, server),
        _ => Err(format!("{name} isn't a valid command")),
    }
}

/// `/create <item> [quantity]`: new items in the hangar.
fn create(rest: &str, character: &Character, server: &Server) -> Result<Answer, String> {
    if rest.is_empty() {
        return Err("usage: /create <item> [quantity]".to_string());
    }

    create_in(character.station_id, rest, character, server)
}

/// `/load me <item> [quantity]`: new items in the cargo hold.
fn load(rest: &str, character: &Character, server: &Server) -> Result<Answer, String> {
    let wanted = match rest.split_once(' ') {
        Some(("me", wanted)) => wanted,
        _ => return Err("usage: /load me <item> [quantity]".to_string()),
    };

    match character.ship_id {
        Some(ship_id) => create_in(ship_id, wanted, character, server),
        None => Err("the character isn't in a ship".to_string()),
    }
}

fn create_in(
    place_id: i64,
    wanted: &str,
    character: &Character,
    server: &Server,
) -> Result<Answer, String> {
    let (item, quantity) = split_number(wanted, 1);

    if !(1..=items::LARGEST_STACK).contains(&quantity) {
        let largest = items::LARGEST_STACK;
        return Err(format!("the quantity has to be from 1 to {largest}"));
    }

    let item_type = giving::find_type(&server.game_data, item)?;

    let created = save(
        &mut server.lock_database(),
        &server.game_data,
        character,
        place_id,
        item_type.id,
        quantity,
    );

    match created {
        Ok(change) => Ok(Answer::Changed {
            result: text(&format!("Created {quantity} {}", item_type.name)),
            changes: vec![change],
        }),
        Err(Problem::Refused(reason)) => Err(reason),
        Err(Problem::NoSpace { available, volume }) => Err(format!(
            "{volume:.2} m3 doesn't fit in the {available:.2} m3 that's left"
        )),
        Err(Problem::Database(error)) => Err(format!("couldn't save the items: {error}")),
    }
}

fn save(
    database: &mut Connection,
    game_data: &StaticData,
    character: &Character,
    place_id: i64,
    type_id: i64,
    quantity: i64,
) -> Result<Change, Problem> {
    let transaction = database.transaction()?;
    let place = places::find_place(&transaction, game_data, character, place_id, None)?;

    let item = items::create_stack(
        &transaction,
        type_id,
        character.id,
        place.id,
        place.flag_id,
        quantity,
    )?;

    let item_type = places::type_of(&item, game_data)?;
    let volume = places::unit_volume(&item, item_type) * quantity as f64;

    places::check_room(&transaction, game_data, character, &place, volume)?;
    transaction.commit()?;

    Ok(Change {
        before: None,
        after: item,
    })
}

/// The name, then the number if the last word is one: `Rope 40`. Without one, it's the default.
fn split_number(wanted: &str, default: i64) -> (&str, i64) {
    let (name, number) = match wanted.rsplit_once(' ') {
        Some((name, last)) => match last.parse() {
            Ok(number) => (name, number),
            Err(_) => (wanted, default),
        },
        None => (wanted, default),
    };

    (name.trim_matches('"'), number)
}

/// `/giveskill me <skill> [level]`: a skill at level 5, or at the level given. `all` is every skill
/// players can get.
fn give_skill(
    rest: &str,
    character: &Character,
    omega: bool,
    server: &Server,
) -> Result<Answer, String> {
    let wanted = match rest.split_once(' ') {
        Some(("me", wanted)) => wanted,
        _ => return Err("usage: /giveskill me <skill or all> [level]".to_string()),
    };

    let (skill, level) = split_number(wanted, HIGHEST_SKILL_LEVEL);

    if !(0..=HIGHEST_SKILL_LEVEL).contains(&level) {
        return Err(format!(
            "the level has to be from 0 to {HIGHEST_SKILL_LEVEL}"
        ));
    }

    let game_data = &server.game_data;

    let (name, type_ids) = if skill.to_lowercase() == "all" {
        ("All skills".to_string(), skills::all_types(game_data))
    } else {
        let item_type = giving::find_type(game_data, skill)?;

        if !skills::is_skill(item_type, game_data) {
            return Err(format!("{} isn't a skill", item_type.name));
        }

        (item_type.name.clone(), vec![item_type.id])
    };

    let given = give(
        &server.lock_database(),
        character.id,
        &type_ids,
        level,
        training::speed(omega, &server.config),
        clock::unix_seconds(),
        game_data,
    );

    let given = match given {
        Ok(given) => given,
        Err(training::Problem::Refused(reason)) => return Err(reason.to_string()),
        Err(training::Problem::Database(error)) => {
            return Err(format!("couldn't save the skills: {error}"));
        }
    };

    // Not an error, which would stop the client's own buttons for giving several skills
    let result = match given.count {
        0 => format!("{name}: already at level {level} or higher"),
        1 => format!("{name}: now at level {level}"),
        count => format!("{name}: {count} skills now at level {level}"),
    };

    Ok(Answer::Trained {
        result: text(&result),
        training: given.training,
    })
}

/// `/giveisk <amount>`. The amount can have commas in it.
fn give_isk(rest: &str, character: &Character, server: &Server) -> Result<Answer, String> {
    let amount = match rest.replace(',', "").parse::<u64>() {
        Ok(amount) => amount,
        Err(_) => return Err("usage: /giveisk <amount>".to_string()),
    };

    let cents = wallet::to_cents(amount);

    let balance = match wallet::deposit(&server.lock_database(), character.id, cents) {
        Ok(balance) => balance,
        Err(error) => return Err(format!("couldn't save the ISK: {error}")),
    };

    let args = vec![
        text(CASH),
        PyValue::PyInteger(character.id),
        PyValue::PyFloat(wallet::to_isk(balance)),
    ];

    Ok(Answer::Notified {
        result: text(&format!("Gave {amount} ISK")),
        name: "OnAccountChange",
        args: PyValue::PyTuple(args),
    })
}

/// `/stats`: the stats of the character's ship. They're also printed, to compare them with the
/// client's fitting window.
fn stats(character: &Character, server: &Server) -> Result<Answer, String> {
    let (ship, modules, levels) = match dogma::ship_and_levels(character, server) {
        Ok(found) => found,
        Err(error) => return Err(format!("couldn't load the ship: {error}")),
    };

    let ship = match ship {
        Some(ship) => ship,
        None => return Err("the character isn't in a ship".to_string()),
    };

    let stats = fitting::stats::stats(&ship, &modules, &levels, &server.game_data);
    let summary = fitting::stats::summary(&stats, &modules);

    println!("{summary}");
    Ok(Answer::Result(text(&summary)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{CARGO_FLAG, HANGAR_FLAG};
    use crate::services::tests::{bob_in_game, call_to};

    const ROPE: i64 = 101;
    const STATION_ID: i64 = 2000;
    const SHIP_ID: i64 = 1_000_000_000_001;

    fn gm_in_game() -> (Server, Caller) {
        let (server, bob) = bob_in_game();
        (server, Caller { gm: true, ..bob })
    }

    fn command(typed: &str, caller: &Caller, server: &Server) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(vec![text(typed)]),
            ..call_to("slash", "SlashCmd")
        };

        crate::services::call(&call, caller, server)
    }

    /// How many items there are, with Bob's ship and what's in it.
    fn count(caller: &Caller, server: &Server) -> i64 {
        let bob = caller.character.as_ref().unwrap();
        let mut count = 0;

        for (_, quantity) in items::totals(&server.lock_database(), bob.id).unwrap() {
            count += quantity;
        }

        count
    }

    #[test]
    fn items_are_created_in_the_hangar() {
        let commands = [
            ("/create 101 40", 40),
            ("/create 101", 1),
            ("/createitem 101 7", 7),
            ("/CREATE  rope   5", 5),
            ("/create \"Rope\" 5", 5),
            ("/create Rope", 1),
        ];

        for (typed, quantity) in commands {
            let (server, bob) = gm_in_game();

            let (result, changes) = match command(typed, &bob, &server) {
                Answer::Changed { result, changes } => (result, changes),
                other => panic!("expected changes from {typed}, got {other:?}"),
            };

            assert_eq!(result, text(&format!("Created {quantity} Rope")));
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].before, None);

            let rope = &changes[0].after;
            let saved = items::find(&server.lock_database(), rope.id).unwrap();

            assert_eq!(saved.as_ref(), Some(rope));
            assert_eq!((rope.type_id, rope.quantity), (ROPE, quantity));
            assert_eq!((rope.location_id, rope.flag_id), (STATION_ID, HANGAR_FLAG));
        }
    }

    #[test]
    fn loaded_items_have_to_fit_in_the_cargo_hold() {
        let (server, bob) = gm_in_game();

        // The ship has room for 1.5 m³, and a rope takes up 0.5
        let reason = "2.00 m3 doesn't fit in the 1.50 m3 that's left";
        let failed = Answer::CommandFailed(reason.to_string());

        assert_eq!(command("/load me 101 4", &bob, &server), failed);
        assert_eq!(count(&bob, &server), 1);

        let changes = match command("/load me 101 3", &bob, &server) {
            Answer::Changed { changes, .. } => changes,
            other => panic!("expected changes, got {other:?}"),
        };

        let rope = &changes[0].after;

        assert_eq!((rope.location_id, rope.flag_id), (SHIP_ID, CARGO_FLAG));
        assert_eq!(count(&bob, &server), 4);
    }

    #[test]
    fn given_isk_is_saved_and_the_client_hears_the_new_balance() {
        let (server, bob) = gm_in_game();
        let bob_id = bob.character.as_ref().unwrap().id;

        let expected = Answer::Notified {
            result: text("Gave 1000000 ISK"),
            name: "OnAccountChange",
            args: PyValue::PyTuple(vec![
                text("cash"),
                PyValue::PyInteger(bob_id),
                PyValue::PyFloat(1_100_000.0),
            ]),
        };

        assert_eq!(command("/giveisk 1,000,000", &bob, &server), expected);

        let balance = wallet::find_balance(&server.lock_database(), bob_id).unwrap();
        assert_eq!(balance, 110_000_000);
    }

    #[test]
    fn skills_are_given_by_name_or_id() {
        let commands = [
            ("/giveskill me 103 2", "Sailing: now at level 2", 2),
            ("/giveskill me sailing 4", "Sailing: now at level 4", 4),
            ("/giveskill me \"Sailing\"", "Sailing: now at level 5", 5),
            (
                "/giveskill me Sailing 0",
                "Sailing: already at level 0 or higher",
                0,
            ),
            (
                "/giveskill me all 5",
                "All skills: 2 skills now at level 5",
                5,
            ),
        ];

        for (typed, expected, level) in commands {
            let (server, bob) = gm_in_game();
            let bob_id = bob.character.as_ref().unwrap().id;

            match command(typed, &bob, &server) {
                Answer::Trained { result, .. } => assert_eq!(result, text(expected)),
                other => panic!("expected skills from {typed}, got {other:?}"),
            }

            let levels = skills::levels(&server.lock_database(), bob_id).unwrap();
            assert_eq!(levels.get(&103), Some(&level), "{typed}");
        }
    }

    #[test]
    fn stats_are_for_the_ship_the_character_is_in() {
        let (server, bob) = gm_in_game();

        let summary = match command("/stats", &bob, &server) {
            Answer::Result(summary) => summary.to_string(),
            other => panic!("expected a result, got {other:?}"),
        };

        assert!(summary.contains("capacitor: 125.0 GJ"), "{summary}");
        assert!(summary.contains("shield: 175.0 HP"), "{summary}");
        assert!(summary.contains("cargo: 1.5 m3"), "{summary}");
    }

    #[test]
    fn players_are_refused() {
        let (server, bob) = bob_in_game();
        let refused = Answer::Refused("Only GMs can use commands.".to_string());

        let commands = [
            "/",
            "/create 101 40",
            "/load me 101",
            "/giveisk 5",
            "/giveskill me all",
        ];

        for typed in commands {
            assert_eq!(command(typed, &bob, &server), refused);
        }

        let bob_id = bob.character.as_ref().unwrap().id;
        let balance = wallet::find_balance(&server.lock_database(), bob_id).unwrap();

        assert_eq!(count(&bob, &server), 1);
        assert_eq!(balance, 10_000_000);
    }

    #[test]
    fn mistakes_are_reported() {
        let (server, bob) = gm_in_game();
        let wrong_quantity = "the quantity has to be from 1 to 2147483647";

        let mistakes = [
            ("/dance", "/dance isn't a valid command"),
            ("/create", "usage: /create <item> [quantity]"),
            ("/create String", "the item String doesn't exist"),
            ("/create 9 5", "the item type 9 doesn't exist"),
            ("/create 101 0", wrong_quantity),
            ("/create 101 2147483648", wrong_quantity),
            ("/load 101 5", "usage: /load me <item> [quantity]"),
            ("/giveisk", "usage: /giveisk <amount>"),
            ("/giveisk -5", "usage: /giveisk <amount>"),
            (
                "/giveskill 103 5",
                "usage: /giveskill me <skill or all> [level]",
            ),
            ("/giveskill me 103 6", "the level has to be from 0 to 5"),
            ("/giveskill me Rope 5", "Rope isn't a skill"),
        ];

        for (typed, reason) in mistakes {
            let expected = Answer::CommandFailed(reason.to_string());
            assert_eq!(command(typed, &bob, &server), expected);
        }

        assert_eq!(count(&bob, &server), 1);
    }

    #[test]
    fn the_client_can_read_the_list_of_commands() {
        let (server, bob) = gm_in_game();

        // The client runs what's after the colon as Python, which has to be a list
        let list = "Commands: [\"create\", \"createitem\", \"giveisk\", \"giveskill\", \"load\", \
                    \"stats\"]";

        let expected = Answer::CommandFailed(list.to_string());

        assert_eq!(command("/", &bob, &server), expected);
    }

    #[test]
    fn commands_need_a_character() {
        let (server, bob) = gm_in_game();

        let nobody = Caller {
            character: None,
            ..bob
        };

        let expected = Answer::CommandFailed("no character is in the game".to_string());
        assert_eq!(command("/create 101", &nobody, &server), expected);
    }
}
