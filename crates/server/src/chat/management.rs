//! Changing a player's channel: its settings, its message, and what others can do in it.
//!
//! The functions give false if the player isn't allowed to make the change. The database stays
//! locked until everyone in the channel has been told, so nobody joins in between.

use rusqlite::Connection;

use super::connection::{channel_name, character_in};
use super::player_channels::rights::{self, Restriction, Rights, Standing};
use super::player_channels::{self, Access, PlayerChannel, password};
use super::reader::Element;
use super::{Member, stanzas};
use crate::characters::saved;
use crate::client::Server;
use crate::clock::unix_seconds;
use crate::presence::Event;

/// In characters, which is as many as the client's field takes.
const LONGEST_MESSAGE: usize = 4_000;
const LONGEST_REASON: usize = 200;

/// The channel, and what the player can do in it. None if it isn't a player's channel, or doesn't
/// exist.
pub fn find(
    database: &Connection,
    name: &str,
    member: &Member,
) -> Option<(PlayerChannel, Standing)> {
    let id = player_channels::id(name)?;
    let channel = logged(player_channels::find(database, id))??;
    let standing = standing_of(database, &channel, member)?;

    Some((channel, standing))
}

pub fn configure(name: &str, form: &Element, member: &Member, server: &Server) -> bool {
    let value = |key| {
        let field = form.children.iter().find(|it| it.attribute("var") == key)?;
        Some(field.child("value")?.text.as_str())
    };

    // Made before the database is locked, since it takes a while
    let new_password = match value(stanzas::PASSWORD) {
        None | Some("") => None,
        Some(secret) if !password::is_valid(secret) => return false,
        Some(secret) => match password::hash(secret) {
            Ok(hash) => Some(hash),
            Err(error) => {
                println!("Chat: couldn't make a password for {name}: {error}");
                return false;
            }
        },
    };

    let database = server.lock_database();

    let Some((mut channel, Standing::Owner)) = find(&database, name, member) else {
        return false;
    };

    let old_name = channel.name.clone();

    if let Some(new_name) = value(stanzas::ROOM_NAME) {
        let new_name = new_name.trim();

        if !can_be_named(&database, &channel, new_name) {
            return false;
        }

        channel.name = new_name.to_string();
    }

    if value(stanzas::HAS_PASSWORD) == Some("0") {
        channel.password = None;
    } else if new_password.is_some() {
        channel.password = new_password;
    }

    channel.access = match (value(stanzas::MEMBERS_ONLY), value(stanzas::MEMBERS_SPEAK)) {
        (None, _) => channel.access,
        (Some("1"), _) => Access::MembersOnly,
        (Some(_), Some("0")) => Access::Moderated,
        (Some(_), _) => Access::Open,
    };

    if logged(player_channels::save(&database, &channel)).is_none() {
        return false;
    }

    let changed = stanzas::settings_changed(name);
    server.chat.rooms.send_all(name, changed);
    update_players(&database, &channel, server, |_| true);

    if channel.name != old_name {
        let members = server.chat.rooms.members(name);
        let ids: Vec<i64> = members.iter().map(|it| it.character_id).collect();
        server.presence.tell(&ids, &Event::ChannelRenamed);
    }

    true
}

/// Changes the message of the day.
pub fn set_message(name: &str, text: &str, member: &Member, server: &Server) -> bool {
    let database = server.lock_database();

    let Some((mut channel, standing)) = find(&database, name, member) else {
        return false;
    };

    if !standing.is_operator() {
        return false;
    }

    channel.message = text.chars().take(LONGEST_MESSAGE).collect();

    if logged(player_channels::save(&database, &channel)).is_none() {
        return false;
    }

    let message = stanzas::message_of_the_day(name, &channel.message);
    server.chat.rooms.send_all(name, message);
    true
}

pub fn delete(name: &str, member: &Member, server: &Server) -> bool {
    let database = server.lock_database();

    let Some((channel, Standing::Owner)) = find(&database, name, member) else {
        return false;
    };

    if logged(player_channels::delete(&database, channel.id)).is_none() {
        return false;
    }

    let others: Vec<i64> = server
        .chat
        .rooms
        .members(name)
        .iter()
        .map(|it| it.character_id)
        .filter(|id| *id != member.character_id)
        .collect();

    server.chat.rooms.remove(name);
    tell(
        &others,
        format!("The channel {} was deleted.", channel.name),
        server,
    );
    true
}

/// Gives a character or a corporation the rights the item has, or takes them away.
pub fn set_rights(name: &str, item: &Element, member: &Member, server: &Server) -> bool {
    let Some(subject_id) = character_in(item.attribute("jid")) else {
        return false;
    };

    let new_rights = match item.attribute("affiliation") {
        "owner" => Some(Rights::Owner),
        "admin" => Some(Rights::Operator),
        "member" => Some(Rights::Member),
        "outcast" => Some(Rights::Banned),
        "none" => None,
        _ => return false,
    };

    let database = server.lock_database();

    let Some((channel, standing)) = find(&database, name, member) else {
        return false;
    };

    let only_by_owners = matches!(new_rights, Some(Rights::Owner | Rights::Operator));

    if only_by_owners && standing != Standing::Owner {
        return false;
    }

    if !can_manage(&database, &channel, &standing, subject_id, server) {
        return false;
    }

    let saved = match new_rights {
        Some(new_rights) => rights::set(&database, channel.id, subject_id, new_rights),
        None => rights::remove(&database, channel.id, subject_id).map(|()| true),
    };

    update_players(&database, &channel, server, |it| {
        it.character_id == subject_id || it.corporation_id == subject_id
    });

    logged(saved) == Some(true)
}

/// Mutes a player, or lets them speak again. The client says for how long in a second request.
pub fn set_role(name: &str, item: &Element, member: &Member, server: &Server) -> bool {
    let Ok(character_id) = item.attribute("nick").parse() else {
        return false;
    };

    let database = server.lock_database();

    let Some((channel, standing)) = find(&database, name, member) else {
        return false;
    };

    if !can_manage(&database, &channel, &standing, character_id, server) {
        return false;
    }

    let saved = match item.attribute("role") {
        "visitor" => {
            let reason = item.child("reason").map_or("", |it| it.text.as_str());
            let reason: String = reason.chars().take(LONGEST_REASON).collect();

            restrict(
                &database,
                channel.id,
                character_id,
                Restriction::Mute,
                &reason,
                None,
            )
        }
        "participant" => rights::unrestrict(&database, channel.id, character_id, Restriction::Mute)
            .map(|()| true),
        _ => return false,
    };

    update_player(&database, &channel, character_id, server);
    logged(saved) == Some(true)
}

/// Sets how long a mute or a ban lasts, or ends it. A ban without an end is saved with the rights
/// instead.
pub fn set_restriction(query: &Element, member: &Member, server: &Server) -> bool {
    let name = channel_name(query.attribute("room"));

    let (Some(name), Some(character_id)) = (name, character_in(query.attribute("jid"))) else {
        return false;
    };

    let Some(kind) = restriction(query.attribute("category")) else {
        return false;
    };

    let database = server.lock_database();

    let Some((channel, standing)) = find(&database, name, member) else {
        return false;
    };

    if !can_manage(&database, &channel, &standing, character_id, server) {
        return false;
    }

    let duration: Option<i64> = query.attribute("duration").parse().ok();

    let ends_at = duration
        .filter(|seconds| *seconds > 0)
        .map(|seconds| unix_seconds().saturating_add(seconds));

    let saved = match (query.attribute("action"), kind, ends_at) {
        ("delete", _, _) => {
            rights::unrestrict(&database, channel.id, character_id, kind).map(|()| true)
        }
        ("set", _, None) => Ok(true),
        ("set", Restriction::Mute, Some(ends_at)) => {
            rights::set_mute_end(&database, channel.id, character_id, ends_at).map(|()| true)
        }
        ("set", Restriction::Ban, Some(_)) => {
            restrict(&database, channel.id, character_id, kind, "", ends_at)
        }
        _ => return false,
    };

    update_player(&database, &channel, character_id, server);
    logged(saved) == Some(true)
}

pub fn restriction(category: &str) -> Option<Restriction> {
    match category {
        "mute" => Some(Restriction::Mute),
        "ban" => Some(Restriction::Ban),
        _ => None,
    }
}

/// Checks again what the player can do. A mute ends by itself, and nothing else notices that.
pub fn recheck(name: &str, member: &Member, server: &Server) {
    let database = server.lock_database();

    if let Some((channel, _)) = find(&database, name, member) {
        update_player(&database, &channel, member.character_id, server);
    }
}

/// Invites a player to a channel. Someone who's invited by an operator can join even if the
/// channel is only for members.
pub fn invite(name: &str, from: i64, to: i64, server: &Server) {
    if player_channels::id(name).is_some() && !let_in(name, from, to, server) {
        tell(
            &[from],
            "This player can't join the channel.".to_string(),
            server,
        );
        return;
    }

    let key = invite_key(name, to, server);
    server.chat.invite(name, from, to, key.as_deref());
}

/// What the invited player joins with, if the channel has a password.
fn invite_key(name: &str, character_id: i64, server: &Server) -> Option<String> {
    let id = player_channels::id(name)?;
    let channel = logged(player_channels::find(&server.lock_database(), id))??;

    Some(password::invite_key(&channel.password?, character_id))
}

/// Makes a GM an owner of the channel. The client of a GM asks for it when it can't join.
pub fn grant_ownership(name: &str, character_id: i64, server: &Server) -> bool {
    let database = server.lock_database();

    let Some(id) = player_channels::id(name) else {
        return false;
    };

    let Some(Some(channel)) = logged(player_channels::find(&database, id)) else {
        return false;
    };

    let saved = rights::set(&database, id, character_id, Rights::Owner);
    update_player(&database, &channel, character_id, server);
    logged(saved) == Some(true)
}

/// Shows the players a text on their screens.
pub fn tell(character_ids: &[i64], text: String, server: &Server) {
    server.presence.tell(character_ids, &Event::Message(text));
}

pub fn logged<T>(result: rusqlite::Result<T>) -> Option<T> {
    result
        .inspect_err(|error| println!("Chat: couldn't use the saved channels: {error}"))
        .ok()
}

/// Whether the invited player can join. Adds them to the members if they only can't join because
/// they aren't one.
fn let_in(name: &str, from: i64, to: i64, server: &Server) -> bool {
    let database = server.lock_database();

    let member = |id| {
        let character = logged(saved::find(&database, id))??;
        Some(Member::new(&character, false))
    };

    let (Some(from), Some(to)) = (member(from), member(to)) else {
        return false;
    };

    let Some((channel, standing)) = find(&database, name, &from) else {
        return false;
    };

    let invited = standing_of(&database, &channel, &to);

    if invited != Some(Standing::ShutOut) {
        return invited.is_some();
    }

    let has_rights = logged(rights::find(&database, channel.id, to.character_id));

    if channel.access != Access::MembersOnly || !standing.is_operator() || has_rights != Some(None)
    {
        return false;
    }

    logged(rights::set(
        &database,
        channel.id,
        to.character_id,
        Rights::Member,
    ));

    let invited = standing_of(&database, &channel, &to);
    invited.is_some_and(|it| it != Standing::ShutOut)
}

fn can_be_named(database: &Connection, channel: &PlayerChannel, name: &str) -> bool {
    if !player_channels::is_valid_name(name) {
        return false;
    }

    match logged(player_channels::find_by_name(database, name)) {
        Some(Some(named)) => named.id == channel.id,
        Some(None) => true,
        None => false,
    }
}

/// Whether someone with this standing can change what the character or corporation can do.
/// Operators can't change it for owners and other operators, and nobody can for the one who
/// created the channel.
fn can_manage(
    database: &Connection,
    channel: &PlayerChannel,
    standing: &Standing,
    subject_id: i64,
    server: &Server,
) -> bool {
    if !standing.is_operator() || subject_id == channel.owner_id {
        return false;
    }

    // A corporation is looked up as if it were a character of its own
    let corporation_id = if server.game_data.corporations.contains_key(&subject_id) {
        subject_id
    } else {
        match logged(saved::find(database, subject_id)) {
            Some(Some(character)) => character.corporation_id,
            _ => return false,
        }
    };

    let now = unix_seconds();
    let of_subject = rights::standing(database, channel, subject_id, corporation_id, now);

    match logged(of_subject) {
        Some(of_subject) => *standing == Standing::Owner || !of_subject.is_operator(),
        None => false,
    }
}

/// Saves a mute or a ban, and removes the ones that ended.
fn restrict(
    database: &Connection,
    channel_id: i64,
    character_id: i64,
    kind: Restriction,
    reason: &str,
    ends_at: Option<i64>,
) -> rusqlite::Result<bool> {
    rights::remove_ended(database, channel_id, unix_seconds())?;
    rights::restrict(database, channel_id, character_id, kind, reason, ends_at)
}

fn standing_of(
    database: &Connection,
    channel: &PlayerChannel,
    member: &Member,
) -> Option<Standing> {
    logged(rights::standing(
        database,
        channel,
        member.character_id,
        member.corporation_id,
        unix_seconds(),
    ))
}

fn update_player(
    database: &Connection,
    channel: &PlayerChannel,
    character_id: i64,
    server: &Server,
) {
    update_players(database, channel, server, |it| {
        it.character_id == character_id
    });
}

/// Tells everyone in the channel what these players can do now, and removes the ones who can't be
/// in it anymore.
fn update_players(
    database: &Connection,
    channel: &PlayerChannel,
    server: &Server,
    is_affected: impl Fn(&Member) -> bool,
) {
    let name = player_channels::channel(channel.id);
    let rooms = &server.chat.rooms;

    for member in rooms.members(&name) {
        if !is_affected(&member) {
            continue;
        }

        match standing_of(database, channel, &member) {
            Some(Standing::ShutOut) => {
                let text = format!("You were removed from the channel {}.", channel.name);

                rooms.remove_player(&name, member.character_id);
                tell(&[member.character_id], text, server);
            }
            Some(standing) => rooms.set_standing(&name, member.character_id, standing),
            None => {}
        }
    }
}
