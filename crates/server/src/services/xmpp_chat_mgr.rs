//! The `XmppChatMgr` and `chatAuthenticationService` services: where the chat server is, how to sign
//! in to it, and which channels to join.

use wire::PyValue;

use crate::accounts;
use crate::chat::player_channels::{Created, MOST_OWNED};
use crate::chat::{self, player_channels};
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::{integer_at, text, text_at};
use crate::services::{Answer, Caller};

/// Like the pictures, chat only works on this computer until players can join from others.
const ADDRESS: &str = "127.0.0.1";

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "Hostname" => Answer::Result(text(chat::DOMAIN)),
        "GetDeprecatedPrefsFallback" => Answer::Result(text(ADDRESS)),
        "ResyncSystemChannelAccess" => channels(caller, server),
        "GetAuthenticationToken" => create_code(caller, server),
        "CreatePrivateChannel" => open_private(call, caller, server),
        "AddCharacterToChannel" => invite(call, caller, server),
        "CreatePlayerOwnedChannel" => create_channel(call, caller, server),
        "GrantChannelOwnership" => grant_ownership(call, caller, server),
        _ => Answer::Unhandled,
    }
}

/// Creates a channel for the player: (name). Gives what the client calls it, and the client joins
/// it then.
fn create_channel(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(name)) = (&caller.character, text_at(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    let name = name.trim();

    if !player_channels::is_valid_name(name) {
        return Answer::Refused("This name can't be used for a channel.".to_string());
    }

    match player_channels::create(&server.lock_database(), character.id, name) {
        Ok(Created::Channel(id)) => Answer::Result(text(&player_channels::channel(id))),
        Ok(Created::NameTaken) => {
            Answer::Refused("A channel with this name already exists.".to_string())
        }
        Ok(Created::TooMany) => Answer::Refused(format!(
            "You own {MOST_OWNED} channels, which is the most allowed. Delete one to create another."
        )),
        Err(error) => {
            println!("Couldn't save a channel of {}: {error}", character.id);
            Answer::Refused("The channel couldn't be created.".to_string())
        }
    }
}

/// Opens a conversation: (character). Gives the name of its channel.
fn open_private(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(other)) = (&caller.character, integer_at(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    if !server.chat.is_online(other) {
        return Answer::Refused("This player is offline or can't be reached.".to_string());
    }

    match server.chat.open_private(character.id, other) {
        Ok(Some(channel)) => Answer::Result(text(&channel)),
        Ok(None) => {
            let reason = "You have too many conversations open. Close one to start another.";
            Answer::Refused(reason.to_string())
        }
        Err(error) => {
            println!("Couldn't open a chat for {}: {error}", character.id);
            Answer::Refused("The conversation couldn't be opened.".to_string())
        }
    }
}

/// Invites a player to an open channel: (channel, character, reason). Only the client of a GM does
/// it here. Others do it on the chat connection.
fn invite(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let channel = text_at(&call.args, 0);

    let (Some(character), Some(channel), Some(other)) =
        (&caller.character, channel, integer_at(&call.args, 1))
    else {
        return Answer::Unhandled;
    };

    chat::invite(&channel, character.id, other, server);
    Answer::Result(PyValue::PyNone)
}

/// Lets a GM into any player's channel, as an owner of it: (channel). The client of a GM asks for
/// it when the channel doesn't let them in, and then tries again.
fn grant_ownership(call: &Call, caller: &Caller, server: &Server) -> Answer {
    let (Some(character), Some(channel)) = (&caller.character, text_at(&call.args, 0)) else {
        return Answer::Unhandled;
    };

    let is_gm = accounts::is_gm(&server.lock_database(), character.id);

    let is_gm = is_gm.unwrap_or_else(|error| {
        println!("Couldn't check if {} is a GM: {error}", character.id);
        false
    });

    if !is_gm || !chat::grant_ownership(&channel, character.id, server) {
        return Answer::Refused("You can't become an owner of this channel.".to_string());
    }

    Answer::Result(PyValue::PyNone)
}

/// The client asks again every 5 seconds until it gets at least one.
fn channels(caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    let channels = chat::channels(character, &server.game_data);
    let names = channels.iter().map(|name| text(name)).collect();

    Answer::Result(PyValue::PyList(names))
}

fn create_code(caller: &Caller, server: &Server) -> Answer {
    let Some(character) = &caller.character else {
        return Answer::Unhandled;
    };

    match server.chat.create_code(character.id) {
        Ok(code) => Answer::Result(text(&code)),
        Err(error) => {
            println!("Couldn't make a chat code for {}: {error}", character.id);
            Answer::Result(PyValue::PyNone)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{
        ACCOUNT_ID, answer_in_game, bob_in_game, call_to, caller, create_character, server,
    };

    #[test]
    fn the_client_is_sent_to_this_server() {
        assert_eq!(answer_in_game("XmppChatMgr", "Hostname"), "b\"eve-rs\"");

        let address = answer_in_game("XmppChatMgr", "GetDeprecatedPrefsFallback");
        assert_eq!(address, "b\"127.0.0.1\"");

        let channels = answer_in_game("XmppChatMgr", "ResyncSystemChannelAccess");
        assert_eq!(channels, "[b\"local_200\", b\"corp_5\"]");
    }

    #[test]
    fn conversations_need_someone_who_is_online() {
        let (server, caller) = bob_in_game();

        let open = Call {
            args: PyValue::PyTuple(vec![PyValue::PyInteger(99)]),
            ..call_to("XmppChatMgr", "CreatePrivateChannel")
        };

        assert!(matches!(call(&open, &caller, &server), Answer::Refused(_)));

        let without_one = call_to("XmppChatMgr", "CreatePrivateChannel");
        assert_eq!(call(&without_one, &caller, &server), Answer::Unhandled);
    }

    #[test]
    fn channels_need_a_name_of_their_own() {
        let (server, caller) = bob_in_game();

        let create = |name: &str| {
            let create = Call {
                args: PyValue::PyTuple(vec![text(name)]),
                ..call_to("XmppChatMgr", "CreatePlayerOwnedChannel")
            };

            call(&create, &caller, &server)
        };

        assert_eq!(create(" Boats "), Answer::Result(text("player_1")));
        assert!(matches!(create("boats"), Answer::Refused(_)));
        assert!(matches!(create(" "), Answer::Refused(_)));
    }

    #[test]
    fn only_a_gm_gets_into_any_channel() {
        let (server, caller) = bob_in_game();
        let ann = create_character(&server.lock_database(), ACCOUNT_ID, "Ann");
        player_channels::create(&server.lock_database(), ann, "Boats").unwrap();

        let grant = |channel: &str| {
            let grant = Call {
                args: PyValue::PyTuple(vec![text(channel)]),
                ..call_to("XmppChatMgr", "GrantChannelOwnership")
            };

            call(&grant, &caller, &server)
        };

        let owned_by_bob = || {
            let bob = caller.character.as_ref().unwrap().id;
            player_channels::owned_by(&server.lock_database(), bob).unwrap()
        };

        assert!(matches!(grant("player_1"), Answer::Refused(_)));
        assert!(owned_by_bob().is_empty());

        accounts::set_gm(&server.lock_database(), ACCOUNT_ID, true).unwrap();
        assert_eq!(grant("player_1"), Answer::Result(PyValue::PyNone));
        assert_eq!(owned_by_bob().len(), 1);

        assert!(matches!(grant("player_2"), Answer::Refused(_)));
        assert!(matches!(grant("corp_5"), Answer::Refused(_)));
    }

    #[test]
    fn only_a_character_gets_a_code() {
        let service = "chatAuthenticationService";
        let code = answer_in_game(service, "GetAuthenticationToken");
        assert_eq!(code.len(), "b\"\"".len() + 32);

        let without_character = call(
            &call_to(service, "GetAuthenticationToken"),
            &caller(),
            &server(),
        );

        assert_eq!(without_character, Answer::Unhandled);
    }
}
