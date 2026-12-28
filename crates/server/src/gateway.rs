//! CCP's public gateway, which this server stands in for.
//!
//! The client reaches it through the proxy, then speaks TLS, then HTTP/2, then gRPC: a way of
//! calling functions where the path names the function, such as
//! `/eve_public.gateway.Requests/Send`, and the body holds the arguments. No function is built
//! yet. The client's three long-lived lines are kept open with nothing said on them, and any
//! other call is answered "unimplemented". Both are logged.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

/// gRPC's answer for a function the server doesn't have.
const UNIMPLEMENTED: &str = "12";

pub async fn run(listener: TcpListener, acceptor: TlsAcceptor) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Gateway: couldn't accept a connection: {error}");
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
            println!("Gateway: the TLS handshake with {peer} failed: {error}");
            return;
        }
    };

    let service = service_fn(answer);
    let builder = http2::Builder::new(TokioExecutor::new());
    let connection = builder.serve_connection(TokioIo::new(stream), service);

    if let Err(error) = connection.await {
        println!("Gateway: the connection from {peer} failed: {error}");
    }
}

async fn answer(request: Request<Incoming>) -> Result<Response<Reply>, Infallible> {
    let path = request.uri().path().to_string();
    let body = request.into_body();

    match decide(&path) {
        Line::Notices => {
            println!("Gateway: {path} opened, and kept open with no news");
            tokio::spawn(throw_away(body));
            Ok(kept_open())
        }
        Line::Events => {
            println!("Gateway: {path} opened, and the events sent on it are thrown away");
            tokio::spawn(throw_away(body));
            Ok(kept_open())
        }
        Line::Requests => {
            println!("Gateway: {path} opened");
            tokio::spawn(read_requests(body));
            Ok(kept_open())
        }
        Line::Unknown => {
            println!("Gateway: UNHANDLED {path}, answered unimplemented");
            Ok(unimplemented())
        }
    }
}

/// The client's long-lived lines, which it keeps open for as long as it runs. Closing one only
/// has the client open it again at once.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Line {
    /// News from the server, such as a skin changing. There's none yet.
    Notices,
    /// What the client did, sent for CCP's statistics.
    Events,
    /// The client's requests, many kinds over the one line.
    Requests,
    Unknown,
}

fn decide(path: &str) -> Line {
    match path {
        "/eve_public.gateway.Notices/Consume" => Line::Notices,
        "/eve_public.gateway.Events/Publish" => Line::Events,
        "/eve_public.gateway.Requests/Send" => Line::Requests,
        _ => Line::Unknown,
    }
}

/// A gRPC answer with no body, only the status, which gRPC calls "trailers only".
fn unimplemented() -> Response<Reply> {
    let mut response = Response::new(Reply { stays_open: false });
    *response.status_mut() = StatusCode::OK;

    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    headers.insert("grpc-status", HeaderValue::from_static(UNIMPLEMENTED));
    headers.insert("grpc-message", HeaderValue::from_static("Not built yet"));

    response
}

/// The start of a gRPC answer that never finishes, so the line stays open. Its status would
/// come at the end.
fn kept_open() -> Response<Reply> {
    let mut response = Response::new(Reply { stays_open: true });
    *response.status_mut() = StatusCode::OK;

    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));

    response
}

/// Reads what the client sends until it closes the line. Reading it, even to throw it away,
/// keeps the line moving: HTTP/2 stops a sender whose last messages haven't been read.
async fn throw_away(mut body: Incoming) {
    loop {
        match body.frame().await {
            Some(Ok(_)) => {}
            Some(Err(_)) => return,
            None => return,
        }
    }
}

/// Reads the client's requests until it closes the line, logging each one. They aren't
/// answered yet, so the client waits on them.
async fn read_requests(mut body: Incoming) {
    let mut received = Vec::new();

    loop {
        let frame = match body.frame().await {
            Some(Ok(frame)) => frame,
            Some(Err(_)) => return,
            None => return,
        };

        let data = match frame.into_data() {
            Ok(data) => data,
            Err(_) => continue,
        };

        received.extend_from_slice(&data);

        while let Some(length) = message_length(&received) {
            println!("Gateway: UNHANDLED request of {length} bytes on Requests/Send, not answered");
            received.drain(..MESSAGE_HEADER + length);
        }
    }
}

/// Each gRPC message starts with a byte saying whether it's compressed, then its length in
/// 4 bytes, biggest first.
const MESSAGE_HEADER: usize = 5;

/// The length of the first message in `received`, once all of it has come.
fn message_length(received: &[u8]) -> Option<usize> {
    if received.len() < MESSAGE_HEADER {
        return None;
    }

    let length_bytes = [received[1], received[2], received[3], received[4]];
    let length = u32::from_be_bytes(length_bytes) as usize;

    if received.len() < MESSAGE_HEADER + length {
        return None;
    }

    Some(length)
}

/// An answer's body: nothing, then either the end or never anything, which keeps the line open
/// until the client closes it.
pub struct Reply {
    stays_open: bool,
}

impl Body for Reply {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.stays_open {
            Poll::Pending
        } else {
            Poll::Ready(None)
        }
    }

    // Tells HTTP/2 a finished answer is finished with its headers, as "trailers only" needs
    fn is_end_stream(&self) -> bool {
        !self.stays_open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_calls_are_answered_unimplemented() {
        let response = unimplemented();
        let headers = response.headers();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(headers[CONTENT_TYPE], "application/grpc");
        assert_eq!(headers["grpc-status"], "12");
        assert!(response.body().is_end_stream());
    }

    #[test]
    fn the_long_lived_lines_are_kept_open() {
        assert_eq!(decide("/eve_public.gateway.Notices/Consume"), Line::Notices);
        assert_eq!(decide("/eve_public.gateway.Events/Publish"), Line::Events);
        assert_eq!(decide("/eve_public.gateway.Requests/Send"), Line::Requests);
        assert_eq!(decide("/eve_public.gateway.Requests/Ping"), Line::Unknown);

        let response = kept_open();
        assert!(response.headers().get("grpc-status").is_none());
        assert!(!response.body().is_end_stream());

        let mut reply = Reply { stays_open: true };
        let mut context = Context::from_waker(std::task::Waker::noop());
        assert!(Pin::new(&mut reply).poll_frame(&mut context).is_pending());
    }

    #[test]
    fn a_message_is_counted_once_all_of_it_has_come() {
        assert_eq!(message_length(&[0, 0, 0]), None);
        assert_eq!(message_length(&[0, 0, 0, 0, 3, 1, 2]), None);
        assert_eq!(message_length(&[0, 0, 0, 0, 3, 1, 2, 3]), Some(3));
        assert_eq!(message_length(&[0, 0, 0, 0, 0]), Some(0));
        assert_eq!(message_length(&[0, 0, 0, 1, 0]), None);
    }
}
