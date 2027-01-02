//! Notifications, such as a finished contract or a declared war. They're saved, so a character who
//! isn't in the game gets them later.

use rusqlite::Connection;
use serde_json::Value;
use wire::{DbType, PyValue};

use crate::characters::notifications::{self, Notification};
use crate::client::Server;
use crate::clock;
use crate::packet::Call;
use crate::presence::{Event, Presence};
use crate::services::values::{argument, elements, integer_at, integer_named, table};
use crate::services::{Answer, Caller};

/// Someone added the character as a contact.
pub const CONTACT_ADDED: i64 = 89;

/// Someone changed the standing they gave the character.
pub const CONTACT_CHANGED: i64 = 90;

/// The group of notifications about contacts.
const CONTACTS: i64 = 9;

const NOTIFICATION_COLUMNS: &[(&str, DbType)] = &[
    ("notificationID", DbType::I8),
    ("typeID", DbType::I4),
    ("senderID", DbType::I8),
    ("receiverID", DbType::I8),
    ("processed", DbType::Bool),
    ("created", DbType::FileTime),
    ("data", DbType::WStr),
    ("deleted", DbType::Bool),
];

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    answer(call, character.id, server).unwrap_or_else(|error| {
        println!("{} failed for {}: {error}", call.method, character.name);
        Answer::Refused("The server couldn't load or save your notifications.".to_string())
    })
}

/// Saves a notification, and shows it right away if the character is in the game.
pub fn send(
    database: &Connection,
    presence: &Presence,
    receiver_id: i64,
    type_id: i64,
    sender_id: i64,
    data: &Value,
) -> rusqlite::Result<()> {
    let mut notification = Notification {
        id: 0,
        receiver_id,
        type_id,
        sender_id,
        created: clock::unix_seconds(),
        data: data.to_string(),
        read: false,
    };

    notification.id = notifications::add(database, &notification)?;
    presence.tell(&[receiver_id], &Event::Notified(notification));
    Ok(())
}

/// What the client is told about a new one. It reads the details as YAML, which JSON is part of.
pub fn notice(notification: &Notification) -> (&'static str, PyValue) {
    let args = vec![
        PyValue::PyInteger(notification.id),
        PyValue::PyInteger(notification.type_id),
        PyValue::PyInteger(notification.sender_id),
        PyValue::PyInteger(clock::from_unix_seconds(notification.created)),
        PyValue::PyUnicodeString(notification.data.clone()),
    ];

    ("OnNotificationReceived", PyValue::PyTuple(args))
}

/// Every call is about some of the character's own notifications: it asks for them, marks them as
/// read or deletes them.
fn answer(call: &Call, character_id: i64, server: &Server) -> rusqlite::Result<Answer> {
    let method = call.method.as_str();
    let mut database = server.lock_database();
    let mut chosen = notifications::all(&database, character_id)?;

    chosen.retain(|notification| match method {
        "GetAllNotifications" => {
            integer_named(&call.kwargs, "fromID").is_none_or(|from| notification.id > from)
        }
        "GetUnprocessed" => !notification.read,
        "GetByGroupID" | "MarkGroupAsProcessed" | "DeleteGroupNotifications" => {
            let group = group_of(notification.type_id);
            group.is_some() && group == integer_at(&call.args, 0)
        }
        "MarkAsProcessed" | "DeleteNotifications" => argument(&call.args, 0)
            .is_some_and(|ids| elements(ids).contains(&PyValue::PyInteger(notification.id))),
        _ => true,
    });

    let ids: Vec<i64> = chosen.iter().map(|notification| notification.id).collect();

    match method {
        "GetAllNotifications" | "GetUnprocessed" | "GetByGroupID" => {
            let rows = chosen.into_iter().map(row).collect();
            return Ok(Answer::Result(table(NOTIFICATION_COLUMNS, rows)));
        }
        "MarkAsProcessed" | "MarkGroupAsProcessed" | "MarkAllAsProcessed" => {
            notifications::mark_read(&mut database, &ids)?;
        }
        "DeleteNotifications" | "DeleteGroupNotifications" | "DeleteAllNotifications" => {
            notifications::delete(&mut database, &ids)?;
        }
        _ => return Ok(Answer::Unhandled),
    }

    Ok(Answer::Result(PyValue::PyNone))
}

/// The client shows notifications in groups, and only knows a type's group by its number.
fn group_of(type_id: i64) -> Option<i64> {
    match type_id {
        CONTACT_ADDED | CONTACT_CHANGED => Some(CONTACTS),
        _ => None,
    }
}

fn row(notification: Notification) -> Vec<PyValue> {
    vec![
        PyValue::PyInteger(notification.id),
        PyValue::PyInteger(notification.type_id),
        PyValue::PyInteger(notification.sender_id),
        PyValue::PyInteger(notification.receiver_id),
        PyValue::PyBool(notification.read),
        PyValue::PyInteger(clock::from_unix_seconds(notification.created)),
        PyValue::PyUnicodeString(notification.data),
        PyValue::PyBool(false),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::services::tests::{answer_in_game, bob_in_game, call_to};

    #[test]
    fn notifications_are_listed_read_and_deleted() {
        let (server, bob) = bob_in_game();
        let bob_id = bob.character.as_ref().unwrap().id;

        let ask = |method, args| {
            let call = Call {
                args: PyValue::PyTuple(args),
                ..call_to("notificationMgr", method)
            };

            match crate::services::call(&call, &bob, &server) {
                Answer::Result(answer) => {
                    assert_eq!(wire::decode(&wire::encode(&answer)).unwrap(), answer);
                    answer.to_string()
                }
                other => panic!("expected a result, got {other:?}"),
            }
        };

        let send = |message: &str| {
            let data = json!({ "message": message });
            let database = server.lock_database();
            super::send(&database, &server.presence, bob_id, CONTACT_ADDED, 7, &data).unwrap();
            notifications::all(&database, bob_id).unwrap()[0].id
        };

        let group = || vec![PyValue::PyInteger(CONTACTS)];
        let list_of = |id| vec![PyValue::PyList(vec![PyValue::PyInteger(id)])];

        let first = send("first");
        send("second");

        ask("MarkAsProcessed", list_of(first));

        let unread = ask("GetUnprocessed", vec![]);
        assert!(!unread.contains("first"), "{unread}");
        assert!(unread.contains("second"), "{unread}");

        let contacts = ask("GetByGroupID", group());
        assert!(contacts.contains("first"), "{contacts}");

        let others = ask("GetByGroupID", vec![PyValue::PyInteger(CONTACTS + 1)]);
        assert!(!others.contains("first"), "{others}");

        ask("DeleteNotifications", list_of(first));
        let all = ask("GetAllNotifications", vec![]);
        assert!(!all.contains("first"), "{all}");
        assert!(all.contains("second"), "{all}");

        ask("MarkGroupAsProcessed", group());
        let unread = ask("GetUnprocessed", vec![]);
        assert!(!unread.contains("second"), "{unread}");

        ask("DeleteAllNotifications", vec![]);
        let all = ask("GetAllNotifications", vec![]);
        assert!(!all.contains("second"), "{all}");
    }

    #[test]
    fn there_are_no_notifications() {
        // The recording's #264
        let recorded = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
                        {b\"header\": ObjectEx1((blue.DBRowDescriptor, \
                        (((b\"notificationID\", 20), (b\"typeID\", 3), (b\"senderID\", 20), \
                        (b\"receiverID\", 20), (b\"processed\", 11), (b\"created\", 64), \
                        (b\"data\", 130), (b\"deleted\", 11)),)))}))";

        assert_eq!(
            answer_in_game("notificationMgr", "GetAllNotifications"),
            recorded
        );

        assert_eq!(answer_in_game("notificationMgr", "GetByGroupID"), recorded);
        assert_eq!(
            answer_in_game("notificationMgr", "GetUnprocessed"),
            recorded
        );
    }
}
