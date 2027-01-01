//! The proxy the client sends its web requests through, so none of them leave this computer.
//!
//! The launch script tells the client to use it. A request comes in one of two shapes. CONNECT
//! asks for a line to a site, such as "public-gateway.evetech.net:443", which the client then
//! talks TLS over. A plain request names the whole address, such as "http://example.com/page",
//! or only the path when it's meant for this server itself. Only CCP's gateway, which this server
//! stands in for, will get a line, and it always goes to this server's own gateway. Nothing is
//! ever passed on to anywhere else.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::io;
use tokio::net::{TcpListener, TcpStream};

use crate::client::Server;
use crate::launcher;
use crate::side_servers::images;

/// The server, once every port is open. Until then it's empty.
pub type Started = Arc<OnceLock<Arc<Server>>>;

/// The names of CCP's gateway, which this server answers for.
const GATEWAY_NAMES: [&str; 2] = [
    "public-gateway.evetech.net",
    "dev-public-gateway.evetech.net",
];

/// Where `/resfileserver` sends the client for game files it doesn't have.
const RESOURCES_PATH: &str = "/resfiles/";

/// Where the start tool asks whether the server is up.
const HEALTH_PATH: &str = "/health";

/// The answer to everything until the server is up. The start tool looks for this exact text.
const STARTING: &str = "starting";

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
    /// Whether the server is up. A yes means every port is open.
    Health,
    /// From the launcher, about accounts and characters.
    Launcher,
    /// Meant for this server, which has nothing there.
    NotFound,
}

/// `image_port` is where this server's pictures are, and `gateway` where its gateway is.
pub async fn run(listener: TcpListener, image_port: u16, gateway: SocketAddr, started: Started) {
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                println!("Proxy: couldn't accept a connection: {error}");
                continue;
            }
        };

        tokio::spawn(serve(socket, peer, image_port, gateway, started.clone()));
    }
}

async fn serve(
    socket: TcpStream,
    peer: SocketAddr,
    image_port: u16,
    gateway: SocketAddr,
    started: Started,
) {
    let service = service_fn(move |request| answer(request, image_port, gateway, started.clone()));

    // Upgrades are what let a CONNECT become a line of its own once it's answered
    let connection = http1::Builder::new()
        .serve_connection(TokioIo::new(socket), service)
        .with_upgrades();

    if let Err(error) = connection.await {
        println!("Proxy: the connection from {peer} failed: {error}");
    }
}

async fn answer(
    request: Request<Incoming>,
    image_port: u16,
    gateway: SocketAddr,
    started: Started,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let server = match started.get() {
        Some(server) => server,
        None => {
            let mut response = Response::new(Full::new(Bytes::from(STARTING)));
            *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
            return Ok(response);
        }
    };

    let method = request.method();
    let uri = request.uri();
    let decision = decide(method, uri, image_port);

    let (status, text) = match decision {
        Decision::Picture => return Ok(images::picture(uri.path(), server)),
        Decision::Launcher => return Ok(launcher::answer(request, server).await),
        Decision::CrashReport => {
            let path = uri.path();
            println!("Proxy: {method} {path} crash report discarded");
            (StatusCode::OK, "{}")
        }
        Decision::Gateway => match TcpStream::connect(gateway).await {
            Ok(gateway_line) => {
                println!("Proxy: {method} {uri} connected to the gateway");
                tokio::spawn(tunnel(request, gateway_line));
                (StatusCode::OK, "")
            }
            Err(error) => {
                println!("Proxy: {method} {uri} couldn't reach the gateway at {gateway}: {error}");

                let text = "The gateway is off";
                (StatusCode::BAD_GATEWAY, text)
            }
        },
        Decision::MissingResource => {
            println!("Proxy: {method} {uri} game file missing from the client");

            let text = "This game file is missing from the client. \
                        Repair the client, then start it again";

            (StatusCode::NOT_FOUND, text)
        }
        Decision::Blocked => {
            println!("Proxy: {method} {uri} blocked");

            // A plain request gets an empty answer instead, which the client takes more
            // calmly than an error
            if *method == Method::CONNECT {
                let text = "Blocked";
                (StatusCode::FORBIDDEN, text)
            } else {
                (StatusCode::NO_CONTENT, "")
            }
        }
        // Not logged, since the start tool asks every half second while it waits
        Decision::Health => (StatusCode::OK, "ok"),
        Decision::NotFound => {
            println!("Proxy: {method} {uri} not found");
            (StatusCode::NOT_FOUND, "Not found")
        }
    };

    let mut response = Response::new(Full::new(Bytes::from(text)));
    *response.status_mut() = status;
    Ok(response)
}

/// Once the client has been told yes, joins its line to the gateway's and copies what comes
/// down each one to the other, until either side closes.
async fn tunnel(request: Request<Incoming>, mut gateway_line: TcpStream) {
    let upgraded = match hyper::upgrade::on(request).await {
        Ok(upgraded) => upgraded,
        Err(error) => {
            println!("Proxy: couldn't open the gateway connection: {error}");
            return;
        }
    };

    let mut client_line = TokioIo::new(upgraded);

    if let Err(error) = io::copy_bidirectional(&mut client_line, &mut gateway_line).await {
        println!("Proxy: the gateway connection failed: {error}");
    }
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

    if *method == Method::GET && uri.path() == HEALTH_PATH {
        return Decision::Health;
    }

    if uri.path().starts_with(launcher::PATH) {
        return Decision::Launcher;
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
    use crate::services::tests::server;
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
    fn the_health_check_is_only_for_this_computer() {
        assert_eq!(decided(Method::GET, "/health"), Decision::Health);

        assert_eq!(
            decided(Method::GET, "http://127.0.0.1:26002/health"),
            Decision::Health
        );

        assert_eq!(decided(Method::POST, "/health"), Decision::NotFound);
        assert_eq!(decided(Method::GET, "/health/more"), Decision::NotFound);

        assert_eq!(
            decided(Method::GET, "http://example.com/health"),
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

    const GATEWAY_CONNECT: &str = "CONNECT public-gateway.evetech.net:443 HTTP/1.1\r\n\
                                   Host: public-gateway.evetech.net:443\r\n\r\n";

    /// Starts a proxy on a free port, sending gateway lines to `gateway`.
    async fn start_proxy(gateway: SocketAddr) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let started = Arc::new(OnceLock::from(Arc::new(server())));
        tokio::spawn(run(listener, IMAGE_PORT, gateway, started));
        address
    }

    #[test]
    fn the_launchers_requests_are_only_for_this_computer() {
        assert_eq!(
            decided(Method::POST, "/launcher/sign-in"),
            Decision::Launcher
        );

        assert_eq!(
            decided(Method::POST, "http://example.com/launcher/sign-in"),
            Decision::Blocked
        );
    }

    #[tokio::test]
    async fn the_launcher_gets_json_back() {
        let proxy = start_proxy(nowhere().await).await;
        let start = "POST /launcher/sign-in HTTP/1.1\r\nHost: 127.0.0.1\r\n";
        let body = "Content-Length: 21\r\n\r\n{\"account\":\"scarlet\"}";

        let mut stream = TcpStream::connect(proxy).await.unwrap();
        let answer = ask(&mut stream, &format!("{start}{body}")).await;

        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        assert!(answer.contains("{\"account\":\"Scarlet\",\"key\":\""));

        // Browsers add where the request came from
        let origin = "Origin: http://example.com\r\n";
        let mut stream = TcpStream::connect(proxy).await.unwrap();
        let answer = ask(&mut stream, &format!("{start}{origin}{body}")).await;

        assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
    }

    #[tokio::test]
    async fn a_launcher_request_has_to_be_a_post_with_short_json() {
        let get = "GET /launcher/server HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(status_line(get).await, "HTTP/1.1 405 Method Not Allowed");

        let start = "POST /launcher/server HTTP/1.1\r\nHost: 127.0.0.1\r\n";

        let not_json = format!("{start}Content-Length: 2\r\n\r\nno");
        assert_eq!(status_line(&not_json).await, "HTTP/1.1 400 Bad Request");

        let long = "a".repeat(5000);
        let too_long = format!("{start}Content-Length: 5000\r\n\r\n{long}");
        assert_eq!(status_line(&too_long).await, "HTTP/1.1 400 Bad Request");
    }

    #[tokio::test]
    async fn it_says_starting_until_the_server_is_up() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let started = Arc::new(OnceLock::new());
        tokio::spawn(run(listener, IMAGE_PORT, nowhere().await, started.clone()));

        let health = "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let mut stream = TcpStream::connect(address).await.unwrap();

        let answer = ask(&mut stream, health).await;
        assert!(answer.starts_with("HTTP/1.1 503 "), "{answer}");
        assert!(answer.ends_with("\r\n\r\nstarting"), "{answer}");

        assert!(started.set(Arc::new(server())).is_ok());

        let answer = ask(&mut stream, health).await;
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    }

    /// An address nothing is listening on.
    async fn nowhere() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap()
    }

    /// Sends one request and gives the whole answer, or as much as came at once.
    async fn ask(stream: &mut TcpStream, request: &str) -> String {
        stream.write_all(request.as_bytes()).await.unwrap();

        let mut answer = vec![0; 1024];
        let count = stream.read(&mut answer).await.unwrap();
        String::from_utf8_lossy(&answer[..count]).to_string()
    }

    /// Sends one request to a proxy on a free port, and gives the first line of the answer.
    async fn status_line(request: &str) -> String {
        let proxy = start_proxy(nowhere().await).await;
        let mut stream = TcpStream::connect(proxy).await.unwrap();
        let text = ask(&mut stream, request).await;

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

        let health = "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(status_line(health).await, "HTTP/1.1 200 OK");
    }

    #[tokio::test]
    async fn a_gateway_that_is_off_is_said_so() {
        assert_eq!(
            status_line(GATEWAY_CONNECT).await,
            "HTTP/1.1 502 Bad Gateway"
        );
    }

    #[tokio::test]
    async fn the_gateway_line_carries_bytes_both_ways() {
        // Stands in for the gateway: answers whatever comes with "pong"
        let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway_address = gateway.local_addr().unwrap();

        tokio::spawn(async move {
            let (mut line, _) = gateway.accept().await.unwrap();
            let mut heard = vec![0; 4];
            line.read_exact(&mut heard).await.unwrap();
            assert_eq!(heard, b"ping");
            line.write_all(b"pong").await.unwrap();
        });

        let proxy = start_proxy(gateway_address).await;
        let mut stream = TcpStream::connect(proxy).await.unwrap();

        let answer = ask(&mut stream, GATEWAY_CONNECT).await;
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");

        stream.write_all(b"ping").await.unwrap();

        let mut heard = vec![0; 4];
        stream.read_exact(&mut heard).await.unwrap();
        assert_eq!(heard, b"pong");
    }
}
