//! The proxy the client sends its web requests through, so none of them leave this computer.
//!
//! The launch script tells the client to use it. A request comes in one of two shapes. CONNECT
//! asks for a line to a site, such as "public-gateway.evetech.net:443", which the client then
//! talks TLS over. A plain request names the whole address, such as "http://example.com/page",
//! or only the path when it's meant for this server itself. Only CCP's gateway, which this server
//! stands in for, will get a line. Nothing is ever passed on to anywhere else.

use std::convert::Infallible;
use std::net::SocketAddr;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};

use crate::images;

/// The names of CCP's gateway, which this server answers for.
const GATEWAY_NAMES: [&str; 2] = [
    "public-gateway.evetech.net",
    "dev-public-gateway.evetech.net",
];

/// Where `/resfileserver` sends the client for game files it doesn't have.
const RESOURCES_PATH: &str = "/resfiles/";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    Gateway,
    /// A game file the client doesn't have. Nothing downloads it: the client needs repairing.
    MissingResource,
    /// For this server's pictures, which the proxy answers itself.
    Picture,
    /// A crash report, which the client patch sends here instead of to Sentry. Thrown away.
    CrashReport,
    /// Bound for somewhere other than this computer.
    Blocked,
    /// Meant for this server, which has nothing there.
    NotFound,
}

/// `image_port` is where this server's pictures are.
pub async fn run(listener: TcpListener, image_port: u16) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Proxy: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer, image_port));
    }
}

async fn serve(socket: TcpStream, peer: SocketAddr, image_port: u16) {
    let service = service_fn(move |request| answer(request, image_port));
    let connection = http1::Builder::new().serve_connection(TokioIo::new(socket), service);

    if let Err(error) = connection.await {
        println!("Proxy: the connection from {peer} failed: {error}");
    }
}

async fn answer(
    request: Request<Incoming>,
    image_port: u16,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = request.method();
    let uri = request.uri();
    let decision = decide(method, uri, image_port);

    let (status, text) = match decision {
        Decision::Picture => return Ok(images::picture(uri.path())),
        Decision::CrashReport => {
            let path = uri.path();
            println!("Proxy: {method} {path} is a crash report, thrown away");
            (StatusCode::OK, "{}")
        }
        Decision::Gateway => {
            println!("Proxy: {method} {uri} is for the gateway, which comes in step 1.6d");

            let text = "This server's gateway comes in step 1.6d";
            (StatusCode::BAD_GATEWAY, text)
        }
        Decision::MissingResource => {
            println!("Proxy: {method} {uri} is a game file the client is missing");

            let text = "This game file is missing from the client, and nothing here downloads \
                        it. Repair the client, then start it again";

            (StatusCode::NOT_FOUND, text)
        }
        Decision::Blocked => {
            println!("Proxy: {method} {uri} blocked");

            // A plain request gets an empty answer instead, which the client takes more
            // calmly than an error
            if *method == Method::CONNECT {
                let text = "Blocked: nothing leaves this computer";
                (StatusCode::FORBIDDEN, text)
            } else {
                (StatusCode::NO_CONTENT, "")
            }
        }
        Decision::NotFound => {
            println!("Proxy: {method} {uri} not found");
            (StatusCode::NOT_FOUND, "Nothing here")
        }
    };

    let mut response = Response::new(Full::new(Bytes::from(text)));
    *response.status_mut() = status;
    Ok(response)
}

/// What to do with a request, from its method and where it's going.
pub fn decide(method: &Method, uri: &Uri, image_port: u16) -> Decision {
    let host = match uri.host() {
        Some(host) => host.to_ascii_lowercase(),
        None => String::new(),
    };

    if *method == Method::CONNECT {
        if GATEWAY_NAMES.contains(&host.as_str()) {
            return Decision::Gateway;
        }

        return Decision::Blocked;
    }

    // No host means the request is for this server. The client also sends requests for this
    // computer through the proxy, with its address in them
    if !host.is_empty() && !is_this_computer(&host) {
        return Decision::Blocked;
    }

    if !host.is_empty() && uri.port_u16() == Some(image_port) {
        return Decision::Picture;
    }

    if uri.path().starts_with(RESOURCES_PATH) {
        return Decision::MissingResource;
    }

    if is_crash_report(uri.path()) {
        return Decision::CrashReport;
    }

    Decision::NotFound
}

/// Sentry's addresses for crash reports: "/api/", a project number, then the kind of report.
fn is_crash_report(path: &str) -> bool {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();

    if parts.len() != 3 || parts[0] != "api" {
        return false;
    }

    let project_is_a_number = !parts[1].is_empty() && parts[1].chars().all(|c| c.is_ascii_digit());
    let kind = parts[2];

    project_is_a_number && (kind == "minidump" || kind == "store" || kind == "envelope")
}

fn is_this_computer(host: &str) -> bool {
    host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]"
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const IMAGE_PORT: u16 = 26001;

    fn decided(method: Method, address: &str) -> Decision {
        let uri: Uri = address.parse().unwrap();
        decide(&method, &uri, IMAGE_PORT)
    }

    #[test]
    fn only_the_gateway_gets_a_line() {
        assert_eq!(
            decided(Method::CONNECT, "public-gateway.evetech.net:443"),
            Decision::Gateway
        );

        assert_eq!(
            decided(Method::CONNECT, "Dev-Public-Gateway.EveTech.net:443"),
            Decision::Gateway
        );

        for address in [
            "sentry.io:443",
            "api.ipify.org:443",
            "evetech.net:443",
            "public-gateway.evetech.net.example.com:443",
            "127.0.0.1:26000",
        ] {
            let decision = decided(Method::CONNECT, address);
            assert_eq!(decision, Decision::Blocked, "{address}");
        }
    }

    #[test]
    fn plain_requests_for_anywhere_else_are_blocked() {
        for address in [
            "http://example.com/",
            "http://binaries.eveonline.com/resfiles/ab/cd",
            "http://public-gateway.evetech.net/",
            "http://10.0.0.1/resfiles/ab",
        ] {
            let decision = decided(Method::GET, address);
            assert_eq!(decision, Decision::Blocked, "{address}");
        }
    }

    #[test]
    fn missing_game_files_are_not_found_whichever_way_they_are_asked() {
        assert_eq!(
            decided(Method::GET, "/resfiles/ab/cd"),
            Decision::MissingResource
        );

        assert_eq!(
            decided(Method::GET, "http://127.0.0.1:26002/resfiles/ab/cd"),
            Decision::MissingResource
        );

        assert_eq!(
            decided(Method::GET, "http://localhost:26002/resfiles/ab/cd"),
            Decision::MissingResource
        );
    }

    #[test]
    fn anything_else_for_this_server_is_not_found() {
        assert_eq!(decided(Method::GET, "/"), Decision::NotFound);
        assert_eq!(decided(Method::POST, "/api/1/settings"), Decision::NotFound);
        assert_eq!(decided(Method::POST, "/api/one/store"), Decision::NotFound);

        assert_eq!(
            decided(Method::GET, "http://127.0.0.1:26005/"),
            Decision::NotFound
        );
    }

    #[test]
    fn crash_reports_are_thrown_away_here() {
        // Where the client patch sends its crash dumps
        let minidump = "/api/1/minidump/?offline=000000000000000000000000000000000000";
        assert_eq!(decided(Method::POST, minidump), Decision::CrashReport);

        assert_eq!(
            decided(Method::POST, "http://127.0.0.1:26002/api/1434648/envelope/"),
            Decision::CrashReport
        );

        assert_eq!(
            decided(Method::POST, "https://sentry.io/api/1434648/store/"),
            Decision::Blocked
        );
    }

    #[test]
    fn pictures_from_this_computer_are_answered_here() {
        assert_eq!(
            decided(Method::GET, "http://127.0.0.1:26001/Character/1_64.jpg"),
            Decision::Picture
        );

        assert_eq!(
            decided(Method::GET, "http://example.com:26001/Character/1_64.jpg"),
            Decision::Blocked
        );
    }

    /// Sends one request to a proxy on a free port, and gives the first line of the answer.
    async fn status_line(request: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(run(listener, IMAGE_PORT));

        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();

        let mut answer = vec![0; 1024];
        let count = stream.read(&mut answer).await.unwrap();
        let text = String::from_utf8_lossy(&answer[..count]).to_string();

        match text.split_once("\r\n") {
            Some((first, _)) => first.to_string(),
            None => text,
        }
    }

    #[tokio::test]
    async fn the_answers_go_back_over_the_wire() {
        let blocked = "CONNECT sentry.io:443 HTTP/1.1\r\nHost: sentry.io:443\r\n\r\n";
        assert_eq!(status_line(blocked).await, "HTTP/1.1 403 Forbidden");

        let resource = "GET /resfiles/ab/cd HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(status_line(resource).await, "HTTP/1.1 404 Not Found");

        let outside = "GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n";
        assert_eq!(status_line(outside).await, "HTTP/1.1 204 No Content");

        let picture = "GET http://127.0.0.1:26001/Character/1_64.jpg HTTP/1.1\r\n\
                       Host: 127.0.0.1:26001\r\n\r\n";

        assert_eq!(status_line(picture).await, "HTTP/1.1 404 Not Found");
    }
}
