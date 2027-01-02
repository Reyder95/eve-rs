//! What the client asks about channels: their names, who's in them and who owns them.

use quick_xml::escape::unescape;
use rusqlite::Connection;

use super::connection::channel_name;
use super::player_channels::{self, PlayerChannel};
use super::reader::Element;
use super::{private, stanzas};
use crate::client::Server;

/// Comes before the name of a channel that the client looks for.
const BY_NAME: &str = "byname/";

/// None if the server has no answer to it.
pub fn answer(stanza: &Element, character_id: i64, server: &Server) -> Option<String> {
    let query = stanza.child("query")?;
    let request_id = stanza.attribute("id");
    let channel = channel_name(stanza.attribute("to"));
    let asks = stanza.attribute("type") == "get";

    match (query.attribute("xmlns"), channel) {
        (stanzas::DISCO_INFO, Some(channel)) => {
            let count = occupants(channel, character_id, server)?;
            Some(stanzas::occupants(channel, request_id, count))
        }
        (stanzas::DISCO_INFO, None) => {
            let id = player_channels::id(query.attribute("node"))?;
            let found = find(&server.lock_database(), id)?;
            Some(stanzas::channel_name(request_id, &found.name))
        }
        (stanzas::DISCO_ITEMS, None) => {
            let channels = list(query.attribute("node"), character_id, server)?;
            Some(stanzas::channels(request_id, &channels, character_id))
        }
        (stanzas::MUC_ADMIN, Some(channel)) if asks => {
            let owner_id = owner(channel, query, server);
            Some(stanzas::players(channel, request_id, owner_id))
        }
        (stanzas::MUC_OWNER, Some(channel)) if query.child("destroy").is_some() => {
            let deleted = delete(channel, character_id, server);
            deleted.then(|| stanzas::done(request_id))
        }
        _ => None,
    }
}

fn occupants(channel: &str, character_id: i64, server: &Server) -> Option<usize> {
    if !private::is_private(channel) && player_channels::id(channel).is_none() {
        return None;
    }

    server.chat.rooms.occupants(channel, character_id)
}

/// The channels the character owns, or the one with a name. The client remembers the others that
/// it joined.
fn list(node: &str, character_id: i64, server: &Server) -> Option<Vec<PlayerChannel>> {
    let database = server.lock_database();

    if node == "forme" {
        return logged(player_channels::owned_by(&database, character_id));
    }

    // The client escapes the name twice
    let name = unescape(node.strip_prefix(BY_NAME)?).ok()?;
    let found = logged(player_channels::find_by_name(&database, name.trim()))?;

    Some(found.into_iter().collect())
}

/// The owner, if that's who the client asks for. Nobody else has special rights in a channel yet.
fn owner(channel: &str, query: &Element, server: &Server) -> Option<i64> {
    if query.child("item")?.attribute("affiliation") != "owner" {
        return None;
    }

    let id = player_channels::id(channel)?;
    Some(find(&server.lock_database(), id)?.owner_id)
}

/// Gives false if the character doesn't own such a channel.
fn delete(channel: &str, character_id: i64, server: &Server) -> bool {
    let Some(id) = player_channels::id(channel) else {
        return false;
    };

    // Locked until everyone is out, so nobody joins in between
    let database = server.lock_database();
    let deleted = logged(player_channels::delete(&database, id, character_id));

    if deleted != Some(true) {
        return false;
    }

    server.chat.rooms.remove(channel);
    println!("Chat: {character_id} deleted {channel}");
    true
}

fn find(database: &Connection, id: i64) -> Option<PlayerChannel> {
    logged(player_channels::find(database, id))?
}

fn logged<T>(result: rusqlite::Result<T>) -> Option<T> {
    result
        .inspect_err(|error| println!("Chat: couldn't use the saved channels: {error}"))
        .ok()
}
