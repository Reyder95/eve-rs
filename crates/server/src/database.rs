//! The server's SQLite database: one file in the `data` folder.
//!
//! The database remembers how many migrations it has had, in SQLite's own `user_version`. When
//! the server starts, any newer ones run in order, so a database made by an older version of the
//! server catches up without losing anything.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

pub const DATABASE_FILE: &str = "eve-rs.db";

/// Each step takes the database up one version. Steps are only ever added to the end. Once a
/// step is released it never changes, because databases out there have already run it.
pub const MIGRATIONS: &[&str] = &[
    // 1. Accounts. Names match whatever their case, and an id is never given out twice.
    "CREATE TABLE accounts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        password_hash BLOB NOT NULL,
        created_at INTEGER NOT NULL
    );",
    // 2. Each account is Omega (1) or Alpha (0). The ones from before this are Omega.
    "ALTER TABLE accounts ADD COLUMN omega INTEGER NOT NULL DEFAULT 1 CHECK (omega IN (0, 1));",
    // 3. Characters. EVE's character IDs run from 90 million up to 98 million, where the player
    // corporations start, so the first one here is 90000001.
    "CREATE TABLE characters (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id INTEGER NOT NULL REFERENCES accounts (id),
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        race_id INTEGER NOT NULL,
        bloodline_id INTEGER NOT NULL,
        gender INTEGER NOT NULL,
        ancestry_id INTEGER NOT NULL,
        school_id INTEGER NOT NULL,
        corporation_id INTEGER NOT NULL,
        station_id INTEGER NOT NULL,
        appearance BLOB NOT NULL,
        portrait BLOB NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE INDEX characters_by_account ON characters (account_id);
    INSERT INTO sqlite_sequence (name, seq) VALUES ('characters', 90000000);",
    // 4. Items, and the ship each character is in. An item's location is the ID of a station,
    // a character or another item, and the flag is the place inside it. Item IDs start above a
    // trillion, away from the IDs of everything else. Characters from before this get their
    // ship when the server starts, since the game data says which one.
    "CREATE TABLE items (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        type_id INTEGER NOT NULL,
        owner_id INTEGER NOT NULL,
        location_id INTEGER NOT NULL,
        flag_id INTEGER NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity > 0),
        assembled INTEGER NOT NULL CHECK (assembled IN (0, 1))
    );
    CREATE INDEX items_by_location ON items (location_id, owner_id);
    INSERT INTO sqlite_sequence (name, seq) VALUES ('items', 1000000000000);
    ALTER TABLE characters ADD COLUMN ship_id INTEGER REFERENCES items (id);",
    // 5. Launchers. The server's ID is made when it first starts, and is the only row in its
    // table. Each launcher that's signed in to an account has a key, kept here as a hash.
    "CREATE TABLE server (
        id TEXT NOT NULL
    );
    CREATE TABLE sign_ins (
        key_hash BLOB PRIMARY KEY,
        account_id INTEGER NOT NULL REFERENCES accounts (id),
        created_at INTEGER NOT NULL
    );",
    // 6. Skills, each one with its skill points. Characters from before this get their starting
    // skills when the server starts.
    "CREATE TABLE skills (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        type_id INTEGER NOT NULL,
        level INTEGER NOT NULL CHECK (level BETWEEN 0 AND 5),
        points INTEGER NOT NULL CHECK (points >= 0),
        PRIMARY KEY (character_id, type_id)
    );",
    // 7. The names players give their ships. NULL is a ship that was never renamed.
    "ALTER TABLE items ADD COLUMN name TEXT;",
    // 8. The biography on each character's sheet.
    "ALTER TABLE characters ADD COLUMN biography TEXT NOT NULL DEFAULT '';",
    // 9. The notes each character writes. The subject is the ID of whatever the note is about: a
    // character, a corporation, an item or a place.
    "CREATE TABLE notes (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        subject_id INTEGER NOT NULL,
        note TEXT NOT NULL,
        PRIMARY KEY (character_id, subject_id)
    );",
    // 10. Wallets, in hundredths of an ISK. Characters from before this get 100,000 ISK.
    "ALTER TABLE characters ADD COLUMN isk_cents INTEGER NOT NULL DEFAULT 10000000;",
    // 11. Whether a module fitted to a ship is online (1).
    "ALTER TABLE items ADD COLUMN online INTEGER NOT NULL DEFAULT 0 CHECK (online IN (0, 1));",
    // 12. Saved fittings, and the modules and cargo in each one. An id is never given out twice.
    "CREATE TABLE fittings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        owner_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        description TEXT NOT NULL,
        ship_type_id INTEGER NOT NULL,
        saved_at INTEGER NOT NULL
    );
    CREATE INDEX fittings_by_owner ON fittings (owner_id);
    CREATE TABLE fitting_items (
        id INTEGER PRIMARY KEY,
        fitting_id INTEGER NOT NULL REFERENCES fittings (id) ON DELETE CASCADE,
        type_id INTEGER NOT NULL,
        flag_id INTEGER NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity > 0)
    );
    CREATE INDEX fitting_items_by_fitting ON fitting_items (fitting_id);",
    // 13. Whether an account is a GM (1), which can use commands.
    "ALTER TABLE accounts ADD COLUMN gm INTEGER NOT NULL DEFAULT 0 CHECK (gm IN (0, 1));",
    // 14. The skills each character is training, in order. The times are in seconds since 1970,
    // and NULL while the queue is paused.
    "CREATE TABLE skill_queue (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        position INTEGER NOT NULL,
        type_id INTEGER NOT NULL,
        level INTEGER NOT NULL CHECK (level BETWEEN 1 AND 5),
        start_points INTEGER NOT NULL,
        end_points INTEGER NOT NULL,
        starts_at INTEGER,
        ends_at INTEGER,
        PRIMARY KEY (character_id, position)
    );",
    // 15. Skill plans, and the skills in each one, in order. A plan's id is 16 random bytes.
    "CREATE TABLE skill_plans (
        id BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
        character_id INTEGER NOT NULL REFERENCES characters (id),
        name TEXT NOT NULL,
        description TEXT NOT NULL
    );
    CREATE INDEX skill_plans_by_character ON skill_plans (character_id);
    CREATE TABLE skill_plan_skills (
        plan_id BLOB NOT NULL REFERENCES skill_plans (id) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        type_id INTEGER NOT NULL,
        level INTEGER NOT NULL CHECK (level BETWEEN 1 AND 5),
        PRIMARY KEY (plan_id, position)
    );",
    // 16. The skill plan each character tracks. NULL is none. It can be one of the game's own plans,
    // which aren't in skill_plans.
    "ALTER TABLE characters ADD COLUMN tracked_skill_plan BLOB
        CHECK (length(tracked_skill_plan) = 16);",
    // 17. The milestones in each skill plan. With a level, the type is a skill to train that far.
    // Without one, it's something to be able to use.
    "CREATE TABLE skill_plan_milestones (
        id BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
        plan_id BLOB NOT NULL REFERENCES skill_plans (id) ON DELETE CASCADE,
        type_id INTEGER NOT NULL,
        level INTEGER CHECK (level BETWEEN 1 AND 5)
    );
    CREATE INDEX skill_plan_milestones_by_plan ON skill_plan_milestones (plan_id);",
    // 18. What happened to each character's skills, and when the character last left the game. The
    // event is the client's number for it. left_at is NULL until the first time.
    "CREATE TABLE skill_history (
        id INTEGER PRIMARY KEY,
        character_id INTEGER NOT NULL REFERENCES characters (id),
        event INTEGER NOT NULL,
        type_id INTEGER NOT NULL,
        level INTEGER NOT NULL,
        start_points INTEGER NOT NULL,
        end_points INTEGER NOT NULL,
        happened_at INTEGER NOT NULL
    );
    CREATE INDEX skill_history_by_time ON skill_history (character_id, happened_at);
    ALTER TABLE characters ADD COLUMN left_at INTEGER;",
    // 19. The picture of each character, as a JPEG.
    "CREATE TABLE portraits (
        character_id INTEGER PRIMARY KEY REFERENCES characters (id),
        picture BLOB NOT NULL
    );",
    // 20. What each character keeps in the Notepad: notes, and the list of folders. An id is never
    // given out twice.
    "CREATE TABLE notepad (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        character_id INTEGER NOT NULL REFERENCES characters (id),
        label TEXT NOT NULL,
        text TEXT NOT NULL
    );
    CREATE INDEX notepad_by_character ON notepad (character_id);",
    // 21. Each character's contacts, the labels for them, and who the character blocked. A label's
    // id is a power of 2, and a contact's labels are the sum of theirs.
    "CREATE TABLE contacts (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        contact_id INTEGER NOT NULL,
        standing INTEGER NOT NULL CHECK (standing BETWEEN -10 AND 10),
        watched INTEGER NOT NULL CHECK (watched IN (0, 1)),
        labels INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (character_id, contact_id)
    );
    CREATE TABLE contact_labels (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        id INTEGER NOT NULL,
        name TEXT NOT NULL,
        color INTEGER,
        PRIMARY KEY (character_id, id)
    );
    CREATE TABLE blocked (
        character_id INTEGER NOT NULL REFERENCES characters (id),
        blocked_id INTEGER NOT NULL,
        PRIMARY KEY (character_id, blocked_id)
    );",
    // 22. Each character's notifications. The client remembers them by id, so one is never given
    // out twice.
    "CREATE TABLE notifications (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        receiver_id INTEGER NOT NULL REFERENCES characters (id),
        type_id INTEGER NOT NULL,
        sender_id INTEGER NOT NULL,
        created INTEGER NOT NULL,
        data TEXT NOT NULL,
        read INTEGER NOT NULL CHECK (read IN (0, 1))
    );
    CREATE INDEX notifications_by_receiver ON notifications (receiver_id);",
    // 23. The chat channels players create. The client remembers them by id, so one is never given
    // out twice.
    "CREATE TABLE chat_channels (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        owner_id INTEGER NOT NULL REFERENCES characters (id),
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    );
    CREATE INDEX chat_channels_by_owner ON chat_channels (owner_id);",
    // 24. What a channel's owner sets, and what characters and corporations can do in it. The
    // password is a salted hash. A mute or a ban without an end lasts until someone removes it.
    "ALTER TABLE chat_channels ADD COLUMN message TEXT NOT NULL DEFAULT '';
    ALTER TABLE chat_channels ADD COLUMN access TEXT NOT NULL DEFAULT 'open'
        CHECK (access IN ('open', 'moderated', 'members'));
    ALTER TABLE chat_channels ADD COLUMN password BLOB;
    CREATE TABLE chat_channel_rights (
        channel_id INTEGER NOT NULL REFERENCES chat_channels (id) ON DELETE CASCADE,
        subject_id INTEGER NOT NULL,
        rights TEXT NOT NULL CHECK (rights IN ('owner', 'operator', 'member', 'banned')),
        PRIMARY KEY (channel_id, subject_id)
    );
    CREATE INDEX chat_channel_rights_by_subject ON chat_channel_rights (subject_id);
    CREATE TABLE chat_channel_restrictions (
        channel_id INTEGER NOT NULL REFERENCES chat_channels (id) ON DELETE CASCADE,
        character_id INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('mute', 'ban')),
        reason TEXT NOT NULL,
        ends_at INTEGER,
        PRIMARY KEY (channel_id, character_id, kind)
    );",
];

#[derive(Debug)]
pub enum DatabaseError {
    Folder(io::Error),
    Sqlite(rusqlite::Error),
    TooNew { version: usize, known: usize },
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            DatabaseError::Folder(error) => write!(f, "{error}"),
            DatabaseError::Sqlite(error) => write!(f, "{error}"),
            DatabaseError::TooNew { version, known } => write!(
                f,
                "database version {version} is newer than this server supports ({known}). \
                 Use a newer server or restore a backup"
            ),
        }
    }
}

/// The database's version before and after migrating.
#[derive(Debug, PartialEq)]
pub struct Versions {
    pub before: usize,
    pub after: usize,
}

pub fn file(folder: &Path) -> PathBuf {
    folder.join(DATABASE_FILE)
}

/// Opens the database in the folder, creating both if they don't exist yet.
pub fn open(folder: &Path) -> Result<Connection, DatabaseError> {
    if let Err(error) = fs::create_dir_all(folder) {
        return Err(DatabaseError::Folder(error));
    }

    let database = match Connection::open(file(folder)) {
        Ok(database) => database,
        Err(error) => return Err(DatabaseError::Sqlite(error)),
    };

    // Write-ahead logging lets reading carry on while something is being saved
    let settings = "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;";

    match database.execute_batch(settings) {
        Ok(()) => Ok(database),
        Err(error) => Err(DatabaseError::Sqlite(error)),
    }
}

/// Runs every step the database hasn't had yet, in order.
pub fn migrate(database: &mut Connection, migrations: &[&str]) -> Result<Versions, DatabaseError> {
    let before = match version(database) {
        Ok(version) => version,
        Err(error) => return Err(DatabaseError::Sqlite(error)),
    };

    if before > migrations.len() {
        return Err(DatabaseError::TooNew {
            version: before,
            known: migrations.len(),
        });
    }

    for (index, step) in migrations.iter().enumerate() {
        if index < before {
            continue;
        }

        if let Err(error) = run_step(database, step, index + 1) {
            return Err(DatabaseError::Sqlite(error));
        }
    }

    Ok(Versions {
        before,
        after: migrations.len(),
    })
}

/// The step and its new version number are saved together, so a step that fails leaves the
/// database exactly as it was.
fn run_step(database: &mut Connection, step: &str, version: usize) -> rusqlite::Result<()> {
    let transaction = database.transaction()?;
    transaction.execute_batch(step)?;
    transaction.pragma_update(None, "user_version", version as u32)?;
    transaction.commit()
}

fn version(database: &Connection) -> rusqlite::Result<usize> {
    let version: u32 = database.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(version as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_table(database: &Connection, name: &str) -> bool {
        let query = "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1";
        let count: i64 = database.query_row(query, [name], |row| row.get(0)).unwrap();

        count == 1
    }

    #[test]
    fn a_new_database_gets_every_step() {
        let mut database = Connection::open_in_memory().unwrap();

        let versions = migrate(&mut database, MIGRATIONS).unwrap();

        assert_eq!(
            versions,
            Versions {
                before: 0,
                after: MIGRATIONS.len()
            }
        );

        assert!(has_table(&database, "accounts"));
        assert!(has_table(&database, "characters"));
    }

    #[test]
    fn running_again_changes_nothing() {
        let mut database = Connection::open_in_memory().unwrap();
        migrate(&mut database, MIGRATIONS).unwrap();

        let versions = migrate(&mut database, MIGRATIONS).unwrap();

        assert_eq!(versions.before, versions.after);
    }

    #[test]
    fn an_old_database_only_gets_the_new_steps() {
        let steps = ["CREATE TABLE first (x);", "CREATE TABLE second (y);"];
        let mut database = Connection::open_in_memory().unwrap();
        migrate(&mut database, &steps[..1]).unwrap();

        let versions = migrate(&mut database, &steps).unwrap();

        assert_eq!(
            versions,
            Versions {
                before: 1,
                after: 2
            }
        );

        assert!(has_table(&database, "first"));
        assert!(has_table(&database, "second"));
    }

    #[test]
    fn a_failed_step_leaves_no_trace() {
        let steps = [
            "CREATE TABLE first (x);",
            "CREATE TABLE second (y); NOT SQL;",
        ];

        let mut database = Connection::open_in_memory().unwrap();

        match migrate(&mut database, &steps) {
            Err(DatabaseError::Sqlite(_)) => {}
            other => panic!("expected an SQLite error, got {other:?}"),
        }

        assert_eq!(version(&database).unwrap(), 1);
        assert!(has_table(&database, "first"));
        assert!(!has_table(&database, "second"));
    }

    #[test]
    fn a_newer_database_is_refused() {
        let steps = ["CREATE TABLE first (x);", "CREATE TABLE second (y);"];
        let mut database = Connection::open_in_memory().unwrap();
        migrate(&mut database, &steps).unwrap();

        let error = match migrate(&mut database, &steps[..1]) {
            Err(error) => error,
            Ok(versions) => panic!("a newer database was accepted: {versions:?}"),
        };

        assert_eq!(
            error.to_string(),
            "database version 2 is newer than this server supports (1). \
             Use a newer server or restore a backup"
        );
    }

    #[test]
    fn account_names_match_whatever_their_case() {
        let mut database = Connection::open_in_memory().unwrap();
        migrate(&mut database, MIGRATIONS).unwrap();

        let insert = "INSERT INTO accounts (name, password_hash, created_at) VALUES (?1, x'00', 0)";

        database.execute(insert, ["Scarlet"]).unwrap();

        assert!(database.execute(insert, ["scarlet"]).is_err());
    }

    #[test]
    fn accounts_from_before_clone_grades_are_omega() {
        let mut database = Connection::open_in_memory().unwrap();
        migrate(&mut database, &MIGRATIONS[..1]).unwrap();

        let insert = "INSERT INTO accounts (name, password_hash, created_at) VALUES (?1, x'00', 0)";
        database.execute(insert, ["Scarlet"]).unwrap();

        migrate(&mut database, MIGRATIONS).unwrap();

        let query = "SELECT omega FROM accounts WHERE name = 'Scarlet'";
        let omega: bool = database.query_row(query, [], |row| row.get(0)).unwrap();

        assert!(omega);
    }

    #[test]
    fn open_creates_the_folder_and_the_file() {
        let folder = std::env::temp_dir()
            .join(format!("eve-rs-database-{}", std::process::id()))
            .join("data");

        let _ = fs::remove_dir_all(&folder);

        let database = open(&folder).unwrap();
        drop(database);

        assert!(file(&folder).exists());
    }
}
