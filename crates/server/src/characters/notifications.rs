//! Each character's notifications.

use rusqlite::Connection;

/// How many a character keeps. The oldest ones are deleted to make room.
const MAX_NOTIFICATIONS: i64 = 1_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub id: i64,
    pub receiver_id: i64,
    /// What it's about, as the client numbers it.
    pub type_id: i64,
    pub sender_id: i64,
    /// In seconds since 1970.
    pub created: i64,
    /// The details the client puts in its text, as JSON.
    pub data: String,
    pub read: bool,
}

/// Saves the notification and gives its ID. The one in `notification` isn't used.
pub fn add(database: &Connection, notification: &Notification) -> rusqlite::Result<i64> {
    let insert = "INSERT INTO notifications (receiver_id, type_id, sender_id, created, data, read)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

    let values = (
        notification.receiver_id,
        notification.type_id,
        notification.sender_id,
        notification.created,
        &notification.data,
        notification.read,
    );

    database.execute(insert, values)?;
    let id = database.last_insert_rowid();

    let delete = "DELETE FROM notifications WHERE id IN (
        SELECT id FROM notifications WHERE receiver_id = ?1
        ORDER BY id DESC LIMIT -1 OFFSET ?2)";

    database.execute(delete, [notification.receiver_id, MAX_NOTIFICATIONS])?;
    Ok(id)
}

/// Newest first.
pub fn all(database: &Connection, receiver_id: i64) -> rusqlite::Result<Vec<Notification>> {
    let mut query = database.prepare(
        "SELECT id, type_id, sender_id, created, data, read FROM notifications
            WHERE receiver_id = ?1 ORDER BY id DESC",
    )?;

    query
        .query_map([receiver_id], |row| {
            Ok(Notification {
                id: row.get(0)?,
                receiver_id,
                type_id: row.get(1)?,
                sender_id: row.get(2)?,
                created: row.get(3)?,
                data: row.get(4)?,
                read: row.get(5)?,
            })
        })?
        .collect()
}

pub fn mark_read(database: &mut Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for_each(
        database,
        ids,
        "UPDATE notifications SET read = 1 WHERE id = ?1",
    )
}

pub fn delete(database: &mut Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for_each(database, ids, "DELETE FROM notifications WHERE id = ?1")
}

/// Either all of them change or none do.
fn for_each(database: &mut Connection, ids: &[i64], change: &str) -> rusqlite::Result<()> {
    let transaction = database.transaction()?;

    for id in ids {
        transaction.execute(change, [id])?;
    }

    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    fn notification(receiver_id: i64) -> Notification {
        Notification {
            id: 0,
            receiver_id,
            type_id: 89,
            sender_id: 7,
            created: 1_000,
            data: "{}".to_string(),
            read: false,
        }
    }

    #[test]
    fn notifications_are_saved_read_and_deleted() {
        let mut database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        let first = add(&database, &notification(bob)).unwrap();
        let second = add(&database, &notification(bob)).unwrap();
        add(&database, &notification(ann)).unwrap();

        mark_read(&mut database, &[first]).unwrap();

        let expected = vec![
            Notification {
                id: second,
                ..notification(bob)
            },
            Notification {
                id: first,
                read: true,
                ..notification(bob)
            },
        ];

        assert_eq!(all(&database, bob).unwrap(), expected);

        delete(&mut database, &[first, second]).unwrap();
        assert_eq!(all(&database, bob).unwrap(), vec![]);
        assert_eq!(all(&database, ann).unwrap().len(), 1);
    }

    #[test]
    fn the_oldest_make_room_for_new_ones() {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let first = add(&database, &notification(bob)).unwrap();

        for _ in 0..MAX_NOTIFICATIONS {
            add(&database, &notification(bob)).unwrap();
        }

        let saved = all(&database, bob).unwrap();
        assert_eq!(saved.len() as i64, MAX_NOTIFICATIONS);
        assert!(saved.iter().all(|notification| notification.id != first));
    }
}
