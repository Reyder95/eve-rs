//! Pictures: character portraits, corporation and alliance logos, and item icons.
//!
//! The client asks for them by a path such as "/Character/140000508_512.jpg". This server only has
//! portraits. The rest are "not found", which the log shows, and the client uses a blank picture.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};

use crate::characters::portraits;
use crate::client::Server;

pub async fn run(listener: TcpListener, server: Arc<Server>) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Images: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer, server.clone()));
    }
}

async fn serve(socket: TcpStream, peer: SocketAddr, server: Arc<Server>) {
    let service = service_fn(move |request| answer(request, server.clone()));
    let connection = http1::Builder::new().serve_connection(TokioIo::new(socket), service);

    if let Err(error) = connection.await {
        println!("Images: the connection from {peer} failed: {error}");
    }
}

async fn answer(
    request: Request<Incoming>,
    server: Arc<Server>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    Ok(picture(request.uri().path(), &server))
}

/// The proxy uses this too, when the client asks for a picture through it.
pub fn picture(path: &str, server: &Server) -> Response<Full<Bytes>> {
    let portrait = match portrait_owner(path) {
        Some(character_id) => find_portrait(character_id, server),
        None => None,
    };

    let portrait = match portrait {
        Some(portrait) => portrait,
        None => {
            println!("Images: {path} not found");

            let mut response = Response::new(Full::new(Bytes::from("Picture not found")));
            *response.status_mut() = StatusCode::NOT_FOUND;
            return response;
        }
    };

    let mut response = Response::new(Full::new(Bytes::from(portrait)));
    let jpeg = HeaderValue::from_static("image/jpeg");

    // The client ignores pictures without this
    response.headers_mut().insert(CONTENT_TYPE, jpeg);
    response
}

/// Whose portrait a path is for. The size after the ID is left out, since the client shrinks a
/// larger picture by itself.
fn portrait_owner(path: &str) -> Option<i64> {
    let name = path.strip_prefix("/Character/")?;
    let (character_id, _) = name.split_once('_')?;

    character_id.parse().ok()
}

fn find_portrait(character_id: i64, server: &Server) -> Option<Vec<u8>> {
    match portraits::find(&server.lock_database(), character_id) {
        Ok(portrait) => portrait,
        Err(error) => {
            println!("Images: couldn't load the portrait of {character_id}: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::{ACCOUNT_ID, create_character, server};
    use http_body_util::BodyExt;

    #[tokio::test]
    async fn a_saved_portrait_is_found_in_every_size() {
        let server = server();
        let bob = create_character(&server.lock_database(), ACCOUNT_ID, "Bob");

        portraits::save(&server.lock_database(), bob, b"picture").unwrap();

        for size in [32, 512] {
            let response = picture(&format!("/Character/{bob}_{size}.jpg"), &server);

            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CONTENT_TYPE], "image/jpeg");

            let body = response.into_body().collect().await.unwrap();
            assert_eq!(body.to_bytes(), "picture");
        }
    }

    #[test]
    fn other_pictures_are_not_found() {
        let paths = [
            "/Character/140000508_512.jpg",
            "/Character/None_512.jpg",
            "/Corporation/1000172_64.png",
        ];

        for path in paths {
            assert_eq!(picture(path, &server()).status(), StatusCode::NOT_FOUND);
        }
    }
}
