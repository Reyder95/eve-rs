//! The messages sent to chat clients.
//!
//! Nothing goes between two messages, not even a space: the client stops reading when it gets text
//! outside of one.

use quick_xml::escape::escape;
use serde_json::{Value, json};

use super::Member;
use super::player_channels::rights::Standing;
use super::player_channels::{self, Access, PlayerChannel};
use crate::handshake::GM_ROLES;

/// The name of the chat server. It's only used in the addresses of players and channels, and doesn't
/// have to exist.
pub const DOMAIN: &str = "eve-rs";

/// The longest chat line, in characters. The client cuts longer ones.
const LONGEST_TEXT: usize = 2048;

const SASL: &str = "urn:ietf:params:xml:ns:xmpp-sasl";
const MUC_USER: &str = "http://jabber.org/protocol/muc#user";
pub const DISCO_INFO: &str = "http://jabber.org/protocol/disco#info";
pub const DISCO_ITEMS: &str = "http://jabber.org/protocol/disco#items";
pub const MUC_ADMIN: &str = "http://jabber.org/protocol/muc#admin";
pub const MUC_OWNER: &str = "http://jabber.org/protocol/muc#owner";
pub const RESTRICTION: &str = "urn:xmpp:expiring_record";
pub const RESTRICTED: &str = "urn:xmpp:expiring_record#search";

/// The fields of a channel's settings. A channel where members can't speak by default is moderated.
pub const ROOM_NAME: &str = "muc#roomconfig_roomname";
pub const HAS_PASSWORD: &str = "muc#roomconfig_passwordprotectedroom";
pub const PASSWORD: &str = "muc#roomconfig_roomsecret";
pub const MEMBERS_ONLY: &str = "muc#roomconfig_membersonly";
pub const MEMBERS_SPEAK: &str = "members_by_default";

/// The answer to a client that opens the document, with what it can do next.
pub fn opening(signed_in: bool) -> String {
    let features = if signed_in {
        "<bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'/>\
            <session xmlns='urn:ietf:params:xml:ns:xmpp-session'/>"
            .to_string()
    } else {
        format!("<mechanisms xmlns='{SASL}'><mechanism>PLAIN</mechanism></mechanisms>")
    };

    format!(
        "<?xml version='1.0'?><stream:stream from='{DOMAIN}' id='{DOMAIN}' version='1.0' \
        xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>\
        <stream:features>{features}</stream:features>"
    )
}

pub fn signed_in() -> String {
    format!("<success xmlns='{SASL}'/>")
}

pub fn not_signed_in() -> String {
    format!("<failure xmlns='{SASL}'><not-authorized/></failure>")
}

/// The player's own address, which the client asks for after signing in.
pub fn bound(request_id: &str, character_id: i64) -> String {
    let id = safe(request_id);
    let address = player(character_id);

    format!(
        "<iq type='result' id='{id}'><bind xmlns='urn:ietf:params:xml:ns:xmpp-bind'>\
        <jid>{address}</jid></bind></iq>"
    )
}

pub fn done(request_id: &str) -> String {
    let id = safe(request_id);
    format!("<iq type='result' id='{id}'/>")
}

/// The client waits 30 seconds for a request without an answer.
pub fn not_supported(request_id: &str) -> String {
    let id = safe(request_id);

    format!(
        "<iq type='error' id='{id}'><error code='501' type='cancel'>\
        <feature-not-implemented/></error></iq>"
    )
}

/// The player can't do that, or the channel doesn't allow it.
pub fn refused(request_id: &str) -> String {
    let id = safe(request_id);

    format!("<iq type='error' id='{id}'><error code='403' type='auth'><forbidden/></error></iq>")
}

/// The player is online. The client's login isn't finished until it gets this.
pub fn online(character_id: i64) -> String {
    let address = player(character_id);
    format!("<presence from='{address}' to='{address}'/>")
}

/// Someone joined the channel. In Local the server's admin says so, like when they leave.
pub fn arrived(channel: &str, member: &Member, standing: &Standing) -> String {
    if !channel.starts_with("local_") {
        return present(channel, member, standing);
    }

    let command = json!({
        "cmd": "join",
        "charid": member.character_id,
        "userdata": {
            "info": info(member),
            "corpid": member.corporation_id,
            "role": role(member),
            "warfactionid": 0,
            "allianceid": 0,
        },
    });

    from_admin(channel, &command)
}

/// Someone is in the channel, or what they can do in it changed.
pub fn present(channel: &str, member: &Member, standing: &Standing) -> String {
    presence(channel, member, standing, "", "")
}

/// The answer to a player who joins the channel.
pub fn joined(channel: &str, member: &Member, standing: &Standing, request_id: &str) -> String {
    let id = format!(" id='{}'", safe(request_id));
    presence(channel, member, standing, &id, "<status code='110'/>")
}

fn presence(channel: &str, member: &Member, standing: &Standing, id: &str, status: &str) -> String {
    let from = in_channel(channel, member.character_id);
    let corporation_id = member.corporation_id;
    let address = player(member.character_id);
    let info = safe(&info(member));
    let role = role(member);

    let (channel_role, reason) = match standing {
        Standing::Owner | Standing::Operator => ("moderator", String::new()),
        Standing::Listener(reason) => ("visitor", format!("<reason>{}</reason>", safe(reason))),
        Standing::Speaker | Standing::ShutOut => ("participant", String::new()),
    };

    format!(
        "<presence from='{from}'{id}>\
        <eve_user_data info='{info}' corpid='{corporation_id}' role='{role}' warfactionid='0' \
        allianceid='0'/>\
        <x xmlns='{MUC_USER}'>\
        <item affiliation='member' role='{channel_role}' jid='{address}'>{reason}</item>\
        {status}</x></presence>"
    )
}

/// The same values as an owner row, so the client doesn't have to ask for the name.
fn info(member: &Member) -> String {
    let values = json!([
        member.character_id,
        member.name,
        member.type_id,
        member.gender,
        null
    ]);

    values.to_string()
}

/// The client picks the color of a player's lines by it.
fn role(member: &Member) -> i64 {
    if member.gm { GM_ROLES } else { 0 }
}

pub fn can_not_join(channel: &str, character_id: i64, request_id: &str) -> String {
    let from = in_channel(&safe(channel), character_id);
    let id = safe(request_id);

    format!(
        "<presence from='{from}' id='{id}' type='error'><error code='403' type='auth'>\
        <forbidden/></error></presence>"
    )
}

/// The player is banned from a player's channel, or isn't a member. The client of a GM becomes an
/// owner of the channel then and tries again, which it only does for this code.
pub fn shut_out(channel: &str, character_id: i64, request_id: &str) -> String {
    let from = in_channel(&safe(channel), character_id);
    let id = safe(request_id);

    format!(
        "<presence from='{from}' id='{id}' type='error'><error code='407' type='auth'>\
        <registration-required/></error></presence>"
    )
}

/// The password is missing or wrong. The client asks the player for it and tries again.
pub fn needs_password(channel: &str, character_id: i64, request_id: &str) -> String {
    let from = in_channel(&safe(channel), character_id);
    let id = safe(request_id);

    format!(
        "<presence from='{from}' id='{id}' type='error'><error code='401' type='auth'>\
        <not-authorized/></error></presence>"
    )
}

/// The channel doesn't exist, like one that was deleted. The client closes its window without a
/// message, but keeps it in the list of channels until the player picks Forget Channel.
pub fn no_such_channel(channel: &str, character_id: i64, request_id: &str) -> String {
    let from = in_channel(&safe(channel), character_id);
    let id = safe(request_id);

    format!(
        "<presence from='{from}' id='{id}' type='error'><error code='404' type='cancel'>\
        <item-not-found/></error></presence>"
    )
}

/// Someone left the channel. In Local the client only believes it from the server's admin.
pub fn left(channel: &str, character_id: i64) -> String {
    if !channel.starts_with("local_") {
        let from = in_channel(channel, character_id);
        return format!("<presence from='{from}' type='unavailable'/>");
    }

    from_admin(channel, &json!({ "cmd": "leave", "charid": character_id }))
}

/// A command for the client, which isn't shown as a chat line.
fn from_admin(channel: &str, command: &Value) -> String {
    let command = safe(&command.to_string());

    format!(
        "<message from='{channel}@conference.{DOMAIN}/admin' type='groupchat'>\
        <body>{command}</body></message>"
    )
}

/// A chat line. The player who wrote it gets it too, with the same ID. Without that, their client
/// shows that it wasn't delivered.
pub fn line(channel: &str, character_id: i64, message_id: &str, text: &str) -> String {
    let from = in_channel(channel, character_id);
    let id = safe(message_id);
    let text: String = text.chars().take(LONGEST_TEXT).collect();
    let text = safe(&text);

    format!("<message from='{from}' type='groupchat' id='{id}'><body>{text}</body></message>")
}

pub fn can_not_speak(channel: &str, character_id: i64, message_id: &str) -> String {
    let from = in_channel(&safe(channel), character_id);
    let id = safe(message_id);

    format!(
        "<message from='{from}' type='error' id='{id}'><error code='403' type='auth'>\
        <forbidden/></error></message>"
    )
}

/// The channel's message of the day.
pub fn message_of_the_day(channel: &str, text: &str) -> String {
    let text = safe(text);

    format!(
        "<message from='{channel}@conference.{DOMAIN}/admin' type='groupchat'>\
        <subject>{text}</subject></message>"
    )
}

/// Tells the client to load the name of the channel again.
pub fn settings_changed(channel: &str) -> String {
    format!(
        "<message from='{channel}@conference.{DOMAIN}/admin' type='groupchat'>\
        <x xmlns='{MUC_USER}'><status code='104'/></x></message>"
    )
}

/// Someone invites the player to the channel. The client remembers the password, and joins with it
/// instead of asking the player.
pub fn invited(channel: &str, from: i64, password: Option<&str>) -> String {
    let from = player(from);

    let password = password.map_or(String::new(), |it| {
        format!("<password>{}</password>", safe(it))
    });

    format!(
        "<message from='{channel}@conference.{DOMAIN}'><x xmlns='{MUC_USER}'>\
        <invite from='{from}'/>{password}</x></message>"
    )
}

/// Someone doesn't accept the player's invite. The client has a text for each reason it knows.
pub fn declined(channel: &str, character_id: i64, reason: &str) -> String {
    let from = player(character_id);
    let reason = safe(reason);

    format!(
        "<message from='{channel}@conference.{DOMAIN}'><x xmlns='{MUC_USER}'>\
        <decline from='{from}'><reason>{reason}</reason></decline></x></message>"
    )
}

/// How many players are in a channel. The client asks before it opens a private conversation.
pub fn occupants(channel: &str, request_id: &str, count: usize) -> String {
    let id = safe(request_id);

    format!(
        "<iq type='result' id='{id}' from='{channel}@conference.{DOMAIN}'>\
        <query xmlns='{DISCO_INFO}'><x xmlns='jabber:x:data' type='result'>\
        <field var='muc#roominfo_occupants'><value>{count}</value></field></x></query></iq>"
    )
}

/// The name players see for a channel.
pub fn channel_name(request_id: &str, name: &str) -> String {
    let id = safe(request_id);
    let name = safe(name);

    format!(
        "<iq type='result' id='{id}' from='conference.{DOMAIN}'><query xmlns='{DISCO_INFO}'>\
        <identity category='conference' type='text' name='{name}'/></query></iq>"
    )
}

/// What an owner can change about a channel. The password itself isn't included.
pub fn settings(channel: &PlayerChannel, request_id: &str) -> String {
    let id = safe(request_id);
    let from = player_channels::channel(channel.id);
    let name = safe(&channel.name);

    let fields: String = [
        (HAS_PASSWORD, channel.password.is_some()),
        (MEMBERS_ONLY, channel.access == Access::MembersOnly),
        (MEMBERS_SPEAK, channel.access != Access::Moderated),
    ]
    .iter()
    .map(|(field, value)| {
        let value = i64::from(*value);
        format!("<field var='{field}' type='boolean'><value>{value}</value></field>")
    })
    .collect();

    format!(
        "<iq type='result' id='{id}' from='{from}@conference.{DOMAIN}'>\
        <query xmlns='{MUC_OWNER}'><x xmlns='jabber:x:data' type='form'>\
        <field var='{ROOM_NAME}' type='text-single'><value>{name}</value></field>\
        {fields}</x></query></iq>"
    )
}

/// A list of channels, and whether the player owns them. The client shows those separately.
pub fn channels(request_id: &str, channels: &[(PlayerChannel, bool)]) -> String {
    let id = safe(request_id);

    let items: String = channels
        .iter()
        .map(|(it, owned)| {
            let channel = player_channels::channel(it.id);
            let name = safe(&it.name);
            let rights = if *owned { "owner" } else { "none" };

            format!("<item jid='{channel}@conference.{DOMAIN}' name='{name}' node='{rights}'/>")
        })
        .collect();

    format!(
        "<iq type='result' id='{id}' from='conference.{DOMAIN}'>\
        <query xmlns='{DISCO_ITEMS}'>{items}</query></iq>"
    )
}

/// The characters and corporations with some right in a channel.
pub fn players(channel: &str, request_id: &str, ids: &[i64]) -> String {
    let channel = safe(channel);
    let id = safe(request_id);

    let items: String = ids
        .iter()
        .map(|it| format!("<item jid='{}'/>", player(*it)))
        .collect();

    format!(
        "<iq type='result' id='{id}' from='{channel}@conference.{DOMAIN}'>\
        <query xmlns='{MUC_ADMIN}'>{items}</query></iq>"
    )
}

fn player(character_id: i64) -> String {
    format!("{character_id}@{DOMAIN}/eveclient")
}

fn in_channel(channel: &str, character_id: i64) -> String {
    format!("{channel}@conference.{DOMAIN}/{character_id}")
}

/// Text that can go in a message. Some characters aren't allowed in XML even when they're escaped,
/// and would stop the client of everyone who gets them.
fn safe(text: &str) -> String {
    let allowed: String = text.chars().filter(|it| is_allowed(*it)).collect();
    escape(allowed).into_owned()
}

fn is_allowed(character: char) -> bool {
    match character {
        '\t' | '\n' | '\r' => true,
        '\u{fffe}' | '\u{ffff}' => false,
        _ => character >= ' ',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::tests::bob;

    #[test]
    fn joining_describes_the_player() {
        let expected = "<presence from='local_200@conference.eve-rs/1' id='id3'>\
            <eve_user_data info='[1,&quot;Bob&quot;,1386,0,null]' corpid='5' role='0' \
            warfactionid='0' allianceid='0'/><x xmlns='http://jabber.org/protocol/muc#user'>\
            <item affiliation='member' role='participant' jid='1@eve-rs/eveclient'></item>\
            <status code='110'/></x></presence>";

        let speaker = Standing::Speaker;
        assert_eq!(joined("local_200", &bob(), &speaker, "id3"), expected);

        let muted = present(
            "player_1",
            &bob(),
            &Standing::Listener("<loud>".to_string()),
        );
        assert!(muted.contains("role='visitor'"));
        assert!(muted.contains("<reason>&lt;loud&gt;</reason>"));

        let operator = present("player_1", &bob(), &Standing::Operator);
        assert!(operator.contains("role='moderator'"));
    }

    #[test]
    fn arriving_is_different_in_local() {
        let gm = Member { gm: true, ..bob() };
        let in_corporation = arrived("corp_5", &gm, &Standing::Speaker);

        assert_eq!(in_corporation, present("corp_5", &gm, &Standing::Speaker));
        assert!(in_corporation.contains("role='18014398509486080'"));

        let message = arrived("local_200", &gm, &Standing::Speaker);
        let start = "<message from='local_200@conference.eve-rs/admin' type='groupchat'><body>";
        let body = message.strip_prefix(start).unwrap();
        let body = body.strip_suffix("</body></message>").unwrap();
        let body = quick_xml::escape::unescape(body).unwrap();

        let expected = json!({
            "cmd": "join",
            "charid": 1,
            "userdata": {
                "info": "[1,\"Bob\",1386,0,null]",
                "corpid": 5,
                "role": 18_014_398_509_486_080_i64,
                "warfactionid": 0,
                "allianceid": 0,
            },
        });

        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), expected);
    }

    #[test]
    fn leaving_is_different_in_local() {
        let in_corporation = "<presence from='corp_5@conference.eve-rs/1' type='unavailable'/>";

        let in_local = "<message from='local_200@conference.eve-rs/admin' type='groupchat'>\
            <body>{&quot;cmd&quot;:&quot;leave&quot;,&quot;charid&quot;:1}</body></message>";

        assert_eq!(left("corp_5", 1), in_corporation);
        assert_eq!(left("local_200", 1), in_local);
    }

    #[test]
    fn a_decline_says_who_and_why() {
        let expected = "<message from='private_a@conference.eve-rs'>\
            <x xmlns='http://jabber.org/protocol/muc#user'><decline from='1@eve-rs/eveclient'>\
            <reason>&lt;no&gt;</reason></decline></x></message>";

        assert_eq!(declined("private_a", 1, "<no>"), expected);
    }

    #[test]
    fn text_from_players_can_not_break_a_message() {
        let message = line("local_200", 1, "id'1", "</body>\u{0}\u{b}\u{ffff}é\n");

        let expected = "<message from='local_200@conference.eve-rs/1' type='groupchat' \
            id='id&apos;1'><body>&lt;/body&gt;é\n</body></message>";

        assert_eq!(message, expected);

        let long = line("local_200", 1, "id1", &"z".repeat(5000));
        assert_eq!(long.matches('z').count(), LONGEST_TEXT);
    }
}
