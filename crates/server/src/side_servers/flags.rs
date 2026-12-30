//! Feature flags: which of CCP's features are switched on.
//!
//! The client asks a service called LaunchDarkly, which the client patch points at
//! `https://localhost` instead. This server answers that nothing is switched on, so the client
//! uses its own built-in choice for every feature. The usage reports it sends back are thrown
//! away.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

use crate::text;

/// No flags. Every feature keeps the client's own choice.
const NO_FLAGS: &str = "{}";

/// How the flags are sent when the line stays open: one "put" with all of them.
const NO_FLAGS_STREAM: &str = "event: put\ndata: {}\n\n";

/// Where the client asks for the flags once, and where it keeps a line open for changes.
const FLAG_PATHS: [&str; 4] = [
    "flags",
    "msdk/evalx/contexts",
    "msdk/evalx/context",
    "sdk/latest-all",
];

const FLAG_STREAM_PATHS: [&str; 5] = ["meval", "eval", "mping", "ping", "all"];

/// Where the client sends what it did with the flags.
const REPORT_PATHS: [&str; 4] = ["events/bulk", "mobile", "bulk", "diagnostic"];

/// How much of a path goes in the log. The client puts its details in some of them.
const SHOWN_CHARACTERS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    Flags,
    /// The flags, then the line stays open for changes, which never come. Closing it would
    /// only have the client ask again.
    FlagStream,
    /// What the client did with the flags. Thrown away.
    Report,
    /// The client checking it may send a request before it sends it.
    Preflight,
    NotFound,
}

pub async fn run(listener: TcpListener, acceptor: TlsAcceptor) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Flags: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer, acceptor.clone()));
    }
}

async fn serve(socket: TcpStream, peer: SocketAddr, acceptor: TlsAcceptor) {
    let stream = match acceptor.accept(socket).await {
        Ok(stream) => stream,
        Err(error) => {
            println!("Flags: the TLS handshake with {peer} failed: {error}");
            return;
        }
    };

    let service = service_fn(answer);
    let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);

    if let Err(error) = connection.await {
        println!("Flags: the connection from {peer} failed: {error}");
    }
}

async fn answer(request: Request<Incoming>) -> Result<Response<Reply>, Infallible> {
    let method = request.method();
    let path = request.uri().path();

    let accept = match request.headers().get(ACCEPT) {
        Some(accept) => String::from_utf8_lossy(accept.as_bytes()).to_string(),
        None => String::new(),
    };

    let answer = decide(method, path, &accept);
    let shown = text::shorten(path, SHOWN_CHARACTERS);

    let (status, reply, content_type) = match answer {
        Answer::Flags => {
            println!("Flags: {method} {shown} answered with no flags");
            (StatusCode::OK, Reply::all(NO_FLAGS), "application/json")
        }
        Answer::FlagStream => {
            println!("Flags: {method} {shown} answered with no flags, connection kept open");

            let reply = Reply::kept_open(NO_FLAGS_STREAM);
            (StatusCode::OK, reply, "text/event-stream")
        }
        Answer::Report => {
            println!("Flags: {method} {shown} discarded");
            (StatusCode::ACCEPTED, Reply::all(""), "text/plain")
        }
        Answer::Preflight => (StatusCode::NO_CONTENT, Reply::all(""), "text/plain"),
        Answer::NotFound => {
            println!("Flags: {method} {shown} not found");
            (StatusCode::NOT_FOUND, Reply::all(""), "text/plain")
        }
    };

    let mut response = Response::new(reply);
    *response.status_mut() = status;

    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));

    Ok(response)
}

/// What to answer, from the method, the path and what the client says it accepts. The patch
/// pads each address with slashes to keep its length, so a path can start with several.
pub fn decide(method: &Method, path: &str, accept: &str) -> Answer {
    let route = path.trim_start_matches('/');
    let method = method.as_str();

    if method == "OPTIONS" {
        return Answer::Preflight;
    }

    if method == "POST" {
        for prefix in REPORT_PATHS {
            if is_under(route, prefix) {
                return Answer::Report;
            }
        }

        return Answer::NotFound;
    }

    // REPORT is how the client asks with its details in the body instead of the path
    if method != "GET" && method != "REPORT" {
        return Answer::NotFound;
    }

    for prefix in FLAG_STREAM_PATHS {
        if is_under(route, prefix) {
            return Answer::FlagStream;
        }
    }

    for prefix in FLAG_PATHS {
        if is_under(route, prefix) {
            if accept.contains("text/event-stream") {
                return Answer::FlagStream;
            }

            return Answer::Flags;
        }
    }

    Answer::NotFound
}

/// Whether `route` is `prefix` or something inside it, so "eval" doesn't match "evaluate".
fn is_under(route: &str, prefix: &str) -> bool {
    route == prefix || route.starts_with(&format!("{prefix}/"))
}

/// A reply's body: sent all at once, or its first part then the line kept open.
pub struct Reply {
    first: Option<Bytes>,
    stays_open: bool,
}

impl Reply {
    fn all(text: &'static str) -> Reply {
        Reply {
            first: Some(Bytes::from(text)),
            stays_open: false,
        }
    }

    fn kept_open(text: &'static str) -> Reply {
        Reply {
            first: Some(Bytes::from(text)),
            stays_open: true,
        }
    }
}

impl Body for Reply {
    type Data = Bytes;
    type Error = Infallible;

    // Asked for the next part, it gives the first, then either nothing more or never anything,
    // which keeps the line open until the client closes it
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.first.take() {
            Some(first) => Poll::Ready(Some(Ok(Frame::data(first)))),
            None => {
                if self.stays_open {
                    Poll::Pending
                } else {
                    Poll::Ready(None)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decided(method: &str, path: &str) -> Answer {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        decide(&method, path, "*/*")
    }

    #[test]
    fn the_flags_are_answered_however_they_are_asked_for() {
        assert_eq!(
            decided("GET", "/msdk/evalx/contexts/eyJraW5kIjoidXNlciJ9"),
            Answer::Flags
        );

        assert_eq!(decided("REPORT", "/msdk/evalx/context"), Answer::Flags);
        assert_eq!(decided("GET", "/sdk/latest-all"), Answer::Flags);
        assert_eq!(decided("GET", "/meval/eyJraW5k"), Answer::FlagStream);
        assert_eq!(decided("GET", "/eval/abc/def"), Answer::FlagStream);
    }

    #[test]
    fn the_patchs_extra_slashes_are_ignored() {
        assert_eq!(
            decided("GET", "///////////////msdk/evalx/contexts/abc"),
            Answer::Flags
        );
    }

    #[test]
    fn asking_for_a_stream_gets_one() {
        let method = Method::GET;

        assert_eq!(
            decide(&method, "/msdk/evalx/contexts/abc", "text/event-stream"),
            Answer::FlagStream
        );
    }

    #[test]
    fn reports_are_thrown_away() {
        assert_eq!(decided("POST", "/mobile/events/bulk"), Answer::Report);
        assert_eq!(decided("POST", "/events/bulk/abc"), Answer::Report);
        assert_eq!(decided("POST", "/diagnostic"), Answer::Report);
        assert_eq!(decided("OPTIONS", "/mobile"), Answer::Preflight);
    }

    #[test]
    fn anything_else_is_not_found() {
        assert_eq!(decided("GET", "/"), Answer::NotFound);
        assert_eq!(decided("GET", "/evaluate"), Answer::NotFound);
        assert_eq!(decided("POST", "/msdk/evalx/contexts"), Answer::NotFound);
        assert_eq!(decided("DELETE", "/flags"), Answer::NotFound);
    }

    #[test]
    fn a_kept_open_reply_sends_its_first_part_and_then_waits() {
        let mut reply = Reply::kept_open(NO_FLAGS_STREAM);
        let waker = std::task::Waker::noop();
        let mut context = Context::from_waker(waker);

        let first = Pin::new(&mut reply).poll_frame(&mut context);

        match first {
            Poll::Ready(Some(Ok(frame))) => {
                assert_eq!(frame.into_data().unwrap(), Bytes::from(NO_FLAGS_STREAM))
            }
            _ => panic!("expected the first part"),
        }

        assert!(Pin::new(&mut reply).poll_frame(&mut context).is_pending());
    }
}
