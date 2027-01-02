//! The character's contacts, and which of them are in the game. Part of `charMgr`, and all of
//! `onlineStatus`.
//!
//! Two characters only see whether the other is in the game while they watch each other.

use serde_json::json;
use static_data::StaticData;
use wire::{DbType, PyValue};

use crate::characters::{contacts, saved};
use crate::client::Server;
use crate::packet::Call;
use crate::presence::Event;
use crate::services::values::{argument, elements, integer_at, key_val, table, text_at};
use crate::services::{Answer, Caller, notifications};

const CONTACT_COLUMNS: &[(&str, DbType)] = &[
    ("contactID", DbType::I4),
    ("inWatchlist", DbType::Bool),
    ("relationshipID", DbType::R8),
    ("labelMask", DbType::I8),
];

const BLOCKED_COLUMNS: &[(&str, DbType)] = &[("senderID", DbType::I4)];

const ONLINE_COLUMNS: &[(&str, DbType)] = &[("contactID", DbType::I4), ("online", DbType::Bool)];

/// The standings the client offers, from terrible to excellent.
const STANDINGS: [i64; 5] = [-10, -5, 0, 5, 10];

/// In characters.
const MAX_LABEL: usize = 100;

/// The longest message the client lets a player send to a contact, in characters.
const MAX_MESSAGE: usize = 120;

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    let id = character.id;

    let answer = match call.method.as_str() {
        "GetContactList" => list(id, server),
        "AddContact" | "EditContact" => save(call, id, server),
        "EditContactsRelationshipID" => set_standing(call, id, server),
        "DeleteContacts" => remove(call, id, server),
        "BlockOwners" => block(call, id, server),
        "UnblockOwners" => unblock(call, id, server),
        "GetLabels" => labels(id, server),
        "CreateLabel" => create_label(call, id, server),
        "EditLabel" => edit_label(call, id, server),
        "DeleteLabel" => delete_label(call, id, server),
        "AssignLabels" | "RemoveLabels" => change_labels(call, id, server),
        "GetInitialState" => online_contacts(id, server),
        "GetOnlineStatus" => is_online(call, id, server),
        _ => Ok(Answer::Unhandled),
    };

    answer.unwrap_or_else(|error| {
        println!("{} failed for {}: {error}", call.method, character.name);
        refused("The server couldn't load or save your contacts.")
    })
}

/// Tells everyone who watches the character, and is watched back, that it entered or left the game.
pub fn tell_watchers(character_id: i64, event: Event, server: &Server) {
    let watched = match contacts::watched(&server.lock_database(), character_id) {
        Ok(watched) => watched,
        Err(error) => {
            println!("Couldn't load who watches {character_id}: {error}");
            return;
        }
    };

    let watchers: Vec<i64> = watched
        .into_iter()
        .filter_map(|(id, watches_back)| watches_back.then_some(id))
        .collect();

    server.presence.tell(&watchers, &event);
}

fn refused(reason: &str) -> Answer {
    Answer::Refused(reason.to_string())
}

fn done() -> Answer {
    Answer::Result(PyValue::PyNone)
}

/// A list of IDs in the call's arguments. None if it's anything else, or longer than what the
/// character can have.
fn ids_at(call: &Call, index: usize) -> Option<Vec<i64>> {
    let values = elements(argument(&call.args, index)?);

    if values.len() > contacts::MAX_CONTACTS {
        return None;
    }

    values
        .iter()
        .map(|value| match value {
            PyValue::PyInteger(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// None if it's not one of the client's standings.
fn standing_at(call: &Call, index: usize) -> Option<i64> {
    let standing = match argument(&call.args, index)? {
        PyValue::PyInteger(standing) => *standing,
        PyValue::PyFloat(standing) => *standing as i64,
        _ => return None,
    };

    STANDINGS.contains(&standing).then_some(standing)
}

/// The contacts, then who the character blocked.
fn list(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let database = server.lock_database();
    let contacts = contacts::all(&database, character_id)?;
    let blocked = contacts::blocked(&database, character_id)?;

    let contacts = contacts.into_iter().map(|contact| {
        vec![
            PyValue::PyInteger(contact.id),
            PyValue::PyBool(contact.watched),
            PyValue::PyFloat(contact.standing as f64),
            PyValue::PyInteger(contact.labels),
        ]
    });

    let blocked = blocked.into_iter().map(|id| vec![PyValue::PyInteger(id)]);

    Ok(Answer::Result(key_val(vec![
        ("addresses", table(CONTACT_COLUMNS, contacts.collect())),
        ("blocked", table(BLOCKED_COLUMNS, blocked.collect())),
    ])))
}

/// Adds or changes a contact: (ID, standing, whether it's watched, whether to send it a
/// notification, a message for that).
fn save(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(contact_id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    let Some(standing) = standing_at(call, 1) else {
        return Ok(refused("This standing doesn't exist."));
    };

    if contact_id == character_id {
        return Ok(refused("You can't add yourself as a contact."));
    }

    let message = text_at(&call.args, 4).unwrap_or_default();

    if message.chars().count() > MAX_MESSAGE {
        return Ok(refused("This message is too long."));
    }

    let database = server.lock_database();
    let is_character = saved::find(&database, contact_id)?.is_some();

    if !is_character && !is_organization(contact_id, &server.game_data) {
        return Ok(refused("This contact doesn't exist."));
    }

    let watched = is_ticked(call, 2) && is_character;
    let before = contacts::watch_each_other(&database, character_id, contact_id)?;

    if !contacts::save(&database, character_id, contact_id, standing, watched)? {
        return Ok(refused("You have too many contacts. Remove some first."));
    }

    let after = contacts::watch_each_other(&database, character_id, contact_id)?;

    match (before, after) {
        (false, true) => server
            .presence
            .tell(&[contact_id], &Event::LoggedOn(character_id)),
        (true, false) => server
            .presence
            .tell(&[contact_id], &Event::LoggedOff(character_id)),
        _ => {}
    }

    let is_blocked = contacts::blocked(&database, contact_id)?.contains(&character_id);

    if is_ticked(call, 3) && is_character && !is_blocked {
        let type_id = match call.method.as_str() {
            "AddContact" => notifications::CONTACT_ADDED,
            _ => notifications::CONTACT_CHANGED,
        };

        // The client can't read a notification with control characters
        let data = json!({
            "level": standing,
            "message": message.replace(char::is_control, " "),
        });

        let presence = &server.presence;
        notifications::send(
            &database,
            presence,
            contact_id,
            type_id,
            character_id,
            &data,
        )?;
    }

    Ok(done())
}

/// Whether a checkbox in the client's window is on.
fn is_ticked(call: &Call, index: usize) -> bool {
    matches!(
        argument(&call.args, index),
        Some(PyValue::PyBool(true) | PyValue::PyInteger(1))
    )
}

/// Whether it's a corporation or a faction.
fn is_organization(id: i64, game_data: &StaticData) -> bool {
    game_data.corporations.contains_key(&id)
        || game_data
            .corporations
            .values()
            .any(|corporation| corporation.faction_id == Some(id))
}

/// (contacts, standing)
fn set_standing(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(ids) = ids_at(call, 0) else {
        return Ok(Answer::Unhandled);
    };

    let Some(standing) = standing_at(call, 1) else {
        return Ok(refused("This standing doesn't exist."));
    };

    contacts::set_standing(&mut server.lock_database(), character_id, &ids, standing)?;
    Ok(done())
}

/// (contacts). The ones that were watched both ways can't see the character anymore.
fn remove(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(ids) = ids_at(call, 0) else {
        return Ok(Answer::Unhandled);
    };

    let mut database = server.lock_database();

    let watchers: Vec<i64> = contacts::watched(&database, character_id)?
        .into_iter()
        .filter(|(id, watches_back)| *watches_back && ids.contains(id))
        .map(|(id, _)| id)
        .collect();

    contacts::remove(&mut database, character_id, &ids)?;

    server
        .presence
        .tell(&watchers, &Event::LoggedOff(character_id));

    Ok(done())
}

/// (characters, corporations or alliances)
fn block(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(ids) = ids_at(call, 0) else {
        return Ok(Answer::Unhandled);
    };

    if ids.contains(&character_id) {
        return Ok(refused("You can't block yourself."));
    }

    if contacts::block(&mut server.lock_database(), character_id, &ids)? {
        Ok(done())
    } else {
        Ok(refused("You blocked too many. Unblock some first."))
    }
}

fn unblock(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(ids) = ids_at(call, 0) else {
        return Ok(Answer::Unhandled);
    };

    contacts::unblock(&mut server.lock_database(), character_id, &ids)?;
    Ok(done())
}

/// By label ID.
fn labels(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let labels = contacts::labels(&server.lock_database(), character_id)?;

    let labels = labels.into_iter().map(|label| {
        let id = PyValue::PyInteger(label.id);

        let values = key_val(vec![
            ("labelID", id.clone()),
            ("name", PyValue::PyUnicodeString(label.name)),
            (
                "color",
                label.color.map_or(PyValue::PyNone, PyValue::PyInteger),
            ),
        ]);

        (id, values)
    });

    Ok(Answer::Result(PyValue::PyDict(labels.collect())))
}

/// Why a label can't have this name, if it can't.
fn name_problem(name: &str) -> Option<Answer> {
    if name.trim().is_empty() {
        Some(refused("A label needs a name."))
    } else if name.chars().count() > MAX_LABEL {
        Some(refused("This name is too long."))
    } else {
        None
    }
}

/// (name, color). The answer is the label's ID.
fn create_label(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(name) = text_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    if let Some(problem) = name_problem(&name) {
        return Ok(problem);
    }

    let color = integer_at(&call.args, 1);
    let id = contacts::create_label(&server.lock_database(), character_id, &name, color)?;

    Ok(match id {
        Some(id) => Answer::Result(PyValue::PyInteger(id)),
        None => refused("You have too many labels. Delete some first."),
    })
}

/// (label, name, color). One that stays the same is None.
fn edit_label(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    let name = text_at(&call.args, 1);
    let color = integer_at(&call.args, 2);

    if let Some(problem) = name.as_deref().and_then(name_problem) {
        return Ok(problem);
    }

    let database = server.lock_database();
    contacts::edit_label(&database, character_id, id, name.as_deref(), color)?;
    Ok(done())
}

fn delete_label(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    contacts::delete_label(&mut server.lock_database(), character_id, id)?;
    Ok(done())
}

/// (contacts, label). The client also assigns a label to someone who isn't a contact yet, and then
/// asks the player to add them.
fn change_labels(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let (Some(ids), Some(label_id)) = (ids_at(call, 0), integer_at(&call.args, 1)) else {
        return Ok(Answer::Unhandled);
    };

    let mut database = server.lock_database();

    if call.method == "AssignLabels" {
        contacts::assign_label(&mut database, character_id, &ids, label_id)?;
    } else {
        contacts::remove_label(&mut database, character_id, &ids, label_id)?;
    }

    Ok(done())
}

/// The watched contacts, and whether each one is in the game.
fn online_contacts(character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let watched = contacts::watched(&server.lock_database(), character_id)?;

    let rows = watched.into_iter().map(|(id, watches_back)| {
        let online = watches_back && server.presence.is_online(id);
        vec![PyValue::PyInteger(id), PyValue::PyBool(online)]
    });

    Ok(Answer::Result(table(ONLINE_COLUMNS, rows.collect())))
}

/// (character)
fn is_online(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let Some(id) = integer_at(&call.args, 0) else {
        return Ok(Answer::Unhandled);
    };

    let visible = id == character_id
        || contacts::watch_each_other(&server.lock_database(), character_id, id)?;

    let online = visible && server.presence.is_online(id);
    Ok(Answer::Result(PyValue::PyBool(online)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{
        ACCOUNT_ID, answer_in_game, bob_in_game, call_to, caller, create_character,
    };

    const CORPORATION_ID: i64 = 5;

    fn number(number: i64) -> PyValue {
        PyValue::PyInteger(number)
    }

    fn list_of(ids: &[i64]) -> PyValue {
        PyValue::PyList(ids.iter().copied().map(number).collect())
    }

    fn ask(method: &str, args: Vec<PyValue>, caller: &Caller, server: &Server) -> Answer {
        let call = Call {
            args: PyValue::PyTuple(args),
            ..call_to("charMgr", method)
        };

        crate::services::call(&call, caller, server)
    }

    fn shown(answer: Answer) -> String {
        match answer {
            Answer::Result(answer) => {
                assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
                answer.to_string()
            }
            other => panic!("expected a result, got {other:?}"),
        }
    }

    fn bob_and_ann() -> (Server, Caller, Caller) {
        let (server, bob) = bob_in_game();
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");

        let ann = Caller {
            character: saved::find(&server.lock_database(), id).unwrap(),
            ..caller()
        };

        (server, bob, ann)
    }

    fn id_of(caller: &Caller) -> i64 {
        caller.character.as_ref().unwrap().id
    }

    fn add(id: i64, watch: bool) -> Vec<PyValue> {
        vec![
            number(id),
            number(5),
            PyValue::PyBool(watch),
            PyValue::PyBool(false),
            PyValue::PyNone,
        ]
    }

    // The recording's #169 and #170, without their one contact
    #[test]
    fn a_new_character_has_no_contacts() {
        let contacts = "util.KeyVal({b\"addresses\": \
            ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"contactID\", 3), \
            (b\"inWatchlist\", 11), (b\"relationshipID\", 5), (b\"labelMask\", 20)),)))})), \
            b\"blocked\": ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"senderID\", 3),),)))}))})";

        let online = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
            {b\"header\": ObjectEx1((blue.DBRowDescriptor, (((b\"contactID\", 3), \
            (b\"online\", 11)),)))}))";

        assert_eq!(answer_in_game("charMgr", "GetContactList"), contacts);
        assert_eq!(answer_in_game("onlineStatus", "GetInitialState"), online);
        assert_eq!(answer_in_game("charMgr", "GetLabels"), "{}");
    }

    #[test]
    fn contacts_are_added_changed_and_removed() {
        let (server, bob, ann) = bob_and_ann();
        let ask = |method, args| ask(method, args, &bob, &server);
        let (bob_id, ann_id) = (id_of(&bob), id_of(&ann));

        let find = || contacts::all(&server.lock_database(), bob_id).unwrap();

        // A corporation can't be watched
        assert_eq!(ask("AddContact", add(ann_id, true)), done());
        assert_eq!(ask("AddContact", add(CORPORATION_ID, true)), done());
        assert!(!find()[0].watched);
        assert!(find()[1].watched);

        // The client can send a standing as a decimal
        let both = list_of(&[ann_id, CORPORATION_ID]);
        let terrible = vec![both.clone(), PyValue::PyFloat(-10.0)];
        assert_eq!(ask("EditContactsRelationshipID", terrible), done());
        assert!(find().iter().all(|contact| contact.standing == -10));

        let contacts = shown(ask("GetContactList", vec![]));
        assert!(contacts.contains(&ann_id.to_string()), "{contacts}");

        assert_eq!(ask("DeleteContacts", vec![both]), done());
        assert_eq!(find(), vec![]);
    }

    #[test]
    fn a_contact_is_notified_unless_it_blocked_the_character() {
        let (server, bob, ann) = bob_and_ann();
        let (bob_id, ann_id) = (id_of(&bob), id_of(&ann));
        let mut anns_events = server.presence.enter(ann_id, 1).events;

        let save = |method| {
            let message = "Crêpes?\n\"Yes\"".to_string();

            let args = vec![
                number(ann_id),
                number(5),
                PyValue::PyBool(false),
                PyValue::PyBool(true),
                PyValue::PyUnicodeString(message),
            ];

            assert_eq!(ask(method, args, &bob, &server), done());
        };

        let mut next = || match anns_events.try_recv() {
            Ok(Event::Notified(notification)) => Some(notification),
            _ => None,
        };

        save("AddContact");
        let added = next().unwrap();
        assert_eq!(added.type_id, notifications::CONTACT_ADDED);
        assert_eq!(added.sender_id, bob_id);

        let data = r#"{"level":5,"message":"Crêpes? \"Yes\""}"#;
        assert_eq!(added.data, data);

        save("EditContact");
        assert_eq!(next().unwrap().type_id, notifications::CONTACT_CHANGED);

        ask("BlockOwners", vec![list_of(&[bob_id])], &ann, &server);
        save("EditContact");
        assert_eq!(next(), None);
    }

    #[test]
    fn labels_and_blocks_are_saved() {
        let (server, bob, ann) = bob_and_ann();
        let ask = |method, args| ask(method, args, &bob, &server);
        let (bob_id, ann_id) = (id_of(&bob), id_of(&ann));
        let name = PyValue::PyUnicodeString("Crêpes".to_string());

        ask("AddContact", add(ann_id, false));

        let created = ask("CreateLabel", vec![name, PyValue::PyNone]);
        assert_eq!(created, Answer::Result(number(1)));

        let colored = vec![number(1), PyValue::PyNone, number(7)];
        assert_eq!(ask("EditLabel", colored), done());

        assert_eq!(
            shown(ask("GetLabels", vec![])),
            "{1: util.KeyVal({b\"labelID\": 1, b\"name\": \"Crêpes\", b\"color\": 7})}"
        );

        let labels = || contacts::all(&server.lock_database(), bob_id).unwrap()[0].labels;
        let ann_and_label = vec![list_of(&[ann_id]), number(1)];

        assert_eq!(ask("AssignLabels", ann_and_label.clone()), done());
        assert_eq!(labels(), 1);
        assert_eq!(ask("RemoveLabels", ann_and_label.clone()), done());
        assert_eq!(labels(), 0);

        ask("AssignLabels", ann_and_label);
        assert_eq!(ask("DeleteLabel", vec![number(1)]), done());
        assert_eq!(labels(), 0);

        let blocked = || contacts::blocked(&server.lock_database(), bob_id).unwrap();

        assert_eq!(ask("BlockOwners", vec![list_of(&[ann_id])]), done());
        assert_eq!(blocked(), vec![ann_id]);
        assert_eq!(ask("UnblockOwners", vec![list_of(&[ann_id])]), done());
        assert!(blocked().is_empty());
    }

    #[test]
    fn only_players_who_watch_each_other_see_who_is_online() {
        let (server, bob, ann) = bob_and_ann();
        let (bob_id, ann_id) = (id_of(&bob), id_of(&ann));
        let mut bobs_events = server.presence.enter(bob_id, 1).events;
        let mut anns_events = server.presence.enter(ann_id, 2).events;

        let sees_ann = || shown(ask("GetOnlineStatus", vec![number(ann_id)], &bob, &server));
        // The service the client uses for it
        let online_status = Call {
            args: PyValue::PyTuple(vec![number(ann_id)]),
            ..call_to("onlineStatus", "GetOnlineStatus")
        };

        ask("AddContact", add(ann_id, true), &bob, &server);
        assert_eq!(sees_ann(), "False");
        assert!(anns_events.try_recv().is_err());

        ask("AddContact", add(bob_id, true), &ann, &server);
        assert_eq!(sees_ann(), "True");
        assert_eq!(
            crate::services::call(&online_status, &bob, &server),
            Answer::Result(PyValue::PyBool(true))
        );
        assert_eq!(bobs_events.try_recv(), Ok(Event::LoggedOn(ann_id)));

        tell_watchers(ann_id, Event::LoggedOff(ann_id), &server);
        assert_eq!(bobs_events.try_recv(), Ok(Event::LoggedOff(ann_id)));

        ask("EditContact", add(bob_id, false), &ann, &server);
        assert_eq!(sees_ann(), "False");
        assert_eq!(bobs_events.try_recv(), Ok(Event::LoggedOff(ann_id)));

        ask("EditContact", add(bob_id, true), &ann, &server);
        ask("DeleteContacts", vec![list_of(&[ann_id])], &bob, &server);
        assert_eq!(anns_events.try_recv(), Ok(Event::LoggedOff(bob_id)));

        // Nobody watches back anymore
        bobs_events.try_recv().unwrap();
        tell_watchers(ann_id, Event::LoggedOff(ann_id), &server);
        assert!(bobs_events.try_recv().is_err());
    }

    #[test]
    fn bad_requests_change_nothing() {
        let (server, bob, ann) = bob_and_ann();
        let ask = |method, args| ask(method, args, &bob, &server);
        let (bob_id, ann_id) = (id_of(&bob), id_of(&ann));

        let refusals = [
            (
                "AddContact",
                add(bob_id, true),
                "You can't add yourself as a contact.",
            ),
            ("AddContact", add(77, true), "This contact doesn't exist."),
            (
                "AddContact",
                vec![number(ann_id), number(4)],
                "This standing doesn't exist.",
            ),
            (
                "BlockOwners",
                vec![list_of(&[bob_id])],
                "You can't block yourself.",
            ),
            (
                "CreateLabel",
                vec![PyValue::PyUnicodeString(" ".to_string())],
                "A label needs a name.",
            ),
        ];

        for (method, args, reason) in refusals {
            assert_eq!(ask(method, args), refused(reason));
        }

        let too_many = vec![0; contacts::MAX_CONTACTS + 1];
        let call = vec![list_of(&too_many)];

        assert_eq!(ask("BlockOwners", call), Answer::Unhandled);
        assert_eq!(ask("DeleteContacts", vec![]), Answer::Unhandled);
        assert_eq!(
            contacts::all(&server.lock_database(), bob_id).unwrap(),
            vec![]
        );
    }
}
