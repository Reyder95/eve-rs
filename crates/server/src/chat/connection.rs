//! One client's chat connection, from signing in until it closes.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rusqlite::Connection;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::Receiver;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use super::outbox::Outbox;
use super::player_channels::password;
use super::player_channels::rights::Standing;
use super::reader::{Element, Received, StanzaReader};
use super::{DOMAIN, Speaker, channels, management, player_channels, private, queries, stanzas};
use crate::accounts;
use crate::characters::saved::{self, Character};
use crate::client::Server;

const SIGN_IN_TIME: Duration = Duration::from_secs(30);

pub async fn run(listener: TcpListener, acceptor: TlsAcceptor, server: Arc<Server>) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Chat: couldn't accept a connection: {error}");
                continue;
            }
        };

        let acceptor = acceptor.clone();
        let server = server.clone();

        tokio::spawn(async move {
            match timeout(SIGN_IN_TIME, acceptor.accept(socket)).await {
                Ok(Ok(stream)) => serve(stream, &server).await,
                Ok(Err(error)) => println!("Chat: the TLS handshake with {peer} failed: {error}"),
                Err(_) => println!("Chat: the TLS handshake with {peer} took too long"),
            }
        });
    }
}

/// A chat client and what it's done so far.
struct Session<'a> {
    server: &'a Server,
    outbox: Outbox,
    /// None until it's signed in.
    player: Option<Player>,
}

struct Player {
    character: Character,
    speaker: Speaker,
    joined: BTreeSet<String>,
}

async fn serve(stream: impl AsyncRead + AsyncWrite, server: &Server) {
    let (input, output) = tokio::io::split(stream);
    let (outbox, waiting) = Outbox::new();
    let mut reader = StanzaReader::new(input);

    let mut session = Session {
        server,
        outbox: outbox.clone(),
        player: None,
    };

    let result = tokio::select! {
        result = session.run(&mut reader) => result,
        result = write(output, waiting) => result,
        () = outbox.closed() => Ok(()),
    };

    session.finish(result);
}

async fn write(
    mut output: impl AsyncWrite + Unpin,
    mut waiting: Receiver<Arc<str>>,
) -> Result<(), String> {
    while let Some(message) = waiting.recv().await {
        let written = output.write_all(message.as_bytes()).await;
        written.map_err(|error| error.to_string())?;

        output.flush().await.map_err(|error| error.to_string())?;
    }

    Ok(())
}

impl Session<'_> {
    /// Answers the client until it closes the connection.
    async fn run(
        &mut self,
        reader: &mut StanzaReader<impl AsyncRead + Unpin>,
    ) -> Result<(), String> {
        let signing_in = async {
            while self.player.is_none() {
                match reader.next().await? {
                    Received::Started => self.outbox.send(stanzas::opening(false)),
                    Received::Stanza(stanza) => self.sign_in(&stanza),
                    Received::Closed => return Err("it closed before signing in".to_string()),
                }
            }

            Ok(())
        };

        match timeout(SIGN_IN_TIME, signing_in).await {
            Ok(result) => result?,
            Err(_) => return Err("signing in took too long".to_string()),
        }

        loop {
            match reader.next().await? {
                Received::Started => self.outbox.send(stanzas::opening(true)),
                Received::Stanza(stanza) => self.answer(&stanza),
                Received::Closed => return Ok(()),
            }
        }
    }

    fn sign_in(&mut self, stanza: &Element) {
        let Some(character) = self.check_code(stanza) else {
            self.outbox.send(stanzas::not_signed_in());
            return;
        };

        println!("Chat: {} signed in", character.name);

        let gm = accounts::is_gm(&self.server.lock_database(), character.id);

        let gm = gm.unwrap_or_else(|error| {
            println!("Chat: couldn't check if {} is a GM: {error}", character.id);
            false
        });

        let outbox = self.outbox.clone();
        let speaker = self.server.chat.sign_in(&character, gm, outbox);

        self.player = Some(Player {
            character,
            speaker,
            joined: BTreeSet::new(),
        });

        self.outbox.send(stanzas::signed_in());
    }

    /// The character that's signing in, if its code is right.
    fn check_code(&self, stanza: &Element) -> Option<Character> {
        let (character_id, code) = read_auth(stanza)?;

        if !self.server.chat.use_code(character_id, &code) {
            println!("Chat: wrong code for character {character_id}");
            return None;
        }

        match saved::find(&self.server.lock_database(), character_id) {
            Ok(character) => character,
            Err(error) => {
                println!("Chat: couldn't load character {character_id}: {error}");
                None
            }
        }
    }

    fn answer(&mut self, stanza: &Element) {
        match stanza.name.as_str() {
            "iq" => self.answer_request(stanza),
            "presence" => self.answer_presence(stanza),
            "message" => self.pass_on(stanza),
            name => println!("Chat: UNHANDLED {name} message"),
        }
    }

    fn answer_request(&self, stanza: &Element) {
        let Some(player) = &self.player else {
            return;
        };

        let id = stanza.attribute("id");
        let request = stanza.children.first().map_or("", |it| it.name.as_str());
        let member = &player.speaker.member;

        let answer = match request {
            "bind" => stanzas::bound(id, player.character.id),
            "session" => stanzas::done(id),
            "query"
                if let Some(answer) =
                    queries::answer(stanza, &player.joined, member, self.server) =>
            {
                answer
            }
            _ => {
                let about = stanza
                    .children
                    .first()
                    .map_or("", |it| it.attribute("xmlns"));
                println!("Chat: UNHANDLED request {request} {about}");
                stanzas::not_supported(id)
            }
        };

        self.outbox.send(answer);
    }

    /// Joining or leaving a channel, or coming online when it isn't sent to one.
    fn answer_presence(&mut self, stanza: &Element) {
        let Some(player) = &mut self.player else {
            return;
        };

        let Some(channel) = channel_name(stanza.attribute("to")) else {
            self.outbox.send(stanzas::online(player.character.id));
            return;
        };

        if stanza.attribute("type") == "unavailable" {
            player.joined.remove(channel);
            self.server.chat.rooms.close(channel, &player.speaker);
            return;
        }

        let password = stanza
            .child("x")
            .and_then(|it| it.child("password"))
            .map_or("", |it| it.text.as_str());

        let id = stanza.attribute("id");

        if let Err(refused) = player.join(channel, id, password, self.server) {
            println!("Chat: {} can't join that channel", player.character.name);
            self.outbox.send(refused);
            return;
        }

        if player.joined.insert(channel.to_string()) {
            println!("Chat: {} joined {channel}", player.character.name);
        }
    }

    /// Passes a chat line on to everyone in the channel, or an invite to one player.
    fn pass_on(&self, stanza: &Element) {
        let Some(player) = &self.player else {
            return;
        };

        let channel = channel_name(stanza.attribute("to"));

        if let Some(channel) = channel
            && let Some(body) = stanza.child("body")
        {
            let id = stanza.attribute("id");
            let rooms = &self.server.chat.rooms;

            if rooms.is_listener(channel, player.character.id) {
                management::recheck(channel, &player.speaker.member, self.server);
            }

            rooms.speak(channel, &player.speaker, id, &body.text);
            return;
        }

        if let Some(channel) = channel
            && let Some(subject) = stanza.child("subject")
        {
            let member = &player.speaker.member;

            if !management::set_message(channel, &subject.text, member, self.server) {
                let id = stanza.attribute("id");
                let refused = stanzas::can_not_speak(channel, member.character_id, id);
                self.outbox.send(refused);
            }

            return;
        }

        if let Some(channel) = channel
            && let Some(about) = stanza.child("x")
            && self.pass_on_invite(channel, about, player.character.id)
        {
            return;
        }

        println!("Chat: UNHANDLED message from {}", player.character.name);
    }

    /// An invite, or the answer of a player who doesn't accept one. Gives false if it's neither.
    fn pass_on_invite(&self, channel: &str, about: &Element, from: i64) -> bool {
        let chat = &self.server.chat;

        if let Some(invite) = about.child("invite")
            && let Some(to) = character_in(invite.attribute("to"))
        {
            management::invite(channel, from, to, self.server);
            return true;
        }

        if let Some(decline) = about.child("decline")
            && let Some(to) = character_in(decline.attribute("to"))
        {
            let reason = decline.child("reason").map_or("", |it| it.text.as_str());
            chat.decline(channel, from, to, reason);
            return true;
        }

        false
    }

    fn finish(self, result: Result<(), String>) {
        let Some(player) = self.player else {
            if let Err(reason) = result {
                println!("Chat: a connection ended: {reason}");
            }

            return;
        };

        for channel in &player.joined {
            self.server.chat.rooms.leave(channel, &player.speaker);
        }

        self.server.chat.sign_out(&player.speaker);

        match result {
            Ok(()) => println!("Chat: {} signed out", player.character.name),
            Err(reason) => println!("Chat: {} disconnected: {reason}", player.character.name),
        }
    }
}

impl Player {
    /// Gives the answer for the client if the player can't join.
    fn join(
        &self,
        channel: &str,
        request_id: &str,
        password: &str,
        server: &Server,
    ) -> Result<(), String> {
        if player_channels::id(channel).is_some() {
            return self.join_player_channel(channel, request_id, password, server);
        }

        let character = &self.character;
        let rooms = &server.chat.rooms;
        let always_in = channels(character, &server.game_data);
        let allowed = private::is_private(channel) || always_in.iter().any(|it| it == channel);

        if allowed && rooms.join(channel, &self.speaker, request_id) {
            return Ok(());
        }

        Err(stanzas::can_not_join(channel, character.id, request_id))
    }

    /// Like `join`, for a channel that a player created.
    fn join_player_channel(
        &self,
        name: &str,
        request_id: &str,
        password: &str,
        server: &Server,
    ) -> Result<(), String> {
        let member = &self.speaker.member;
        let rooms = &server.chat.rooms;
        let already_in = rooms.is_in(name, &self.speaker);

        let find = |database: &Connection| {
            management::find(database, name, member).ok_or_else(|| {
                // Until then the client doesn't let the player create a channel with that name
                let text = "This channel no longer exists. Right-click it in Chat Channels and \
                    pick Forget Channel to remove it.";

                management::tell(&[member.character_id], text.to_string(), server);
                stanzas::no_such_channel(name, member.character_id, request_id)
            })
        };

        // Checked while the database isn't locked, since it takes a while
        let (before, _) = find(&server.lock_database())?;
        let saved = before.password;

        let password_is_right = saved.as_ref().is_none_or(|saved| {
            let invite_key = password::invite_key(saved, member.character_id);

            !password.is_empty() && (password == invite_key || password::matches(saved, password))
        });

        // Locked until the player is in, so the channel doesn't change in between
        let database = server.lock_database();
        let (channel, standing) = find(&database)?;

        if standing == Standing::ShutOut {
            return Err(stanzas::shut_out(name, member.character_id, request_id));
        }

        let skips_password = already_in || standing.is_operator() || channel.password.is_none();

        if !skips_password && !(password_is_right && channel.password == saved) {
            // The client of a GM has an error when it's asked for a password. When it can't join,
            // it becomes an owner and tries again
            if member.gm {
                return Err(stanzas::shut_out(name, member.character_id, request_id));
            }

            return Err(stanzas::needs_password(
                name,
                member.character_id,
                request_id,
            ));
        }

        // Changes what the others see too, if the player is already in
        rooms.set_standing(name, member.character_id, standing.clone());
        rooms.join_as(standing, name, &self.speaker, request_id);

        if !already_in && !channel.message.is_empty() {
            let message = stanzas::message_of_the_day(name, &channel.message);
            self.speaker.outbox.send(message);
        }

        Ok(())
    }
}

/// The character ID and the code, which come as base64 with a zero byte before each.
fn read_auth(stanza: &Element) -> Option<(i64, String)> {
    if stanza.name != "auth" {
        return None;
    }

    let decoded = STANDARD.decode(stanza.text.trim()).ok()?;
    let decoded = String::from_utf8(decoded).ok()?;
    let mut parts = decoded.split('\0').skip(1);

    let character_id = parts.next()?.parse().ok()?;
    let code = parts.next()?.to_string();

    Some((character_id, code))
}

/// The channel in an address like `local_30100032@conference.eve-rs/90000001`.
pub(super) fn channel_name(address: &str) -> Option<&str> {
    let (channel, rest) = address.split_once('@')?;
    let host = rest.split('/').next()?;

    match host.strip_prefix("conference.") {
        Some(DOMAIN) => Some(channel),
        _ => None,
    }
}

/// The character or corporation in an address like `90000001@eve-rs`.
pub(super) fn character_in(address: &str) -> Option<i64> {
    let (character_id, _) = address.split_once('@')?;
    character_id.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handshake::GM_ROLES;
    use crate::presence::Event;
    use crate::services::tests::{ACCOUNT_ID, create_character, server};
    use tokio::io::{AsyncReadExt, DuplexStream};

    const OPENING: &str = "<?xml version='1.0'?><stream:stream to='eve-rs' version='1.0' \
        xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>";

    struct Client {
        id: i64,
        stream: DuplexStream,
        received: String,
    }

    impl Client {
        /// Goes through the same steps as the real client.
        async fn sign_in(server: &Arc<Server>, name: &str) -> Self {
            let id = create_character(&server.lock_database(), ACCOUNT_ID, name);
            let code = server.chat.create_code(id).unwrap();

            let mut client = Client::connect(server, id);
            client.send(OPENING).await;
            client.expect("PLAIN").await;
            client.send(&auth(id, &code)).await;
            client.expect("<success").await;
            client.send(OPENING).await;
            client.expect("xmpp-bind").await;
            client.send("<iq id='id1' type='set'><bind/></iq>").await;
            client.expect("<jid>").await;
            client.send("<iq id='id2' type='set'><session/></iq>").await;
            client.expect("<iq type='result' id='id2'/>").await;
            client.send("<presence><show/></presence>").await;
            client.expect("<presence from=").await;
            client
        }

        fn connect(server: &Arc<Server>, id: i64) -> Self {
            let (stream, other_end) = tokio::io::duplex(64 * 1024);
            let server = server.clone();
            tokio::spawn(async move { serve(other_end, &server).await });

            Client {
                id,
                stream,
                received: String::new(),
            }
        }

        async fn send(&mut self, text: &str) {
            self.stream.write_all(text.as_bytes()).await.unwrap();
        }

        /// Reads until the text has come, and drops everything up to it.
        async fn expect(&mut self, text: &str) {
            let reading = async {
                loop {
                    if let Some(at) = self.received.find(text) {
                        self.received.drain(..at + text.len());
                        return;
                    }

                    let mut bytes = [0; 4096];
                    let count = self.stream.read(&mut bytes).await.unwrap();
                    assert_ne!(count, 0, "closed before {text}");

                    let more = std::str::from_utf8(&bytes[..count]).unwrap();
                    self.received.push_str(more);
                }
            };

            let waited = timeout(Duration::from_secs(5), reading).await;
            assert!(waited.is_ok(), "{text} never came");
        }

        async fn join(&mut self, channel: &str) {
            let id = self.id;

            self.send(&format!(
                "<presence id='id3' to='{channel}@conference.eve-rs/{id}'><x/></presence>"
            ))
            .await;
        }

        async fn say(&mut self, channel: &str, text: &str) {
            self.send(&format!(
                "<message to='{channel}@conference.eve-rs' type='groupchat' id='id9'>\
                <body>{text}</body></message>"
            ))
            .await;
        }

        /// An `invite` or a `decline`.
        async fn answer(&mut self, kind: &str, channel: &str, to: i64, reason: &str) {
            self.send(&format!(
                "<message to='{channel}@conference.eve-rs'>\
                <x xmlns='http://jabber.org/protocol/muc#user'><{kind} to='{to}@eve-rs'>\
                <reason>{reason}</reason></{kind}></x></message>"
            ))
            .await;
        }

        async fn ask(&mut self, kind: &str, to: &str, query: &str) {
            self.send(&format!(
                "<iq id='id5' type='{kind}' to='{to}'>{query}</iq>"
            ))
            .await;
        }

        async fn is_closed(&mut self) -> bool {
            let mut rest = Vec::new();
            let reading = self.stream.read_to_end(&mut rest);

            timeout(Duration::from_secs(5), reading).await.is_ok()
        }
    }

    fn auth(id: i64, code: &str) -> String {
        let key = STANDARD.encode(format!("\0{id}\0{code}"));
        format!("<auth mechanism='PLAIN'>{key}</auth>")
    }

    #[tokio::test]
    async fn two_players_talk_in_local() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        let mut ann = Client::sign_in(&server, "Ann").await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        bob.join("local_200").await;
        bob.expect("code='110'").await;

        ann.join("local_200").await;
        ann.expect("code='110'").await;
        ann.expect(&format!("/{bob_id}'")).await;
        bob.expect(&format!("&quot;join&quot;,&quot;charid&quot;:{ann_id},"))
            .await;

        bob.send(
            "<message to='local_200@conference.eve-rs' type='groupchat' id='id9'>\
            <body>hi &lt;3</body></message>",
        )
        .await;

        let line = "type='groupchat' id='id9'><body>hi &lt;3</body>";
        ann.expect(line).await;
        bob.expect(line).await;

        // Nobody says goodbye when a client is closed or crashes
        drop(ann);
        bob.expect("leave").await;
    }

    #[tokio::test]
    async fn everyone_sees_who_is_a_gm() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        bob.join("corp_5").await;
        bob.expect("role='0'").await;

        accounts::set_gm(&server.lock_database(), ACCOUNT_ID, true).unwrap();
        let mut ann = Client::sign_in(&server, "Ann").await;
        ann.join("corp_5").await;
        bob.expect(&format!("role='{GM_ROLES}'")).await;
    }

    #[tokio::test]
    async fn other_systems_and_corporations_are_closed() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;

        for channel in ["local_201", "corp_6", "player_1", "a&apos;b"] {
            bob.join(channel).await;
            bob.expect("type='error'").await;
        }

        bob.join("corp_5").await;
        bob.expect("code='110'").await;
    }

    #[tokio::test]
    async fn two_players_talk_in_private() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        let mut ann = Client::sign_in(&server, "Ann").await;
        let mut carl = Client::sign_in(&server, "Carl").await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        let channel = server.chat.open_private(bob_id, ann_id).unwrap().unwrap();
        bob.join(&channel).await;
        bob.expect("code='110'").await;

        bob.send(&format!(
            "<iq id='id5' type='get' to='{channel}@conference.eve-rs'>\
            <query xmlns='http://jabber.org/protocol/disco#info'/></iq>"
        ))
        .await;
        bob.expect("<value>1</value>").await;

        // The client sends both at once, so the line is there before Ann is
        bob.answer("invite", &channel, ann_id, "Private chat").await;
        bob.say(&channel, "psst").await;
        bob.expect("psst").await;

        ann.expect(&format!("<invite from='{bob_id}@eve-rs")).await;
        ann.join(&channel).await;
        ann.expect("code='110'").await;
        ann.expect(&format!("/{bob_id}'")).await;
        ann.expect("psst").await;

        ann.say(&channel, "hello").await;
        bob.expect("hello").await;

        // Nobody else can get in, even with the name of the channel
        carl.join(&channel).await;
        carl.expect("type='error'").await;
    }

    #[tokio::test]
    async fn declined_and_unreachable_invites_are_answered() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        let mut ann = Client::sign_in(&server, "Ann").await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        let channel = server.chat.open_private(bob_id, ann_id).unwrap().unwrap();
        bob.join(&channel).await;
        bob.answer("invite", &channel, ann_id, "").await;
        ann.expect("<invite").await;
        ann.answer("decline", &channel, bob_id, "rejected").await;

        bob.expect(&format!("<decline from='{ann_id}@eve-rs")).await;
        bob.expect("rejected").await;

        let channel = server.chat.open_private(bob_id, ann_id).unwrap().unwrap();
        bob.join(&channel).await;
        server.chat.disconnect(ann_id);
        bob.answer("invite", &channel, ann_id, "").await;
        bob.expect("blocked").await;
    }

    #[tokio::test]
    async fn players_find_and_join_a_channel() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        let mut ann = Client::sign_in(&server, "Ann").await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        player_channels::create(&server.lock_database(), bob_id, "R&D").unwrap();
        bob.join("player_1").await;
        bob.expect("code='110'").await;

        let mine = "<query xmlns='http://jabber.org/protocol/disco#items' node='forme'/>";
        bob.ask("get", "conference.eve-rs", mine).await;
        bob.expect("<item jid='player_1@conference.eve-rs' name='R&amp;D' node='owner'/>")
            .await;

        ann.ask("get", "conference.eve-rs", mine).await;
        ann.expect("#items'></query>").await;

        // The client escapes the name twice
        let by_name = "<query xmlns='http://jabber.org/protocol/disco#items' \
            node=\"byname/r&amp;amp;d\"></query>";
        ann.ask("get", "conference.eve-rs", by_name).await;
        ann.expect("jid='player_1@conference.eve-rs'").await;

        ann.join("player_1").await;
        ann.expect("code='110'").await;
        ann.expect(&format!("/{bob_id}'")).await;

        let name = "<query xmlns='http://jabber.org/protocol/disco#info' node='player_1'/>";
        ann.ask("get", "conference.eve-rs", name).await;
        ann.expect("name='R&amp;D'").await;

        let count = "<query xmlns='http://jabber.org/protocol/disco#info'/>";
        ann.ask("get", "player_1@conference.eve-rs", count).await;
        ann.expect("<value>2</value>").await;

        let owners = "<query xmlns='http://jabber.org/protocol/muc#admin'>\
            <item affiliation='owner'/></query>";
        ann.ask("get", "player_1@conference.eve-rs", owners).await;
        ann.expect(&format!("<item jid='{bob_id}@eve-rs")).await;

        ann.say("player_1", "hello").await;
        bob.expect("hello").await;

        // Only the owner can delete it, and then it closes for everyone
        let delete = "<query xmlns='http://jabber.org/protocol/muc#owner'><destroy/></query>";
        ann.ask("set", "player_1@conference.eve-rs", delete).await;
        ann.expect("type='error'").await;
        bob.ask("set", "player_1@conference.eve-rs", delete).await;
        bob.expect("type='result' id='id5'").await;
        ann.expect(&format!("/{ann_id}' type='unavailable'")).await;

        ann.join("player_1").await;
        ann.expect("code='404'").await;
    }

    #[tokio::test]
    async fn players_are_invited_to_a_channel() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        let mut ann = Client::sign_in(&server, "Ann").await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        player_channels::create(&server.lock_database(), bob_id, "Boats").unwrap();

        bob.join("player_1").await;
        bob.expect("code='110'").await;
        bob.answer("invite", "player_1", ann_id, "").await;

        ann.expect("<message from='player_1@conference.eve-rs'>")
            .await;
        ann.answer("decline", "player_1", bob_id, "rejected").await;
        bob.expect("<decline").await;
    }

    const BOATS: &str = "player_1@conference.eve-rs";

    /// Bob, who created a channel, and Ann. Both are in it.
    async fn bob_and_ann_in_boats(server: &Arc<Server>) -> (Client, Client) {
        let mut bob = Client::sign_in(server, "Bob").await;
        let mut ann = Client::sign_in(server, "Ann").await;
        player_channels::create(&server.lock_database(), bob.id, "Boats").unwrap();

        bob.join("player_1").await;
        bob.expect("role='moderator'").await;
        ann.join("player_1").await;
        ann.expect("role='participant'").await;
        (bob, ann)
    }

    fn settings(fields: &[(&str, &str)]) -> String {
        let fields: String = fields
            .iter()
            .map(|(field, value)| format!("<field var='{field}'><value>{value}</value></field>"))
            .collect();

        format!(
            "<query xmlns='http://jabber.org/protocol/muc#owner'>\
            <x xmlns='jabber:x:data' type='submit'>{fields}</x></query>"
        )
    }

    fn rights(affiliation: &str, id: i64) -> String {
        format!(
            "<query xmlns='http://jabber.org/protocol/muc#admin'>\
            <item affiliation='{affiliation}' jid='{id}@eve-rs'/></query>"
        )
    }

    fn role(role: &str, id: i64) -> String {
        format!(
            "<query xmlns='http://jabber.org/protocol/muc#admin'>\
            <item nick='{id}' role='{role}'><reason>loud</reason></item></query>"
        )
    }

    fn restriction(action: &str, category: &str, duration: &str, id: i64) -> String {
        format!(
            "<query xmlns='urn:xmpp:expiring_record' jid='{id}@eve-rs' room='{BOATS}' \
            duration='{duration}' action='{action}' category='{category}'/>"
        )
    }

    #[tokio::test]
    async fn only_the_owner_changes_the_settings() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let ask = "<query xmlns='http://jabber.org/protocol/muc#owner'/>";
        let ships = settings(&[("muc#roomconfig_roomname", "Ships")]);
        let mut events = server.presence.enter(ann.id, 1).events;

        ann.ask("get", BOATS, ask).await;
        ann.expect("code='403'").await;
        ann.ask("set", BOATS, &ships).await;
        ann.expect("code='403'").await;

        bob.ask("get", BOATS, ask).await;
        bob.expect("muc#roomconfig_membersonly' type='boolean'><value>0<")
            .await;

        bob.ask("set", BOATS, &ships).await;
        bob.expect("type='result' id='id5'").await;
        ann.expect("<status code='104'/>").await;

        // Ann's list of channels has the new name
        assert_eq!(events.recv().await, Some(Event::ChannelRenamed));
        let mine = "<query xmlns='http://jabber.org/protocol/disco#items' node='forme'/>";
        ann.ask("get", "conference.eve-rs", mine).await;
        ann.expect("name='Ships' node='none'").await;

        // A name that's taken, and one that isn't allowed
        player_channels::create(&server.lock_database(), ann.id, "Boats").unwrap();

        for name in ["Boats", "&lt;b&gt;"] {
            let taken = settings(&[("muc#roomconfig_roomname", name)]);
            bob.ask("set", BOATS, &taken).await;
            bob.expect("code='403'").await;
        }
    }

    #[tokio::test]
    async fn a_password_is_needed_to_join() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;

        let password = settings(&[
            ("muc#roomconfig_passwordprotectedroom", "1"),
            ("muc#roomconfig_roomsecret", "dinghy"),
        ]);

        bob.ask("set", BOATS, &password).await;
        bob.expect("type='result' id='id5'").await;

        // Nobody has to enter it while they're in the channel
        ann.join("player_1").await;
        ann.expect("id='id3'").await;
        ann.expect("code='110'").await;

        let ann_id = ann.id;
        ann.send(&format!(
            "<presence to='{BOATS}/{ann_id}' type='unavailable'/>"
        ))
        .await;

        let join = |password: &str| {
            format!(
                "<presence id='id3' to='{BOATS}/{ann_id}'><x><password>{password}</password></x>\
                </presence>"
            )
        };

        ann.join("player_1").await;
        ann.expect("code='401'").await;
        ann.send(&join("rope")).await;
        ann.expect("code='401'").await;
        ann.send(&join("dinghy")).await;
        ann.expect("code='110'").await;

        // An invited player joins with the key in the invite, and nobody else can use it
        let mut carl = Client::sign_in(&server, "Carl").await;
        let carl_id = carl.id;
        bob.answer("invite", "player_1", carl_id, "").await;
        carl.expect("<password>").await;
        carl.expect("</password>").await;

        let boats = player_channels::find(&server.lock_database(), 1).unwrap();
        let saved = boats.unwrap().password.unwrap();

        carl.send(&join(&password::invite_key(&saved, ann_id)))
            .await;
        carl.expect("code='401'").await;
        carl.send(&join(&password::invite_key(&saved, carl_id)))
            .await;
        carl.expect("code='110'").await;
    }

    #[tokio::test]
    async fn a_gm_is_not_asked_for_a_password() {
        let server = Arc::new(server());
        let (mut bob, _ann) = bob_and_ann_in_boats(&server).await;
        let password = settings(&[("muc#roomconfig_roomsecret", "dinghy")]);

        bob.ask("set", BOATS, &password).await;
        bob.expect("type='result' id='id5'").await;

        accounts::set_gm(&server.lock_database(), ACCOUNT_ID, true).unwrap();
        let mut carl = Client::sign_in(&server, "Carl").await;
        carl.join("player_1").await;
        carl.expect("code='407'").await;

        assert!(management::grant_ownership("player_1", carl.id, &server));
        carl.join("player_1").await;
        carl.expect("role='moderator'").await;
    }

    #[tokio::test]
    async fn only_members_join_a_closed_channel() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let (bob_id, ann_id) = (bob.id, ann.id);

        let closed = settings(&[
            ("muc#roomconfig_membersonly", "1"),
            ("members_by_default", "1"),
        ]);

        bob.ask("set", BOATS, &closed).await;
        ann.expect(&format!("/{ann_id}' type='unavailable'")).await;
        ann.join("player_1").await;
        ann.expect("code='407'").await;

        // An operator's invite makes her a member
        bob.answer("invite", "player_1", ann_id, "").await;
        ann.expect(&format!("<invite from='{bob_id}@eve-rs")).await;
        ann.join("player_1").await;
        ann.expect("code='110'").await;

        // Everyone in a corporation at once
        bob.ask("set", BOATS, &rights("none", ann_id)).await;
        ann.expect(&format!("/{ann_id}' type='unavailable'")).await;
        bob.ask("set", BOATS, &rights("member", 5)).await;
        bob.expect("type='result' id='id5'").await;
        bob.expect("type='result' id='id5'").await;
        bob.expect("type='result' id='id5'").await;
        ann.join("player_1").await;
        ann.expect("code='110'").await;
    }

    #[tokio::test]
    async fn a_muted_player_can_not_speak() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let ann_id = ann.id;

        bob.ask("set", BOATS, &role("visitor", ann_id)).await;
        ann.expect("role='visitor'").await;
        ann.expect("<reason>loud</reason>").await;
        ann.say("player_1", "hello").await;
        ann.expect("code='403'").await;

        bob.ask("set", BOATS, &restriction("set", "mute", "60", ann_id))
            .await;

        let muted = "<query xmlns='http://jabber.org/protocol/muc#admin'>\
            <item role='visitor'/></query>";
        bob.ask("get", BOATS, muted).await;
        bob.expect(&format!("<item jid='{ann_id}@eve-rs")).await;

        // The mute ended, which is only noticed when she speaks
        player_channels::rights::set_mute_end(&server.lock_database(), 1, ann_id, 1).unwrap();
        ann.say("player_1", "hello again").await;
        ann.expect("role='participant'").await;
        bob.expect("hello again").await;
    }

    #[tokio::test]
    async fn a_kicked_player_can_come_back_later() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let ann_id = ann.id;
        let mut on_screen = server.presence.enter(ann_id, 1).events;

        // What the client sends to kick a player for a minute
        bob.ask("set", BOATS, &rights("outcast", ann_id)).await;
        bob.ask("set", "eve-rs", &restriction("set", "ban", "60", ann_id))
            .await;
        bob.ask("set", BOATS, &rights("none", ann_id)).await;

        ann.expect(&format!("/{ann_id}' type='unavailable'")).await;

        let text = "You were removed from the channel Boats.".to_string();
        assert_eq!(on_screen.recv().await, Some(Event::Message(text)));

        let banned = format!(
            "<query xmlns='urn:xmpp:expiring_record#search' room='{BOATS}' category='ban'/>"
        );
        bob.ask("get", "eve-rs", &banned).await;
        bob.expect(&format!("<item jid='{ann_id}@eve-rs")).await;

        ann.join("player_1").await;
        ann.expect("code='407'").await;

        bob.ask("set", "eve-rs", &restriction("delete", "ban", "", ann_id))
            .await;
        bob.expect("type='result' id='id5'").await;
        ann.join("player_1").await;
        ann.expect("code='110'").await;
    }

    #[tokio::test]
    async fn operators_can_not_touch_the_owner() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let mut carl = Client::sign_in(&server, "Carl").await;
        let (bob_id, ann_id, carl_id) = (bob.id, ann.id, carl.id);

        carl.join("player_1").await;
        carl.expect("code='110'").await;
        carl.ask("set", BOATS, &rights("outcast", ann_id)).await;
        carl.expect("code='403'").await;

        bob.ask("set", BOATS, &rights("admin", ann_id)).await;
        ann.expect("role='moderator'").await;

        let refused = [
            rights("outcast", bob_id),
            rights("none", bob_id),
            role("visitor", bob_id),
            restriction("set", "ban", "60", bob_id),
            rights("admin", carl_id),
            rights("owner", ann_id),
            rights("member", 99),
            rights("made-up", carl_id),
            settings(&[("muc#roomconfig_roomname", "Ann's")]),
        ];

        for query in refused {
            let to = if query.contains("expiring") {
                "eve-rs"
            } else {
                BOATS
            };
            ann.ask("set", to, &query).await;
            ann.expect("code='403'").await;
        }

        ann.ask("set", BOATS, &rights("outcast", carl_id)).await;
        carl.expect(&format!("/{carl_id}' type='unavailable'"))
            .await;

        // Not even another owner can remove the one who created it
        bob.ask("set", BOATS, &rights("owner", ann_id)).await;
        bob.expect("type='result' id='id5'").await;
        bob.expect("type='result' id='id5'").await;
        ann.ask("set", BOATS, &rights("none", bob_id)).await;
        ann.expect("code='403'").await;
    }

    #[tokio::test]
    async fn players_who_join_see_the_message() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;

        let message = |text: &str| {
            format!("<message to='{BOATS}' type='groupchat'><subject>{text}</subject></message>")
        };

        ann.send(&message("mine")).await;
        ann.expect("code='403'").await;

        let long = "&lt;b&gt;".repeat(1300);
        bob.send(&message(&long)).await;
        ann.expect(&format!("<subject>{long}</subject>")).await;

        bob.send(&message("Ahoy")).await;
        ann.expect("<subject>Ahoy</subject>").await;

        let mut carl = Client::sign_in(&server, "Carl").await;
        carl.join("player_1").await;
        carl.expect("<subject>Ahoy</subject>").await;
    }

    #[tokio::test]
    async fn a_deleted_channel_is_explained() {
        let server = Arc::new(server());
        let (mut bob, mut ann) = bob_and_ann_in_boats(&server).await;
        let mut on_screen = server.presence.enter(ann.id, 1).events;

        let delete = "<query xmlns='http://jabber.org/protocol/muc#owner'><destroy/></query>";
        bob.ask("set", BOATS, delete).await;
        ann.expect("type='unavailable'").await;
        let text = "The channel Boats was deleted.".to_string();
        assert_eq!(on_screen.recv().await, Some(Event::Message(text)));

        ann.join("player_1").await;
        ann.expect("code='404'").await;

        let Some(Event::Message(text)) = on_screen.recv().await else {
            panic!("there's no message");
        };

        assert!(text.starts_with("This channel no longer exists."));
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused() {
        let server = Arc::new(server());
        let id = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");
        let code = server.chat.create_code(id).unwrap();
        let mut client = Client::connect(&server, id);

        client.send(OPENING).await;
        client.expect("PLAIN").await;

        let wrong = [
            auth(id, "ejabberd"),
            auth(id + 1, &code),
            "<auth>not base64</auth>".to_string(),
            "<iq id='id1' type='set'><bind/></iq>".to_string(),
        ];

        for attempt in wrong {
            client.send(&attempt).await;
            client.expect("<failure").await;
        }

        client.send(&auth(id, &code)).await;
        client.expect("<success").await;
    }

    #[tokio::test]
    async fn requests_the_server_does_not_have_are_answered() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;

        bob.send("<iq id='id7' type='get'><query xmlns='made-up'/></iq><iq id='id8'/>")
            .await;

        bob.expect("type='error' id='id7'").await;
        bob.expect("type='error' id='id8'").await;
    }

    #[tokio::test]
    async fn connections_end_with_the_game_or_a_bad_message() {
        let server = Arc::new(server());
        let mut bob = Client::sign_in(&server, "Bob").await;
        server.chat.disconnect(bob.id);
        assert!(bob.is_closed().await);

        let mut ann = Client::sign_in(&server, "Ann").await;
        ann.send("<a></b>").await;
        assert!(ann.is_closed().await);
    }

    #[test]
    fn channels_are_read_from_addresses() {
        let own = channel_name("local_200@conference.eve-rs/90000001");

        assert_eq!(own, Some("local_200"));
        assert_eq!(channel_name("corp_5@conference.eve-rs"), Some("corp_5"));
        assert_eq!(channel_name("corp_5@conference.other"), None);
        assert_eq!(channel_name("90000001@eve-rs"), None);
        assert_eq!(channel_name(""), None);
    }
}
