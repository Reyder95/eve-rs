//! Calls the gateway the way the client does: through the proxy, then TLS, then HTTP/2, then a
//! gRPC call.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper::{Method, Request};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime;
use tokio::time;
use tokio_rustls::TlsConnector;

use crate::tls_config;

const GATEWAY_NAME: &str = "public-gateway.evetech.net";

const CONNECT_REQUEST: &str = "CONNECT public-gateway.evetech.net:443 HTTP/1.1\r\n\
                               Host: public-gateway.evetech.net:443\r\n\r\n";

const PING_ADDRESS: &str = "https://public-gateway.evetech.net/eve_public.gateway.Requests/Ping";

/// A gRPC message with nothing in it: not compressed, and 0 bytes long.
const EMPTY_MESSAGE: [u8; 5] = [0, 0, 0, 0, 0];

/// The answer expected while no gateway function is built: unimplemented.
const EXPECTED_STATUS: &str = "12";

/// How long the whole call can take before the probe gives up.
const TIME_ALLOWED: Duration = Duration::from_secs(5);

/// `certificate` is the one the gateway has to show.
pub fn gateway(certificate: &Path, proxy_address: &str) -> io::Result<()> {
    let mut builder = runtime::Builder::new_current_thread();
    let runtime = builder.enable_all().build()?;
    // The time limit's clock needs the runtime, so it's made inside it
    let call = async { time::timeout(TIME_ALLOWED, ping(certificate, proxy_address)).await };

    let status = match runtime.block_on(call) {
        Ok(result) => result?,
        Err(_) => return Err(io::Error::other("the gateway didn't answer in time")),
    };

    println!("Requests/Ping  ->  grpc-status {status}");

    if status != EXPECTED_STATUS {
        let reason = format!("the gateway should answer grpc-status {EXPECTED_STATUS}");
        return Err(io::Error::other(reason));
    }

    println!("The gateway answered through the proxy, over TLS and HTTP/2");
    Ok(())
}

/// Gives the grpc-status the gateway answered with.
async fn ping(certificate: &Path, proxy_address: &str) -> io::Result<String> {
    let mut line = TcpStream::connect(proxy_address).await?;
    line.write_all(CONNECT_REQUEST.as_bytes()).await?;

    // The proxy's answer comes alone, since nothing more comes until the probe speaks TLS
    let mut answer = vec![0; 1024];
    let count = line.read(&mut answer).await?;
    let answer = String::from_utf8_lossy(&answer[..count]).to_string();

    let first_line = match answer.split_once("\r\n") {
        Some((first, _)) => first.to_string(),
        None => answer.clone(),
    };

    println!("CONNECT {GATEWAY_NAME}:443  ->  {first_line}");

    if !first_line.starts_with("HTTP/1.1 200") {
        let reason = "the proxy didn't open a line to the gateway";
        return Err(io::Error::other(reason));
    }

    let config = match tls_config(certificate) {
        Ok(config) => config,
        Err(reason) => return Err(io::Error::other(reason)),
    };

    // gRPC only runs over HTTP/2, so that's all the probe offers
    let mut config = rustls::ClientConfig::clone(&config);
    config.alpn_protocols = vec![b"h2".to_vec()];

    let name = match ServerName::try_from(GATEWAY_NAME) {
        Ok(name) => name,
        Err(error) => return Err(io::Error::other(error)),
    };

    let connector = TlsConnector::from(Arc::new(config));
    let tls = connector.connect(name, line).await?;

    let protocol = tls.get_ref().1.alpn_protocol();

    if protocol != Some(b"h2".as_slice()) {
        return Err(io::Error::other("the gateway didn't agree to speak HTTP/2"));
    }

    let handshake = http2::handshake(TokioExecutor::new(), TokioIo::new(tls));

    let (mut sender, connection) = match handshake.await {
        Ok(handshake) => handshake,
        Err(error) => return Err(io::Error::other(format!("HTTP/2 didn't start: {error}"))),
    };

    tokio::spawn(connection);

    let request = Request::builder()
        .method(Method::POST)
        .uri(PING_ADDRESS)
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(Full::new(Bytes::from_static(&EMPTY_MESSAGE)));

    let request = match request {
        Ok(request) => request,
        Err(error) => return Err(io::Error::other(error)),
    };

    let response = match sender.send_request(request).await {
        Ok(response) => response,
        Err(error) => return Err(io::Error::other(format!("the call failed: {error}"))),
    };

    // With no body, the status comes with the headers
    match response.headers().get("grpc-status") {
        Some(status) => Ok(String::from_utf8_lossy(status.as_bytes()).to_string()),
        None => Err(io::Error::other("the gateway's answer had no grpc-status")),
    }
}
