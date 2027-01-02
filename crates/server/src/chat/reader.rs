//! Reads what a chat client sends: an XML document that stays open, where each element inside it is
//! one message.

use std::collections::HashMap;

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Error, Reader, XmlVersion};
use tokio::io::{AsyncRead, AsyncReadExt, BufReader, Take};

/// In bytes. A channel's message is at most 4,000 characters, before escaping.
const LONGEST_STANZA: u64 = 32 * 1024;

const DEEPEST_ELEMENT: usize = 10;

#[derive(Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: HashMap<String, String>,
    pub text: String,
    pub children: Vec<Element>,
}

#[derive(Debug, PartialEq)]
pub enum Received {
    /// The client opened the document. It opens a new one after signing in.
    Started,
    Stanza(Element),
    Closed,
}

pub struct StanzaReader<R> {
    xml: Reader<BufReader<Take<R>>>,
    buffer: Vec<u8>,
}

impl Element {
    fn from_tag(tag: &BytesStart) -> Result<Self, String> {
        let mut element = Element {
            name: tag.name().as_ref().to_string(),
            ..Element::default()
        };

        for attribute in tag.attributes() {
            let attribute = attribute.map_err(|error| error.to_string())?;
            let value = attribute.normalized_value(XmlVersion::Implicit1_0);
            let value = value.map_err(|error| error.to_string())?.into_owned();

            element
                .attributes
                .insert(attribute.key.as_ref().to_string(), value);
        }

        Ok(element)
    }

    pub fn attribute(&self, name: &str) -> &str {
        self.attributes.get(name).map_or("", String::as_str)
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }
}

impl<R: AsyncRead + Unpin> StanzaReader<R> {
    pub fn new(input: R) -> Self {
        StanzaReader {
            xml: Reader::from_reader(BufReader::new(input.take(LONGEST_STANZA))),
            buffer: Vec::new(),
        }
    }

    pub async fn next(&mut self) -> Result<Received, String> {
        self.xml.get_mut().get_mut().set_limit(LONGEST_STANZA);

        let mut open: Vec<Element> = Vec::new();

        loop {
            self.buffer.clear();

            let event = match self.xml.read_event_into_async(&mut self.buffer).await {
                Ok(event) => event,
                // The connection was cut, like when the client is closed
                Err(Error::Io(_)) => return Ok(Received::Closed),
                Err(error) => return Err(error.to_string()),
            };

            let finished = match event {
                Event::Start(tag) => {
                    if open.is_empty() && tag.name().as_ref() == "stream:stream" {
                        return Ok(Received::Started);
                    }

                    if open.len() == DEEPEST_ELEMENT {
                        return Err("the message has too many elements inside each other".into());
                    }

                    open.push(Element::from_tag(&tag)?);
                    continue;
                }
                Event::Empty(tag) => Element::from_tag(&tag)?,
                Event::End(_) => match open.pop() {
                    Some(element) => element,
                    None => return Ok(Received::Closed),
                },
                Event::Text(text) => {
                    add_text(&mut open, &text.xml10_content());
                    continue;
                }
                Event::CData(text) => {
                    add_text(&mut open, &text.xml10_content());
                    continue;
                }
                Event::GeneralRef(reference) => {
                    add_text(&mut open, &resolve(&reference)?);
                    continue;
                }
                Event::Eof => return Ok(Received::Closed),
                Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_) => continue,
            };

            match open.last_mut() {
                Some(parent) => parent.children.push(finished),
                None => return Ok(Received::Stanza(finished)),
            }
        }
    }
}

/// Text between messages doesn't mean anything.
fn add_text(open: &mut [Element], text: &str) {
    if let Some(element) = open.last_mut() {
        element.text.push_str(text);
    }
}

/// The text an escaped character stands for, such as `&lt;` or `&#233;`.
fn resolve(reference: &BytesRef) -> Result<String, String> {
    let character = reference
        .resolve_char_ref()
        .map_err(|error| error.to_string())?;

    if let Some(character) = character {
        return Ok(character.to_string());
    }

    let name = reference.xml10_content();

    match resolve_predefined_entity(&name) {
        Some(text) => Ok(text.to_string()),
        None => Err(format!("&{name}; doesn't exist")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    const OPENING: &str = "<?xml version='1.0'?><stream:stream to='eve-rs' version='1.0' \
        xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>";

    async fn read_all(input: &str) -> Result<Vec<Received>, String> {
        let mut reader = StanzaReader::new(input.as_bytes());
        let mut all = Vec::new();

        loop {
            let received = reader.next().await?;

            if received == Received::Closed {
                return Ok(all);
            }

            all.push(received);
        }
    }

    #[tokio::test]
    async fn messages_are_read_from_a_document_that_starts_twice() {
        let input = format!(
            "{OPENING}<auth mechanism='PLAIN'>abc</auth>{OPENING}\
            <iq id='id1' type='set' from='1@eve-rs' ><bind><resource>eveclient</resource></bind>\
            </iq> <presence><show/></presence></stream:stream>"
        );

        let all = read_all(&input).await.unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!(all[0], Received::Started);
        assert_eq!(all[2], Received::Started);

        let Received::Stanza(auth) = &all[1] else {
            panic!("expected a message, got {:?}", all[1]);
        };

        assert_eq!(auth.name, "auth");
        assert_eq!(auth.attribute("mechanism"), "PLAIN");
        assert_eq!(auth.attribute("missing"), "");
        assert_eq!(auth.text, "abc");

        let Received::Stanza(iq) = &all[3] else {
            panic!("expected a message, got {:?}", all[3]);
        };

        let resource = iq.child("bind").unwrap().child("resource").unwrap();
        assert_eq!(resource.text, "eveclient");
    }

    #[tokio::test]
    async fn escaped_characters_are_read() {
        let input = format!("{OPENING}<body id='&apos;a&apos;'>&lt;b&gt; &amp; &#233; é</body>");
        let all = read_all(&input).await.unwrap();

        let Received::Stanza(body) = &all[1] else {
            panic!("expected a message, got {:?}", all[1]);
        };

        assert_eq!(body.text, "<b> & é é");
        assert_eq!(body.attribute("id"), "'a'");
    }

    #[tokio::test]
    async fn bad_messages_are_refused() {
        // The reader is ahead by up to one buffer of 8 KB
        let long = "a".repeat(LONGEST_STANZA as usize + 10_000);
        let deep = "<a>".repeat(DEEPEST_ELEMENT + 1);

        for bad in ["<a></b>", "<a>&made-up;</a>", "<a b=></a>", &deep] {
            let input = format!("{OPENING}{bad}");
            assert!(read_all(&input).await.is_err(), "{bad}");
        }

        // It's cut off, so it never becomes a message
        let input = format!("{OPENING}<a>{long}</a>");
        assert_eq!(read_all(&input).await, Ok(vec![Received::Started]));
    }

    struct Cut;

    impl AsyncRead for Cut {
        fn poll_read(
            self: Pin<&mut Self>,
            _context: &mut Context,
            _buffer: &mut ReadBuf,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()))
        }
    }

    #[tokio::test]
    async fn a_cut_connection_is_closed() {
        let mut reader = StanzaReader::new(OPENING.as_bytes().chain(Cut));

        assert_eq!(reader.next().await, Ok(Received::Started));
        assert_eq!(reader.next().await, Ok(Received::Closed));
    }

    #[tokio::test]
    async fn the_limit_is_for_each_message() {
        let message = format!("<a>{}</a>", "a".repeat(10_000));
        let input = format!("{OPENING}{}", message.repeat(5));

        assert_eq!(read_all(&input).await.unwrap().len(), 6);
    }
}
