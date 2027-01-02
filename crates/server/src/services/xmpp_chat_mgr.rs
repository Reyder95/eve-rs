//! The `XmppChatMgr` and `chatAuthenticationService` services: where the chat server is, how to sign
//! in to it, and which channels to join.

use wire::PyValue;

use crate::chat;
use crate::client::Server;
use crate::packet::Call;
use crate::services::values::text;
use crate::services::{Answer, Caller};

/// Like the pictures, chat only works on this computer until players can join from others.
const ADDRESS: &str = "127.0.0.1";

pub fn call(call: &Call, caller: &Caller, server: &Server) -> Answer {
    match call.method.as_str() {
        "Hostname" => Answer::Result(text(chat::DOMAIN)),
        "GetDeprecatedPrefsFallback" => Answer::Result(text(ADDRESS)),
        "ResyncSystemChannelAccess" => channels(caller, server),
        "GetAuthenticationToken" => create_code(caller, server),
        _ => Answer::Unhandled,
    }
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
    use crate::services::tests::{answer_in_game, call_to, caller, server};

    #[test]
    fn the_client_is_sent_to_this_server() {
        assert_eq!(answer_in_game("XmppChatMgr", "Hostname"), "b\"eve-rs\"");

        let address = answer_in_game("XmppChatMgr", "GetDeprecatedPrefsFallback");
        assert_eq!(address, "b\"127.0.0.1\"");

        let channels = answer_in_game("XmppChatMgr", "ResyncSystemChannelAccess");
        assert_eq!(channels, "[b\"local_200\", b\"corp_5\"]");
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
