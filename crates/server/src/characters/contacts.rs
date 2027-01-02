//! Each character's contacts, the labels for them, and who the character blocked.

use rusqlite::{Connection, OptionalExtension};

/// How many contacts a character can have, and how many others they can block.
pub const MAX_CONTACTS: usize = 1_024;

/// Each label is one bit of a contact's labels, and the last bit is the number's sign.
const LABEL_BITS: u32 = 63;

#[derive(Debug, PartialEq)]
pub struct Contact {
    pub id: i64,
    /// From -10, terrible, to 10, excellent.
    pub standing: i64,
    /// Whether the character wants to know when the contact is in the game.
    pub watched: bool,
    /// The IDs of its labels, added up.
    pub labels: i64,
}

#[derive(Debug, PartialEq)]
pub struct Label {
    /// A power of 2.
    pub id: i64,
    pub name: String,
    /// The client's number for it.
    pub color: Option<i64>,
}

pub fn all(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<Contact>> {
    let mut query = database.prepare(
        "SELECT contact_id, standing, watched, labels FROM contacts
            WHERE character_id = ?1 ORDER BY contact_id",
    )?;

    let contacts = query.query_map([character_id], |row| {
        Ok(Contact {
            id: row.get(0)?,
            standing: row.get(1)?,
            watched: row.get(2)?,
            labels: row.get(3)?,
        })
    })?;

    contacts.collect()
}

/// Adds the contact, or changes the one that's there and keeps its labels. False if it's new and
/// the character already has the most contacts allowed.
pub fn save(
    database: &Connection,
    character_id: i64,
    contact_id: i64,
    standing: i64,
    watched: bool,
) -> rusqlite::Result<bool> {
    let query = "SELECT count(*) FROM contacts WHERE character_id = ?1 AND contact_id != ?2";
    let others: i64 = database.query_row(query, [character_id, contact_id], |row| row.get(0))?;

    if others >= MAX_CONTACTS as i64 {
        return Ok(false);
    }

    let save = "INSERT INTO contacts (character_id, contact_id, standing, watched)
        VALUES (?1, ?2, ?3, ?4)
        ON CONFLICT (character_id, contact_id)
        DO UPDATE SET standing = excluded.standing, watched = excluded.watched";

    database.execute(save, (character_id, contact_id, standing, watched))?;
    Ok(true)
}

/// Runs one change for each ID. Either all of them are saved or none are.
fn for_each(
    database: &mut Connection,
    ids: &[i64],
    change: impl Fn(&Connection, i64) -> rusqlite::Result<usize>,
) -> rusqlite::Result<()> {
    let transaction = database.transaction()?;

    for id in ids {
        change(&transaction, *id)?;
    }

    transaction.commit()
}

pub fn set_standing(
    database: &mut Connection,
    character_id: i64,
    ids: &[i64],
    standing: i64,
) -> rusqlite::Result<()> {
    let update = "UPDATE contacts SET standing = ?1 WHERE character_id = ?2 AND contact_id = ?3";

    for_each(database, ids, |database, id| {
        database.execute(update, [standing, character_id, id])
    })
}

pub fn remove(database: &mut Connection, character_id: i64, ids: &[i64]) -> rusqlite::Result<()> {
    let delete = "DELETE FROM contacts WHERE character_id = ?1 AND contact_id = ?2";

    for_each(database, ids, |database, id| {
        database.execute(delete, [character_id, id])
    })
}

/// The watched contacts, and whether each one watches the character too.
pub fn watched(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<(i64, bool)>> {
    let mut query = database.prepare(
        "SELECT mine.contact_id, coalesce(theirs.watched, 0) FROM contacts AS mine
            LEFT JOIN contacts AS theirs
            ON theirs.character_id = mine.contact_id AND theirs.contact_id = mine.character_id
            WHERE mine.character_id = ?1 AND mine.watched = 1 ORDER BY mine.contact_id",
    )?;

    query
        .query_map([character_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

pub fn watch_each_other(database: &Connection, one: i64, other: i64) -> rusqlite::Result<bool> {
    let query = "SELECT count(*) FROM contacts WHERE watched = 1
        AND ((character_id = ?1 AND contact_id = ?2) OR (character_id = ?2 AND contact_id = ?1))";

    let count: i64 = database.query_row(query, [one, other], |row| row.get(0))?;
    Ok(count == 2)
}

pub fn blocked(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut query = database
        .prepare("SELECT blocked_id FROM blocked WHERE character_id = ?1 ORDER BY blocked_id")?;

    query.query_map([character_id], |row| row.get(0))?.collect()
}

/// False if the character would have blocked too many.
pub fn block(database: &mut Connection, character_id: i64, ids: &[i64]) -> rusqlite::Result<bool> {
    if blocked(database, character_id)?.len() + ids.len() > MAX_CONTACTS {
        return Ok(false);
    }

    let insert = "INSERT OR IGNORE INTO blocked (character_id, blocked_id) VALUES (?1, ?2)";

    for_each(database, ids, |database, id| {
        database.execute(insert, [character_id, id])
    })?;

    Ok(true)
}

pub fn unblock(database: &mut Connection, character_id: i64, ids: &[i64]) -> rusqlite::Result<()> {
    let delete = "DELETE FROM blocked WHERE character_id = ?1 AND blocked_id = ?2";

    for_each(database, ids, |database, id| {
        database.execute(delete, [character_id, id])
    })
}

pub fn labels(database: &Connection, character_id: i64) -> rusqlite::Result<Vec<Label>> {
    let mut query = database.prepare(
        "SELECT id, name, color FROM contact_labels WHERE character_id = ?1 ORDER BY id",
    )?;

    let labels = query.query_map([character_id], |row| {
        Ok(Label {
            id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
        })
    })?;

    labels.collect()
}

/// The new label's ID. None if every ID is in use.
pub fn create_label(
    database: &Connection,
    character_id: i64,
    name: &str,
    color: Option<i64>,
) -> rusqlite::Result<Option<i64>> {
    let in_use = labels(database, character_id)?;

    let free = (0..LABEL_BITS)
        .map(|bit| 1_i64 << bit)
        .find(|id| in_use.iter().all(|label| label.id != *id));

    if let Some(id) = free {
        let insert = "INSERT INTO contact_labels (character_id, id, name, color)
            VALUES (?1, ?2, ?3, ?4)";

        database.execute(insert, (character_id, id, name, color))?;
    }

    Ok(free)
}

/// Without a name or a color, that one stays the same.
pub fn edit_label(
    database: &Connection,
    character_id: i64,
    id: i64,
    name: Option<&str>,
    color: Option<i64>,
) -> rusqlite::Result<()> {
    let update = "UPDATE contact_labels SET name = coalesce(?1, name), color = coalesce(?2, color)
        WHERE character_id = ?3 AND id = ?4";

    database.execute(update, (name, color, character_id, id))?;
    Ok(())
}

/// Takes it off the contacts too, since its ID can be used again.
pub fn delete_label(database: &mut Connection, character_id: i64, id: i64) -> rusqlite::Result<()> {
    let transaction = database.transaction()?;

    let delete = "DELETE FROM contact_labels WHERE character_id = ?1 AND id = ?2";
    transaction.execute(delete, [character_id, id])?;

    let update = "UPDATE contacts SET labels = labels & ~?2 WHERE character_id = ?1";
    transaction.execute(update, [character_id, id])?;

    transaction.commit()
}

/// Does nothing if the character has no such label.
pub fn assign_label(
    database: &mut Connection,
    character_id: i64,
    ids: &[i64],
    label_id: i64,
) -> rusqlite::Result<()> {
    let query = "SELECT id FROM contact_labels WHERE character_id = ?1 AND id = ?2";

    let label: Option<i64> = database
        .query_row(query, [character_id, label_id], |row| row.get(0))
        .optional()?;

    if label.is_none() {
        return Ok(());
    }

    let update = "UPDATE contacts SET labels = labels | ?1
        WHERE character_id = ?2 AND contact_id = ?3";

    for_each(database, ids, |database, id| {
        database.execute(update, [label_id, character_id, id])
    })
}

pub fn remove_label(
    database: &mut Connection,
    character_id: i64,
    ids: &[i64],
    label_id: i64,
) -> rusqlite::Result<()> {
    let update = "UPDATE contacts SET labels = labels & ~?1
        WHERE character_id = ?2 AND contact_id = ?3";

    for_each(database, ids, |database, id| {
        database.execute(update, [label_id, character_id, id])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    fn bob_and_ann() -> (Connection, i64, i64) {
        let database = database();
        let bob = create_character(&database, ACCOUNT_ID, "Bob");
        let ann = create_character(&database, ACCOUNT_ID, "Ann");

        (database, bob, ann)
    }

    #[test]
    fn editing_a_contact_keeps_its_labels() {
        let (mut database, bob, ann) = bob_and_ann();

        assert!(save(&database, bob, ann, 5, false).unwrap());
        let friends = create_label(&database, bob, "Friends", None).unwrap();
        assign_label(&mut database, bob, &[ann], friends.unwrap()).unwrap();
        assert!(save(&database, bob, ann, -10, true).unwrap());

        let contact = Contact {
            id: ann,
            standing: -10,
            watched: true,
            labels: 1,
        };

        assert_eq!(all(&database, bob).unwrap(), vec![contact]);
        assert_eq!(all(&database, ann).unwrap(), vec![]);

        remove(&mut database, bob, &[ann]).unwrap();
        assert_eq!(all(&database, bob).unwrap(), vec![]);
    }

    #[test]
    fn watching_takes_two() {
        let (database, bob, ann) = bob_and_ann();

        save(&database, bob, ann, 0, true).unwrap();
        assert_eq!(watched(&database, bob).unwrap(), vec![(ann, false)]);
        assert!(!watch_each_other(&database, bob, ann).unwrap());

        save(&database, ann, bob, 0, true).unwrap();
        assert_eq!(watched(&database, bob).unwrap(), vec![(ann, true)]);
        assert!(watch_each_other(&database, ann, bob).unwrap());

        save(&database, ann, bob, 0, false).unwrap();
        assert_eq!(watched(&database, bob).unwrap(), vec![(ann, false)]);
        assert_eq!(watched(&database, ann).unwrap(), vec![]);
    }

    #[test]
    fn a_deleted_label_is_taken_off_the_contacts() {
        let (mut database, bob, ann) = bob_and_ann();
        save(&database, bob, ann, 0, false).unwrap();

        let labels_of_ann = |database: &Connection| all(database, bob).unwrap()[0].labels;
        let new_label = |database: &Connection| create_label(database, bob, "New", None).unwrap();

        assert_eq!(new_label(&database), Some(1));
        assert_eq!(new_label(&database), Some(2));

        // 4 isn't a label
        for id in [1, 2, 4] {
            assign_label(&mut database, bob, &[ann], id).unwrap();
        }

        assert_eq!(labels_of_ann(&database), 3);

        delete_label(&mut database, bob, 1).unwrap();
        assert_eq!(labels_of_ann(&database), 2);
        assert_eq!(new_label(&database), Some(1));
        assert_eq!(labels_of_ann(&database), 2);

        remove_label(&mut database, bob, &[ann], 2).unwrap();
        assert_eq!(labels_of_ann(&database), 0);
    }

    #[test]
    fn a_label_can_change_its_name_or_color() {
        let (database, bob, _) = bob_and_ann();
        create_label(&database, bob, "Friends", Some(3)).unwrap();

        edit_label(&database, bob, 1, Some("Enemies"), None).unwrap();
        edit_label(&database, bob, 1, None, Some(4)).unwrap();

        let label = Label {
            id: 1,
            name: "Enemies".to_string(),
            color: Some(4),
        };

        assert_eq!(labels(&database, bob).unwrap(), vec![label]);
    }

    #[test]
    fn there_are_limits() {
        let (mut database, bob, ann) = bob_and_ann();
        let most: Vec<i64> = (1..=MAX_CONTACTS as i64).collect();

        for id in &most {
            assert!(save(&database, bob, *id, 0, false).unwrap());
        }

        assert!(!save(&database, bob, ann, 0, false).unwrap());
        assert!(save(&database, bob, 1, 5, false).unwrap());

        assert!(block(&mut database, bob, &most).unwrap());
        assert!(!block(&mut database, bob, &[ann]).unwrap());

        unblock(&mut database, bob, &[1]).unwrap();
        assert!(block(&mut database, bob, &[ann]).unwrap());

        for _ in 0..LABEL_BITS {
            let id = create_label(&database, bob, "New", None).unwrap();
            assert!(id.unwrap() > 0);
        }

        assert_eq!(create_label(&database, bob, "New", None).unwrap(), None);
    }
}
