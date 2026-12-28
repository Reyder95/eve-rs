//! CCP's public gateway, which this server stands in for.
//!
//! The client reaches it through the proxy, then speaks TLS, then HTTP/2, then gRPC: a way of
//! calling functions where the path names the function, such as
//! `/eve_public.gateway.Requests/Send`, and the body holds the arguments. No function is built
//! yet, so every call is answered "unimplemented" and logged.

use std::convert::Infallible;
use std::net::SocketAddr;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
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

async fn answer(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = request.uri().path();
    println!("Gateway: UNHANDLED {path}, answered unimplemented");

    Ok(unimplemented())
}

/// A gRPC answer with no body, only the status, which gRPC calls "trailers only".
fn unimplemented() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = StatusCode::OK;

    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    headers.insert("grpc-status", HeaderValue::from_static(UNIMPLEMENTED));
    headers.insert("grpc-message", HeaderValue::from_static("Not built yet"));

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_call_is_answered_unimplemented() {
        let response = unimplemented();
        let headers = response.headers();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(headers[CONTENT_TYPE], "application/grpc");
        assert_eq!(headers["grpc-status"], "12");
    }
}
