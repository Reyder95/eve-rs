//! What each player can do in a channel. The owner gives rights to characters and to whole
//! corporations, and a character's own rights count before those of its corporation.

use rusqlite::{Connection, OptionalExtension};

use super::{Access, PlayerChannel};

/// Shown to a player who can't speak because the channel is moderated.
const MODERATED: &str = "Only members can speak in this channel.";

/// The most rights, mutes and bans that are saved for one channel.
const MOST_SAVED: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rights {
    Owner,
    Operator,
    Member,
    Banned,
}

/// What a player can do in a channel right now.
#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    Owner,
    Operator,
    Speaker,
    /// With the reason the player can't speak.
    Listener(String),
    /// Can't be in the channel.
    ShutOut,
}

/// Something that can end by itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Restriction {
    Mute,
    Ban,
}

impl Rights {
    fn name(self) -> &'static str {
        match self {
            Rights::Owner => "owner",
            Rights::Operator => "operator",
            Rights::Member => "member",
            Rights::Banned => "banned",
        }
    }
}

impl Restriction {
    fn name(self) -> &'static str {
        match self {
            Restriction::Mute => "mute",
            Restriction::Ban => "ban",
        }
    }
}

impl Standing {
    /// Whether the player can manage others.
    pub fn is_operator(&self) -> bool {
        matches!(self, Standing::Owner | Standing::Operator)
    }
}

pub fn standing(
    database: &Connection,
    channel: &PlayerChannel,
    character_id: i64,
    corporation_id: i64,
    now: i64,
) -> rusqlite::Result<Standing> {
    if channel.owner_id == character_id {
        return Ok(Standing::Owner);
    }

    let rights = match find(database, channel.id, character_id)? {
        Some(rights) => Some(rights),
        None => find(database, channel.id, corporation_id)?,
    };

    match rights {
        Some(Rights::Owner) => return Ok(Standing::Owner),
        Some(Rights::Operator) => return Ok(Standing::Operator),
        Some(Rights::Banned) => return Ok(Standing::ShutOut),
        Some(Rights::Member) | None => {}
    }

    let is_member = rights.is_some();
    let restricted = |kind| reason(database, channel.id, character_id, kind, now);

    if restricted(Restriction::Ban)?.is_some() {
        return Ok(Standing::ShutOut);
    }

    if channel.access == Access::MembersOnly && !is_member {
        return Ok(Standing::ShutOut);
    }

    if let Some(reason) = restricted(Restriction::Mute)? {
        return Ok(Standing::Listener(reason));
    }

    if channel.access == Access::Moderated && !is_member {
        return Ok(Standing::Listener(MODERATED.to_string()));
    }

    Ok(Standing::Speaker)
}

pub fn find(
    database: &Connection,
    channel_id: i64,
    subject_id: i64,
) -> rusqlite::Result<Option<Rights>> {
    let query = "SELECT rights FROM chat_channel_rights WHERE channel_id = ?1 AND subject_id = ?2";

    let name: Option<String> = database
        .query_row(query, [channel_id, subject_id], |row| row.get(0))
        .optional()?;

    Ok(name.map(|name| match name.as_str() {
        "owner" => Rights::Owner,
        "operator" => Rights::Operator,
        "member" => Rights::Member,
        _ => Rights::Banned,
    }))
}

/// The characters and corporations with these rights. The one who created the channel isn't
/// included.
pub fn with(database: &Connection, channel_id: i64, rights: Rights) -> rusqlite::Result<Vec<i64>> {
    let mut query = database.prepare(
        "SELECT subject_id FROM chat_channel_rights
        WHERE channel_id = ?1 AND rights = ?2 ORDER BY subject_id",
    )?;

    query
        .query_map((channel_id, rights.name()), |row| row.get(0))?
        .collect()
}

/// Replaces the rights it has. Gives false if the channel already has too many saved.
pub fn set(
    database: &Connection,
    channel_id: i64,
    subject_id: i64,
    rights: Rights,
) -> rusqlite::Result<bool> {
    if find(database, channel_id, subject_id)?.is_none() && is_full(database, channel_id)? {
        return Ok(false);
    }

    let insert = "INSERT OR REPLACE INTO chat_channel_rights (channel_id, subject_id, rights)
        VALUES (?1, ?2, ?3)";

    database.execute(insert, (channel_id, subject_id, rights.name()))?;
    Ok(true)
}

pub fn remove(database: &Connection, channel_id: i64, subject_id: i64) -> rusqlite::Result<()> {
    let delete = "DELETE FROM chat_channel_rights WHERE channel_id = ?1 AND subject_id = ?2";
    database.execute(delete, [channel_id, subject_id])?;

    Ok(())
}

/// The characters that are muted or banned for a time.
pub fn restricted(
    database: &Connection,
    channel_id: i64,
    kind: Restriction,
    now: i64,
) -> rusqlite::Result<Vec<i64>> {
    let mut query = database.prepare(
        "SELECT character_id FROM chat_channel_restrictions
        WHERE channel_id = ?1 AND kind = ?2 AND (ends_at IS NULL OR ends_at > ?3)
        ORDER BY character_id",
    )?;

    query
        .query_map((channel_id, kind.name(), now), |row| row.get(0))?
        .collect()
}

/// Without an end, it lasts until someone removes it. Gives false if the channel already has too
/// many saved.
pub fn restrict(
    database: &Connection,
    channel_id: i64,
    character_id: i64,
    kind: Restriction,
    reason: &str,
    ends_at: Option<i64>,
) -> rusqlite::Result<bool> {
    if is_full(database, channel_id)? {
        return Ok(false);
    }

    let insert = "INSERT OR REPLACE INTO chat_channel_restrictions
        (channel_id, character_id, kind, reason, ends_at) VALUES (?1, ?2, ?3, ?4, ?5)";

    database.execute(
        insert,
        (channel_id, character_id, kind.name(), reason, ends_at),
    )?;

    Ok(true)
}

/// Does nothing if the character isn't muted.
pub fn set_mute_end(
    database: &Connection,
    channel_id: i64,
    character_id: i64,
    ends_at: i64,
) -> rusqlite::Result<()> {
    let update = "UPDATE chat_channel_restrictions SET ends_at = ?1
        WHERE channel_id = ?2 AND character_id = ?3 AND kind = 'mute'";

    database.execute(update, [ends_at, channel_id, character_id])?;
    Ok(())
}

pub fn unrestrict(
    database: &Connection,
    channel_id: i64,
    character_id: i64,
    kind: Restriction,
) -> rusqlite::Result<()> {
    let delete = "DELETE FROM chat_channel_restrictions
        WHERE channel_id = ?1 AND character_id = ?2 AND kind = ?3";

    database.execute(delete, (channel_id, character_id, kind.name()))?;
    Ok(())
}

pub fn remove_ended(database: &Connection, channel_id: i64, now: i64) -> rusqlite::Result<()> {
    let delete = "DELETE FROM chat_channel_restrictions WHERE channel_id = ?1 AND ends_at <= ?2";
    database.execute(delete, [channel_id, now])?;

    Ok(())
}

/// Why the character is restricted, or None if it isn't.
fn reason(
    database: &Connection,
    channel_id: i64,
    character_id: i64,
    kind: Restriction,
    now: i64,
) -> rusqlite::Result<Option<String>> {
    let query = "SELECT reason FROM chat_channel_restrictions
        WHERE channel_id = ?1 AND character_id = ?2 AND kind = ?3
            AND (ends_at IS NULL OR ends_at > ?4)";

    database
        .query_row(query, (channel_id, character_id, kind.name(), now), |row| {
            row.get(0)
        })
        .optional()
}

fn is_full(database: &Connection, channel_id: i64) -> rusqlite::Result<bool> {
    let query = "SELECT (SELECT count(*) FROM chat_channel_rights WHERE channel_id = ?1)
        + (SELECT count(*) FROM chat_channel_restrictions WHERE channel_id = ?1)";

    let count: i64 = database.query_row(query, [channel_id], |row| row.get(0))?;
    Ok(count >= MOST_SAVED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::player_channels;
    use crate::services::tests::{ACCOUNT_ID, create_character, database};

    const ANN: i64 = 2;
    const CORPORATION: i64 = 5;
    const NOW: i64 = 1_000;

    fn boats(database: &Connection, access: Access) -> PlayerChannel {
        let bob = create_character(database, ACCOUNT_ID, "Bob");
        player_channels::create(database, bob, "Boats").unwrap();

        let mut boats = player_channels::find(database, 1).unwrap().unwrap();
        boats.access = access;
        boats
    }

    fn of_ann(database: &Connection, channel: &PlayerChannel) -> Standing {
        standing(database, channel, ANN, CORPORATION, NOW).unwrap()
    }

    #[test]
    fn the_access_decides_for_everyone_else() {
        let database = database();
        let mut boats = boats(&database, Access::Open);
        assert_eq!(of_ann(&database, &boats), Standing::Speaker);

        boats.access = Access::Moderated;
        let listener = Standing::Listener(MODERATED.to_string());
        assert_eq!(of_ann(&database, &boats), listener);

        boats.access = Access::MembersOnly;
        assert_eq!(of_ann(&database, &boats), Standing::ShutOut);

        let owner = standing(&database, &boats, boats.owner_id, CORPORATION, NOW);
        assert_eq!(owner, Ok(Standing::Owner));
    }

    #[test]
    fn rights_of_a_character_count_before_its_corporations() {
        let database = database();
        let boats = boats(&database, Access::MembersOnly);

        set(&database, boats.id, CORPORATION, Rights::Member).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::Speaker);

        set(&database, boats.id, ANN, Rights::Banned).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::ShutOut);

        set(&database, boats.id, ANN, Rights::Operator).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::Operator);
        assert_eq!(with(&database, boats.id, Rights::Operator), Ok(vec![ANN]));

        remove(&database, boats.id, ANN).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::Speaker);
    }

    #[test]
    fn mutes_and_bans_end() {
        let database = database();
        let boats = boats(&database, Access::Open);

        restrict(&database, boats.id, ANN, Restriction::Mute, "loud", None).unwrap();
        let muted = Standing::Listener("loud".to_string());
        assert_eq!(of_ann(&database, &boats), muted);

        set_mute_end(&database, boats.id, ANN, NOW + 1).unwrap();
        assert_eq!(of_ann(&database, &boats), muted);

        let mutes = restricted(&database, boats.id, Restriction::Mute, NOW);
        assert_eq!(mutes, Ok(vec![ANN]));

        set_mute_end(&database, boats.id, ANN, NOW).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::Speaker);

        let end = Some(NOW + 60);
        restrict(&database, boats.id, ANN, Restriction::Ban, "", end).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::ShutOut);

        unrestrict(&database, boats.id, ANN, Restriction::Ban).unwrap();
        assert_eq!(of_ann(&database, &boats), Standing::Speaker);
    }

    #[test]
    fn a_channel_can_not_have_too_many() {
        let database = database();
        let boats = boats(&database, Access::Open);

        for id in 0..MOST_SAVED {
            assert!(set(&database, boats.id, id, Rights::Member).unwrap());
        }

        assert!(!set(&database, boats.id, MOST_SAVED, Rights::Member).unwrap());
        assert!(set(&database, boats.id, 1, Rights::Banned).unwrap());
    }
}
