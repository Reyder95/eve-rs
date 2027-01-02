//! CCP's public gateway, which this server stands in for.
//!
//! The client reaches it through the proxy, then speaks TLS, then HTTP/2, then gRPC: a way of
//! calling functions where the path names the function, such as
//! `/eve_public.gateway.Requests/Send`, and the body holds the arguments. The client's three
//! long-lived lines are kept open. Only the requests line is answered, and `requests.rs` has
//! the answers. Any other call is answered "unimplemented" and logged.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_rustls::TlsAcceptor;

use super::requests;
use crate::client::Server;

/// gRPC's answer for a function the server doesn't have.
const UNIMPLEMENTED: &str = "12";

pub async fn run(listener: TcpListener, acceptor: TlsAcceptor, server: Arc<Server>) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Gateway: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer, acceptor.clone(), server.clone()));
    }
}

async fn serve(socket: TcpStream, peer: SocketAddr, acceptor: TlsAcceptor, server: Arc<Server>) {
    let stream = match acceptor.accept(socket).await {
        Ok(stream) => stream,
        Err(error) => {
            println!("Gateway: the TLS handshake with {peer} failed: {error}");
            return;
        }
    };

    let service = service_fn(move |request| answer(request, server.clone()));
    let builder = http2::Builder::new(TokioExecutor::new());
    let connection = builder.serve_connection(TokioIo::new(stream), service);

    if let Err(error) = connection.await {
        println!("Gateway: the connection from {peer} failed: {error}");
    }
}

async fn answer(
    request: Request<Incoming>,
    server: Arc<Server>,
) -> Result<Response<Reply>, Infallible> {
    let path = request.uri().path().to_string();
    let body = request.into_body();

    match decide(&path) {
        Line::Notices => {
            println!("Gateway: {path} opened, no notices to send");
            tokio::spawn(throw_away(body));
            Ok(kept_open(Reply::Silent))
        }
        Line::Events => {
            println!("Gateway: {path} opened, received events are discarded");
            tokio::spawn(throw_away(body));
            Ok(kept_open(Reply::Silent))
        }
        Line::Requests => {
            println!("Gateway: {path} opened");
            let (sender, receiver) = mpsc::unbounded_channel();
            tokio::spawn(read_requests(body, sender, server));
            Ok(kept_open(Reply::Answers(receiver)))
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
    let mut response = Response::new(Reply::Finished);
    *response.status_mut() = StatusCode::OK;

    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    headers.insert("grpc-status", HeaderValue::from_static(UNIMPLEMENTED));
    headers.insert("grpc-message", HeaderValue::from_static("Not implemented"));

    response
}

/// The start of a gRPC answer that never finishes, so the line stays open. Its status would
/// come at the end.
fn kept_open(reply: Reply) -> Response<Reply> {
    let mut response = Response::new(reply);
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

/// Reads the client's requests until it closes the line. The answers go to `answers`.
async fn read_requests(mut body: Incoming, answers: UnboundedSender<Bytes>, server: Arc<Server>) {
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
            let end = MESSAGE_HEADER + length;

            if let Some(answer) = answer_request(&received[MESSAGE_HEADER..end], &server) {
                // Sending only fails once the line has closed, when nobody is waiting for it
                let _ = answers.send(framed(&answer));
            }

            received.drain(..end);
        }
    }
}

/// A request that isn't handled is logged and not answered, so the client waits until it
/// gives up.
fn answer_request(message: &[u8], server: &Server) -> Option<Vec<u8>> {
    let request = match requests::Request::read(message) {
        Some(request) => request,
        None => {
            println!(
                "Gateway: couldn't read a request of {} bytes",
                message.len()
            );
            return None;
        }
    };

    let answer = request.answer(server);

    if answer.is_none() {
        println!("Gateway: UNHANDLED request {}, not answered", request.name);
    }

    answer
}

/// A message with its gRPC header in front, not compressed.
fn framed(message: &[u8]) -> Bytes {
    let length = message.len() as u32;

    let mut framed = vec![0];
    framed.extend_from_slice(&length.to_be_bytes());
    framed.extend_from_slice(message);

    Bytes::from(framed)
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

/// An answer's body. The last two never end, which keeps the line open until the client closes
/// it.
pub enum Reply {
    /// Nothing, and the answer is complete.
    Finished,
    /// Nothing.
    Silent,
    /// The answers to requests, sent as they come.
    Answers(UnboundedReceiver<Bytes>),
}

impl Body for Reply {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Reply::Finished => Poll::Ready(None),
            Reply::Silent => Poll::Pending,
            Reply::Answers(receiver) => match receiver.poll_recv(context) {
                Poll::Ready(Some(answer)) => Poll::Ready(Some(Ok(Frame::data(answer)))),
                Poll::Ready(None) => Poll::Pending,
                Poll::Pending => Poll::Pending,
            },
        }
    }

    // Tells HTTP/2 a finished answer is finished with its headers, as "trailers only" needs
    fn is_end_stream(&self) -> bool {
        match self {
            Reply::Finished => true,
            Reply::Silent => false,
            Reply::Answers(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::server;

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

        let response = kept_open(Reply::Silent);
        assert!(response.headers().get("grpc-status").is_none());
        assert!(!response.body().is_end_stream());

        let mut reply = Reply::Silent;
        let mut context = Context::from_waker(std::task::Waker::noop());
        assert!(Pin::new(&mut reply).poll_frame(&mut context).is_pending());
    }

    #[test]
    fn answers_are_sent_and_the_line_stays_open() {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut reply = Reply::Answers(receiver);
        let mut context = Context::from_waker(std::task::Waker::noop());

        assert!(Pin::new(&mut reply).poll_frame(&mut context).is_pending());

        sender.send(framed(b"abc")).unwrap();

        match Pin::new(&mut reply).poll_frame(&mut context) {
            Poll::Ready(Some(Ok(frame))) => {
                let data = frame.into_data().unwrap();
                assert_eq!(&data[..], b"\x00\x00\x00\x00\x03abc");
            }
            _ => panic!("the answer wasn't sent"),
        }

        drop(sender);
        assert!(Pin::new(&mut reply).poll_frame(&mut context).is_pending());
    }

    #[test]
    fn only_requests_that_are_handled_are_answered() {
        let server = server();
        let unknown = requests::tests::envelope("eve_public.made.up.GetRequest", b"");

        assert!(answer_request(&requests::tests::skin_request(), &server).is_some());
        assert_eq!(answer_request(&unknown, &server), None);
        assert_eq!(answer_request(&[0xff; 11], &server), None);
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
