//! Pictures: character portraits, corporation and alliance logos, and item icons.
//!
//! The client asks for them by a path such as "/Character/140000508_512.jpg". This server has
//! none yet, so each one is "not found" and the client shows a blank picture in its place. The
//! log says which were asked for.

use std::convert::Infallible;
use std::net::SocketAddr;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};

pub async fn run(listener: TcpListener) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Images: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer));
    }
}

async fn serve(socket: TcpStream, peer: SocketAddr) {
    let service = service_fn(answer);
    let connection = http1::Builder::new().serve_connection(TokioIo::new(socket), service);

    if let Err(error) = connection.await {
        println!("Images: the connection from {peer} failed: {error}");
    }
}

async fn answer(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    Ok(picture(request.uri().path()))
}

/// The proxy uses this too, when the client asks for a picture through it.
pub fn picture(path: &str) -> Response<Full<Bytes>> {
    println!("Images: {path} not found");

    let mut response = Response::new(Full::new(Bytes::from("No picture here yet")));
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_is_not_found_for_now() {
        let response = picture("/Character/140000508_512.jpg");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
