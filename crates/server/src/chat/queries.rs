//! What the client asks about channels, such as their names and who owns them, and the changes it
//! asks for.

use std::collections::BTreeSet;

use quick_xml::escape::unescape;

use super::connection::channel_name;
use super::management::{self, logged};
use super::player_channels::rights::{self, Restriction, Rights, Standing};
use super::player_channels::{self, PlayerChannel};
use super::reader::Element;
use super::{Member, private, stanzas};
use crate::client::Server;
use crate::clock::unix_seconds;

/// Comes before the name of a channel that the client looks for.
const BY_NAME: &str = "byname/";

/// None if the server has no answer to it. `joined` has the channels the player joined on this
/// connection.
pub fn answer(
    stanza: &Element,
    joined: &BTreeSet<String>,
    member: &Member,
    server: &Server,
) -> Option<String> {
    if stanza.attribute("type") == "set" {
        return change(stanza, member, server);
    }

    let query = stanza.child("query")?;
    let request_id = stanza.attribute("id");
    let channel = channel_name(stanza.attribute("to"));

    match (query.attribute("xmlns"), channel) {
        (stanzas::DISCO_INFO, Some(channel)) => {
            let count = occupants(channel, member.character_id, server)?;
            Some(stanzas::occupants(channel, request_id, count))
        }
        (stanzas::DISCO_INFO, None) => {
            let id = player_channels::id(query.attribute("node"))?;
            let found = logged(player_channels::find(&server.lock_database(), id))??;
            Some(stanzas::channel_name(request_id, &found.name))
        }
        (stanzas::DISCO_ITEMS, None) => {
            let channels = list(query.attribute("node"), joined, member, server)?;
            Some(stanzas::channels(request_id, &channels))
        }
        (stanzas::MUC_ADMIN, Some(channel)) => {
            let item = query.child("item")?;
            let ids = with_rights(channel, item, member, server).unwrap_or_default();
            Some(stanzas::players(channel, request_id, &ids))
        }
        (stanzas::MUC_OWNER, Some(channel)) => {
            // Without an answer the client only lets the player change the message
            match management::find(&server.lock_database(), channel, member) {
                Some((channel, Standing::Owner)) => Some(stanzas::settings(&channel, request_id)),
                _ => Some(stanzas::refused(request_id)),
            }
        }
        (stanzas::RESTRICTED, None) => {
            let channel = channel_name(query.attribute("room"))?;
            let kind = management::restriction(query.attribute("category"))?;
            let ids = restricted(channel, kind, member, server).unwrap_or_default();
            Some(stanzas::players(channel, request_id, &ids))
        }
        _ => None,
    }
}

/// Makes a change the client asks for. None if the server doesn't know that kind of change.
fn change(stanza: &Element, member: &Member, server: &Server) -> Option<String> {
    let query = stanza.child("query")?;
    let request_id = stanza.attribute("id");
    let channel = channel_name(stanza.attribute("to"));

    let changed = match (query.attribute("xmlns"), channel) {
        (stanzas::MUC_ADMIN, Some(channel)) => {
            let item = query.child("item")?;

            if item.attribute("role").is_empty() {
                management::set_rights(channel, item, member, server)
            } else {
                management::set_role(channel, item, member, server)
            }
        }
        (stanzas::MUC_OWNER, Some(channel)) if query.child("destroy").is_some() => {
            management::delete(channel, member, server)
        }
        (stanzas::MUC_OWNER, Some(channel)) => {
            management::configure(channel, query.child("x")?, member, server)
        }
        (stanzas::RESTRICTION, None) => management::set_restriction(query, member, server),
        _ => return None,
    };

    let name = &member.name;

    if changed {
        println!("Chat: {name} changed a channel");
        return Some(stanzas::done(request_id));
    }

    println!("Chat: a change {name} asked for in a channel was refused");
    Some(stanzas::refused(request_id))
}

fn occupants(channel: &str, character_id: i64, server: &Server) -> Option<usize> {
    if !private::is_private(channel) && player_channels::id(channel).is_none() {
        return None;
    }

    server.chat.rooms.occupants(channel, character_id)
}

/// The channels the character owns or is in, or the one with a name, and whether the character owns
/// them. The client adds the others it joined before, with the names they had then.
fn list(
    node: &str,
    joined: &BTreeSet<String>,
    member: &Member,
    server: &Server,
) -> Option<Vec<(PlayerChannel, bool)>> {
    let database = server.lock_database();

    let find = |channel: &str| {
        let (found, standing) = management::find(&database, channel, member)?;
        Some((found, standing == Standing::Owner))
    };

    if node == "forme" {
        let owned = logged(player_channels::owned_by(&database, member.character_id))?;
        let mut channels: Vec<_> = owned.into_iter().map(|it| (it, true)).collect();

        let others = joined
            .iter()
            .filter(|it| {
                server
                    .chat
                    .rooms
                    .occupants(it, member.character_id)
                    .is_some()
            })
            .filter_map(|it| find(it))
            .filter(|(_, is_owner)| !is_owner);

        channels.extend(others);
        return Some(channels);
    }

    // The client escapes the name twice
    let name = unescape(node.strip_prefix(BY_NAME)?).ok()?;

    let Some(found) = logged(player_channels::find_by_name(&database, name.trim()))? else {
        return Some(Vec::new());
    };

    Some(vec![find(&player_channels::channel(found.id))?])
}

/// The characters and corporations with the rights or the role the item has. Only operators can
/// see who the members are, and who's muted or banned.
fn with_rights(
    channel: &str,
    item: &Element,
    member: &Member,
    server: &Server,
) -> Option<Vec<i64>> {
    let database = server.lock_database();
    let (channel, standing) = management::find(&database, channel, member)?;
    let with = |kind| logged(rights::with(&database, channel.id, kind));

    let owners = || {
        let mut owners = vec![channel.owner_id];
        owners.extend(
            with(Rights::Owner)?
                .iter()
                .filter(|it| **it != channel.owner_id),
        );
        Some(owners)
    };

    match (item.attribute("affiliation"), item.attribute("role")) {
        ("owner", _) => owners(),
        ("admin", _) => with(Rights::Operator),
        ("member", _) if standing.is_operator() => with(Rights::Member),
        ("outcast", _) if standing.is_operator() => with(Rights::Banned),
        (_, "moderator") => Some([owners()?, with(Rights::Operator)?].concat()),
        (_, "visitor") if standing.is_operator() => logged(rights::restricted(
            &database,
            channel.id,
            Restriction::Mute,
            unix_seconds(),
        )),
        _ => None,
    }
}

fn restricted(
    channel: &str,
    kind: Restriction,
    member: &Member,
    server: &Server,
) -> Option<Vec<i64>> {
    let database = server.lock_database();
    let (channel, standing) = management::find(&database, channel, member)?;

    if !standing.is_operator() {
        return None;
    }

    let now = unix_seconds();
    logged(rights::restricted(&database, channel.id, kind, now))
}
