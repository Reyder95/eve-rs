//! One client's chat connection, from signing in until it closes.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::Receiver;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use super::outbox::Outbox;
use super::reader::{Element, Received, StanzaReader};
use super::{DOMAIN, Speaker, channels, player_channels, private, queries, stanzas};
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

        let answer = match request {
            "bind" => stanzas::bound(id, player.character.id),
            "session" => stanzas::done(id),
            "query"
                if let Some(answer) = queries::answer(stanza, player.character.id, self.server) =>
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

        if let Err(refused) = player.join(channel, stanza.attribute("id"), self.server) {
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
            rooms.speak(channel, &player.speaker, id, &body.text);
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
            chat.invite(channel, from, to);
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
    fn join(&self, channel: &str, request_id: &str, server: &Server) -> Result<(), String> {
        let character = &self.character;
        let rooms = &server.chat.rooms;

        if let Some(id) = player_channels::id(channel) {
            // Locked until the player is in, so the channel isn't deleted in between
            let database = server.lock_database();

            let exists = player_channels::find(&database, id).unwrap_or_else(|error| {
                println!("Chat: couldn't load {channel}: {error}");
                None
            });

            if exists.is_none() {
                return Err(stanzas::no_such_channel(channel, character.id, request_id));
            }

            rooms.join(channel, &self.speaker, request_id);
            return Ok(());
        }

        let always_in = channels(character, &server.game_data);
        let allowed = private::is_private(channel) || always_in.iter().any(|it| it == channel);

        if allowed && rooms.join(channel, &self.speaker, request_id) {
            return Ok(());
        }

        Err(stanzas::can_not_join(channel, character.id, request_id))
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

/// The character in an address like `90000001@eve-rs`.
fn character_in(address: &str) -> Option<i64> {
    let (character_id, _) = address.split_once('@')?;
    character_id.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handshake::GM_ROLES;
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
