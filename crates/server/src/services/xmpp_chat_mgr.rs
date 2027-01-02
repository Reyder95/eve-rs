//! The `XmppChatMgr` and `chatAuthenticationService` services: where the chat server is, how to sign
//! in to it, and which channels to join.

use wire::PyValue;

use crate::chat;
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
        _ => Answer::Unhandled,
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

    server.chat.invite(&channel, character.id, other);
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
    use crate::services::tests::{answer_in_game, bob_in_game, call_to, caller, server};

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
