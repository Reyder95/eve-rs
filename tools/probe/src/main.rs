//! Pretends to be an EVE client, so the server can be tried without starting the real one.

mod gateway;

use std::env;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, aws_lc_rs};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use wire::{FrameBuffer, PyValue};

const USAGE: &str = "Usage:
  probe hello [server address]        connect, send one message, and print what comes back
  probe handshake [server address]    go through the handshake like the real client, up to the login
  probe login [server address] [account name] [password]
                                      go through the handshake, then log in
  probe calls [server address] [account name] [password]
                                      log in, then call services and ping like the real client
  probe proxy [proxy address]         check the proxy lets nothing leave this computer
  probe images [images address]       ask for a portrait
  probe flags <certificate> [flags address]
                                      ask for feature flags over TLS, accepting only the
                                      certificate in the file given, such as
                                      gateway-dns-cert.pem
  probe gateway <certificate> [proxy address]
                                      call the gateway through the proxy, the way the client
                                      does, accepting only the certificate in the file given";

const DEFAULT_ADDRESS: &str = "127.0.0.1:26000";
const DEFAULT_PROXY_ADDRESS: &str = "127.0.0.1:26002";
const DEFAULT_IMAGES_ADDRESS: &str = "127.0.0.1:26001";
const DEFAULT_FLAGS_ADDRESS: &str = "127.0.0.1:443";

/// The name the patched client asks the flags server for, which its certificate has to match.
const FLAGS_SERVER_NAME: &str = "localhost";
const DEFAULT_NAME: &str = "ProbePilot";
const DEFAULT_PASSWORD: &str = "probe";

/// How long the server can stay quiet before the probe stops waiting for it.
const QUIET_TIME: Duration = Duration::from_secs(2);

/// How long each handshake step waits for replies. A step that expects none has to wait this
/// long to be sure, so it's kept short.
const STEP_QUIET_TIME: Duration = Duration::from_millis(500);

// The real client's values, from a wiretap recording
const BIRTHDAY: i64 = 170472;
const MACHO_VERSION: i64 = 496;
const BUILD: i64 = 3724492;

/// The server's node, which calls to a service go to.
const NODE_ID: i64 = 65450;

/// 1970 in EVE time.
const UNIX_START: i64 = 116_444_736_000_000_000;

/// Everything the server sent, and whether it closed the connection itself.
struct Replies {
    messages: Vec<Vec<u8>>,
    server_hung_up: bool,
}

/// What a handshake step expects back from the server.
enum Expected {
    /// The server's version. The number of players online in it can be anything.
    Version,
    Value(PyValue),
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let scenario = match args.get(1) {
        Some(scenario) => scenario.as_str(),
        None => "",
    };

    let address = match args.get(2) {
        Some(address) => address.clone(),
        None => DEFAULT_ADDRESS.to_string(),
    };

    let name = match args.get(3) {
        Some(name) => name.clone(),
        None => DEFAULT_NAME.to_string(),
    };

    let password = match args.get(4) {
        Some(password) => password.clone(),
        None => DEFAULT_PASSWORD.to_string(),
    };

    let result = match scenario {
        "hello" => hello(&address),
        "handshake" => handshake(&address),
        "login" => login(&address, &name, &password),
        "calls" => calls(&address, &name, &password),
        "proxy" => {
            let proxy_address = match args.get(2) {
                Some(address) => address.clone(),
                None => DEFAULT_PROXY_ADDRESS.to_string(),
            };

            proxy(&proxy_address)
        }
        "images" => {
            let images_address = match args.get(2) {
                Some(address) => address.clone(),
                None => DEFAULT_IMAGES_ADDRESS.to_string(),
            };

            images(&images_address)
        }
        "flags" => {
            let certificate = match args.get(2) {
                Some(certificate) => PathBuf::from(certificate),
                None => {
                    println!("{USAGE}");
                    return;
                }
            };

            let flags_address = match args.get(3) {
                Some(address) => address.clone(),
                None => DEFAULT_FLAGS_ADDRESS.to_string(),
            };

            flags(&certificate, &flags_address)
        }
        "gateway" => {
            let certificate = match args.get(2) {
                Some(certificate) => PathBuf::from(certificate),
                None => {
                    println!("{USAGE}");
                    return;
                }
            };

            let proxy_address = match args.get(3) {
                Some(address) => address.clone(),
                None => DEFAULT_PROXY_ADDRESS.to_string(),
            };

            gateway::gateway(&certificate, &proxy_address)
        }
        _ => {
            println!("{USAGE}");
            return;
        }
    };

    if let Err(error) = result {
        println!("Probe failed: {error}");
        process::exit(1);
    }
}

fn hello(address: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    let message = PyValue::PyTuple(vec![
        PyValue::PyString(b"hello from the probe".to_vec()),
        PyValue::PyInteger(1),
    ]);

    send(&mut stream, &message)?;
    println!("probe -> server  {message}");

    let replies = read_replies(&mut stream, QUIET_TIME)?;

    for message in &replies.messages {
        println!("server -> probe  {}", describe(message));
    }

    if replies.server_hung_up {
        println!("The server closed the connection");
    } else {
        println!("Nothing more from the server, hanging up");
    }

    Ok(())
}

fn handshake(address: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    run_handshake(&mut stream)?;

    println!("The handshake reached the login");
    Ok(())
}

fn login(address: &str, name: &str, password: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    run_handshake(&mut stream)?;
    run_login(&mut stream, name, password)?;
    Ok(())
}

/// Logs in, then makes the first calls the real client makes, a call to a service the server
/// doesn't have, and a ping.
fn calls(address: &str, name: &str, password: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    run_handshake(&mut stream)?;

    let user_id = match run_login(&mut stream, name, password)? {
        Some(user_id) => user_id,
        None => return Ok(()),
    };

    let services = call(&mut stream, &user_id, 1, "machoNet", "GetServiceInfo")?;

    match &services {
        PyValue::PyDict(services) => {
            println!("machoNet.GetServiceInfo listed {} services", services.len())
        }
        other => {
            let reason = format!("expected a dict of services, got {other}");
            return Err(io::Error::other(reason));
        }
    }

    // Read before asking, because the reply is only seen once the server has gone quiet
    let asked_at = eve_time_now();

    let time = match call(&mut stream, &user_id, 2, "machoNet", "GetTime")? {
        PyValue::PyInteger(time) => time,
        other => {
            let reason = format!("expected the time, got {other}");
            return Err(io::Error::other(reason));
        }
    };

    let seconds_apart = (time - asked_at) as f64 / 10_000_000.0;
    println!("machoNet.GetTime gave {time}, {seconds_apart:.3} seconds from the probe's clock");

    let answer = call(&mut stream, &user_id, 3, "probeService", "Hello")?;
    println!("probeService.Hello gave {answer}, and the server should say it's UNHANDLED");

    ping(&mut stream, &user_id, 4)?;
    Ok(())
}

/// Asks the proxy for one thing of each kind, and checks each answer.
fn proxy(address: &str) -> io::Result<()> {
    // What to send, and the answer it should get
    let requests = [
        (
            "CONNECT public-gateway.evetech.net:443 HTTP/1.1\r\n\
             Host: public-gateway.evetech.net:443\r\n\r\n",
            "HTTP/1.1 200 OK",
        ),
        (
            "CONNECT sentry.io:443 HTTP/1.1\r\nHost: sentry.io:443\r\n\r\n",
            "HTTP/1.1 403 Forbidden",
        ),
        (
            "GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n",
            "HTTP/1.1 204 No Content",
        ),
        (
            "GET /resfiles/ab/cd HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "HTTP/1.1 404 Not Found",
        ),
        (
            "GET http://127.0.0.1:26001/Character/140000508_512.jpg HTTP/1.1\r\n\
             Host: 127.0.0.1:26001\r\n\r\n",
            "HTTP/1.1 404 Not Found",
        ),
    ];

    if !all_as_answered(&requests, &|request| status_line(address, request))? {
        return Err(io::Error::other("the proxy didn't answer as expected"));
    }

    println!("The proxy let nothing leave this computer");
    Ok(())
}

/// The images server has no pictures yet, so a portrait should be "not found".
fn images(address: &str) -> io::Result<()> {
    let requests = [(
        "GET /Character/140000508_512.jpg HTTP/1.1\r\nHost: 127.0.0.1:26001\r\n\r\n",
        "HTTP/1.1 404 Not Found",
    )];

    if !all_as_answered(&requests, &|request| status_line(address, request))? {
        let reason = "the images server didn't answer as expected";
        return Err(io::Error::other(reason));
    }

    println!("The images server answered");
    Ok(())
}

/// Asks for feature flags the way the patched client does, over TLS to "localhost". The server
/// has to show exactly the certificate in the file.
fn flags(certificate: &Path, address: &str) -> io::Result<()> {
    let config = match tls_config(certificate) {
        Ok(config) => config,
        Err(reason) => return Err(io::Error::other(reason)),
    };

    let requests = [
        (
            "GET /msdk/evalx/contexts/eyJraW5kIjoidXNlciJ9 HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "HTTP/1.1 200 OK",
        ),
        (
            "GET /meval/eyJraW5k HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n",
            "HTTP/1.1 200 OK",
        ),
        (
            "POST /mobile/events/bulk HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n[]",
            "HTTP/1.1 202 Accepted",
        ),
        (
            "GET /something-else HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "HTTP/1.1 404 Not Found",
        ),
    ];

    let ask = |request: &str| tls_status_line(&config, address, request);

    if !all_as_answered(&requests, &ask)? {
        let reason = "the feature flags server didn't answer as expected";
        return Err(io::Error::other(reason));
    }

    println!("The feature flags server answered over TLS, with the certificate in the file");
    Ok(())
}

/// A TLS setup that accepts only the certificate in the file.
fn tls_config(certificate: &Path) -> Result<Arc<ClientConfig>, String> {
    let expected = match CertificateDer::from_pem_file(certificate) {
        Ok(expected) => expected,
        Err(error) => return Err(format!("couldn't read {}: {error}", certificate.display())),
    };

    let provider = aws_lc_rs::default_provider();

    let pinned = PinnedCertificate {
        expected,
        algorithms: provider.signature_verification_algorithms,
    };

    let with_provider = ClientConfig::builder_with_provider(Arc::new(provider));

    let builder = match with_provider.with_safe_default_protocol_versions() {
        Ok(builder) => builder,
        Err(error) => return Err(format!("couldn't set up TLS: {error}")),
    };

    let config = builder
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pinned))
        .with_no_client_auth();

    Ok(Arc::new(config))
}

/// Accepts a server only if it shows this exact certificate and holds its key.
///
/// The usual check would follow the certificate up to whoever signed it. The client can do that,
/// but rustls can't: the certificate authority limits which names it signs for, in a way rustls
/// always refuses.
#[derive(Debug)]
struct PinnedCertificate {
    expected: CertificateDer<'static>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() != self.expected.as_ref() {
            let reason = "the server's certificate isn't the one in the file".to_string();
            return Err(rustls::Error::General(reason));
        }

        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, certificate, signature, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, certificate, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Like `status_line`, over TLS.
fn tls_status_line(config: &Arc<ClientConfig>, address: &str, request: &str) -> io::Result<String> {
    let name = match ServerName::try_from(FLAGS_SERVER_NAME) {
        Ok(name) => name,
        Err(error) => return Err(io::Error::other(error)),
    };

    let connection = match ClientConnection::new(config.clone(), name) {
        Ok(connection) => connection,
        Err(error) => return Err(io::Error::other(format!("couldn't start TLS: {error}"))),
    };

    let socket = TcpStream::connect(address)?;
    socket.set_read_timeout(Some(QUIET_TIME))?;

    // TLS is set up during the first write, so a wrong certificate fails here
    let mut stream = StreamOwned::new(connection, socket);
    stream.write_all(request.as_bytes())?;

    let mut answer = [0_u8; 1024];
    let count = stream.read(&mut answer)?;
    let text = String::from_utf8_lossy(&answer[..count]).to_string();

    match text.split_once("\r\n") {
        Some((first_line, _)) => Ok(first_line.to_string()),
        None => Ok(text),
    }
}

/// Sends each request with `ask` and prints its answer. Says whether every answer was the one
/// expected.
fn all_as_answered(
    requests: &[(&str, &str)],
    ask: &dyn Fn(&str) -> io::Result<String>,
) -> io::Result<bool> {
    let mut all_right = true;

    for (request, expected) in requests {
        let first_line = match request.split_once("\r\n") {
            Some((first_line, _)) => first_line,
            None => request,
        };

        let answer = ask(request)?;

        if answer == *expected {
            println!("{first_line}  ->  {answer}");
        } else {
            println!("{first_line}  ->  {answer}, but expected {expected}");
            all_right = false;
        }
    }

    Ok(all_right)
}

/// Sends one request on a connection of its own, and gives the first line of the answer.
fn status_line(address: &str, request: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(QUIET_TIME))?;
    stream.write_all(request.as_bytes())?;

    let mut answer = [0_u8; 1024];
    let count = stream.read(&mut answer)?;
    let text = String::from_utf8_lossy(&answer[..count]).to_string();

    match text.split_once("\r\n") {
        Some((first_line, _)) => Ok(first_line.to_string()),
        None => Ok(text),
    }
}

/// Logs in after the handshake, and gives the user ID, or None if the login was refused. The
/// real client sends a hash of the password, and how it makes that hash isn't known yet, so the
/// probe sends the password's own bytes in its place.
fn run_login(stream: &mut TcpStream, name: &str, password: &str) -> io::Result<Option<PyValue>> {
    let key = |name: &str| PyValue::PyString(name.as_bytes().to_vec());

    let details = vec![
        (key("boot_version"), PyValue::PyFloat(24.02)),
        (key("boot_region"), PyValue::PyString(b"ccp".to_vec())),
        (key("user_sso_token"), PyValue::PyNone),
        (key("user_password"), PyValue::PyNone),
        (
            key("user_password_hash"),
            PyValue::PyString(password.as_bytes().to_vec()),
        ),
        (key("boot_codename"), PyValue::PyString(b"V24.02".to_vec())),
        (
            key("user_languageid"),
            PyValue::PyUnicodeString("EN".to_string()),
        ),
        (key("user_affiliateid"), PyValue::PyInteger(0)),
        (key("macho_version"), PyValue::PyInteger(MACHO_VERSION)),
        (key("boot_build"), PyValue::PyInteger(BUILD)),
        (key("user_name"), PyValue::PyUnicodeString(name.to_string())),
    ];

    let message = PyValue::PyTuple(vec![
        PyValue::PyString(vec![0; 64]),
        PyValue::PyDict(details),
    ]);

    send(stream, &message)?;
    println!("probe -> server  the login for {name}");

    // 2, then either the server's handshake or the reason the login was refused
    let values = read_values(stream, QUIET_TIME)?;

    if values.len() != 2 || values[0] != PyValue::PyInteger(2) {
        return Err(io::Error::other(
            "expected 2, then the server's handshake or a refusal",
        ));
    }

    if let PyValue::PyObjectEx { header, .. } = &values[1] {
        println!("The login was refused: {header}");
        return Ok(None);
    }

    // What the real client answers after running the signed function
    let function_result = PyValue::PyTuple(vec![
        PyValue::PyString(b"44596".to_vec()),
        PyValue::PyString(Vec::new()),
        PyValue::PyNone,
    ]);

    send(stream, &function_result)?;
    println!("probe -> server  {function_result}");

    // The acknowledgement with the session, then the session's starting state
    let values = read_values(stream, QUIET_TIME)?;

    if values.len() != 2 {
        return Err(io::Error::other(
            "expected the acknowledgement and the session's start",
        ));
    }

    let user_id = match find_in_session(&values[0], b"userid") {
        Some(user_id) => user_id,
        None => return Err(io::Error::other("the acknowledgement has no user ID")),
    };

    println!("Logged in as {name}, user ID {user_id}");
    Ok(Some(user_id))
}

/// Calls a service like the real client does, and gives the result. Each call has its own ID,
/// which comes back in the response.
fn call(
    stream: &mut TcpStream,
    user_id: &PyValue,
    call_id: i64,
    service: &str,
    method: &str,
) -> io::Result<PyValue> {
    let body = PyValue::PyTuple(vec![
        PyValue::PyInteger(1),
        PyValue::PyString(method.as_bytes().to_vec()),
        PyValue::PyTuple(Vec::new()),
        PyValue::PyDict(vec![(
            PyValue::PyString(b"machoVersion".to_vec()),
            PyValue::PyInteger(1),
        )]),
    ]);

    let payload = PyValue::PyTuple(vec![PyValue::PyTuple(vec![
        PyValue::PyInteger(0),
        PyValue::PySubStream(Box::new(body)),
    ])]);

    let destination = address(vec![
        PyValue::PyInteger(1),
        PyValue::PyInteger(NODE_ID),
        PyValue::PyString(service.as_bytes().to_vec()),
        PyValue::PyNone,
    ]);

    let request = packet("CallReq", 6, call_id, destination, user_id, payload);

    send(stream, &request)?;
    println!("probe -> server  {service}.{method}()");

    let fields = read_reply(stream, "CallRsp", 7, call_id)?;

    // The payload is the result in a substream
    match &fields[4] {
        PyValue::PyTuple(items) => match items.first() {
            Some(PyValue::PySubStream(result)) => Ok(result.as_ref().clone()),
            _ => Err(io::Error::other("the response has no result")),
        },
        _ => Err(io::Error::other("the response has no result")),
    }
}

/// Pings the server, and prints the stages the ping went through.
fn ping(stream: &mut TcpStream, user_id: &PyValue, call_id: i64) -> io::Result<()> {
    let now = eve_time_now();

    let stages = PyValue::PyList(vec![PyValue::PyTuple(vec![
        PyValue::PyInteger(now),
        PyValue::PyInteger(now),
        PyValue::PyUnicodeString("client::start".to_string()),
    ])]);

    let anywhere = address(vec![
        PyValue::PyInteger(8),
        PyValue::PyNone,
        PyValue::PyNone,
    ]);

    let payload = PyValue::PyTuple(vec![stages]);
    let request = packet("PingReq", 20, call_id, anywhere, user_id, payload);

    send(stream, &request)?;
    println!("probe -> server  a ping");

    let fields = read_reply(stream, "PingRsp", 21, call_id)?;

    let stages = match &fields[4] {
        PyValue::PyTuple(items) => match items.first() {
            Some(PyValue::PyList(stages)) => stages.clone(),
            _ => return Err(io::Error::other("the ping came back without its stages")),
        },
        _ => return Err(io::Error::other("the ping came back without its stages")),
    };

    // Each stage is (started, finished, name)
    let mut names = Vec::new();

    for stage in &stages {
        let name = match stage {
            PyValue::PyTuple(parts) => parts.get(2),
            _ => None,
        };

        match name {
            Some(name) => names.push(name.to_string()),
            None => names.push(stage.to_string()),
        }
    }

    println!("The ping went through {}", names.join(", "));
    Ok(())
}

/// A packet shaped like the real client's. The last field it fills in is a trace ID.
fn packet(
    name: &str,
    kind: i64,
    call_id: i64,
    destination: PyValue,
    user_id: &PyValue,
    payload: PyValue,
) -> PyValue {
    let mut fields = vec![
        PyValue::PyInteger(kind),
        client_address(call_id),
        destination,
        user_id.clone(),
        payload,
        PyValue::PyNone,
        PyValue::PyNone,
        PyValue::PyString(b"probe".to_vec()),
    ];

    for _ in 0..6 {
        fields.push(PyValue::PyNone);
    }

    PyValue::PyObject {
        name: format!("carbon.common.script.net.machoNetPacket.{name}"),
        args: Box::new(PyValue::PyTuple(fields)),
    }
}

/// The client calls itself client 0, with the call's ID after it.
fn client_address(call_id: i64) -> PyValue {
    address(vec![
        PyValue::PyInteger(2),
        PyValue::PyInteger(0),
        PyValue::PyInteger(call_id),
        PyValue::PyNone,
    ])
}

fn address(items: Vec<PyValue>) -> PyValue {
    PyValue::PyObject {
        name: "carbon.common.script.net.machoNetAddress.MachoAddress".to_string(),
        args: Box::new(PyValue::PyTuple(items)),
    }
}

/// Reads one packet, checks it's the reply to `call_id`, and gives its fields.
fn read_reply(
    stream: &mut TcpStream,
    short_name: &str,
    kind: i64,
    call_id: i64,
) -> io::Result<Vec<PyValue>> {
    let values = read_values(stream, STEP_QUIET_TIME)?;

    if values.len() != 1 {
        let reason = format!("expected one {short_name}, got {} messages", values.len());
        return Err(io::Error::other(reason));
    }

    let fields = match packet_fields(&values[0], short_name) {
        Some(fields) => fields,
        None => return Err(io::Error::other(format!("expected a {short_name}"))),
    };

    if fields[0] != PyValue::PyInteger(kind) {
        let reason = format!("the {short_name} has the wrong kind");
        return Err(io::Error::other(reason));
    }

    if fields[2] != client_address(call_id) {
        let reason = format!("the {short_name} isn't addressed back to call {call_id}");
        return Err(io::Error::other(reason));
    }

    Ok(fields)
}

/// The 14 fields of a packet with this name, or None if it's something else.
fn packet_fields(value: &PyValue, short_name: &str) -> Option<Vec<PyValue>> {
    let (name, args) = match value {
        PyValue::PyObject { name, args } => (name, args),
        _ => return None,
    };

    if *name != format!("carbon.common.script.net.machoNetPacket.{short_name}") {
        return None;
    }

    let fields = match args.as_ref() {
        PyValue::PyTuple(fields) => fields,
        _ => return None,
    };

    if fields.len() != 14 {
        return None;
    }

    Some(fields.clone())
}

/// EVE time, the way the client counts it: tenths of a microsecond since 1601.
fn eve_time_now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => UNIX_START + (time.as_nanos() / 100) as i64,
        Err(_) => UNIX_START,
    }
}

/// Reads the server's replies and decodes them. The server hanging up is an error here.
fn read_values(stream: &mut TcpStream, quiet_time: Duration) -> io::Result<Vec<PyValue>> {
    let replies = read_replies(stream, quiet_time)?;
    let mut values = Vec::new();

    for message in &replies.messages {
        println!("server -> probe  {}", describe(message));

        match wire::decode(message) {
            Ok(value) => values.push(value),
            Err(error) => {
                let reason = format!("the server sent a message that can't be decoded: {error:?}");
                return Err(io::Error::other(reason));
            }
        }
    }

    // A refused login is followed by the server closing, which is what it should do
    if replies.server_hung_up && values.is_empty() {
        return Err(io::Error::other("the server closed the connection"));
    }

    Ok(values)
}

/// A value from the acknowledgement's `session_init`.
fn find_in_session(acknowledgement: &PyValue, key: &[u8]) -> Option<PyValue> {
    match dict_value(acknowledgement, b"session_init") {
        Some(session_init) => dict_value(&session_init, key),
        None => None,
    }
}

fn dict_value(dict: &PyValue, key: &[u8]) -> Option<PyValue> {
    let pairs = match dict {
        PyValue::PyDict(pairs) => pairs,
        _ => return None,
    };

    for (name, value) in pairs {
        if *name == PyValue::PyString(key.to_vec()) {
            return Some(value.clone());
        }
    }

    None
}

/// The same messages the real client sends, in the same order: a queue check first, like the
/// login screen, then the start of a login on the same connection.
fn run_handshake(stream: &mut TcpStream) -> io::Result<()> {
    let client_version = PyValue::PyTuple(vec![
        PyValue::PyInteger(BIRTHDAY),
        PyValue::PyInteger(MACHO_VERSION),
        PyValue::PyInteger(0),
        PyValue::PyFloat(24.02),
        PyValue::PyInteger(BUILD),
        PyValue::PyString(b"V24.02@ccp".to_vec()),
    ]);

    let queue_check = PyValue::PyTuple(vec![PyValue::PyNone, PyValue::PyString(b"QC".to_vec())]);

    let vk = PyValue::PyTuple(vec![
        PyValue::PyNone,
        PyValue::PyString(b"VK".to_vec()),
        PyValue::PyString(b"57423".to_vec()),
    ]);

    let placebo = PyValue::PyTuple(vec![
        PyValue::PyString(b"placebo".to_vec()),
        PyValue::PyDict(Vec::new()),
    ]);

    let queue_position = Expected::Value(PyValue::PyInteger(0));
    let crypto_accepted = Expected::Value(PyValue::PyString(b"OK CC".to_vec()));

    step(stream, None, &[Expected::Version])?;
    step(stream, Some(&client_version), &[])?;
    step(
        stream,
        Some(&queue_check),
        &[queue_position, Expected::Version],
    )?;
    step(stream, Some(&client_version), &[])?;
    step(stream, Some(&vk), &[])?;
    step(stream, Some(&placebo), &[crypto_accepted])?;

    Ok(())
}

/// Sends a message, if there is one, then checks that the server's replies are the ones expected.
fn step(
    stream: &mut TcpStream,
    message: Option<&PyValue>,
    expected: &[Expected],
) -> io::Result<()> {
    if let Some(message) = message {
        send(stream, message)?;
        println!("probe -> server  {message}");
    }

    let replies = read_replies(stream, STEP_QUIET_TIME)?;
    let mut values = Vec::new();

    for message in &replies.messages {
        println!("server -> probe  {}", describe(message));

        match wire::decode(message) {
            Ok(value) => values.push(value),
            Err(error) => {
                let reason = format!("the server sent a message that can't be decoded: {error:?}");
                return Err(io::Error::other(reason));
            }
        }
    }

    if !all_as_expected(&values, expected) {
        let mut reason = format!("expected {}", expected_text(expected));

        if replies.server_hung_up {
            reason.push_str(", but the server closed the connection");
        }

        return Err(io::Error::other(reason));
    }

    if replies.server_hung_up {
        return Err(io::Error::other("the server closed the connection"));
    }

    Ok(())
}

fn all_as_expected(values: &[PyValue], expected: &[Expected]) -> bool {
    if values.len() != expected.len() {
        return false;
    }

    for index in 0..values.len() {
        let value = &values[index];

        let matched = match &expected[index] {
            Expected::Version => is_server_version(value),
            Expected::Value(expected_value) => value == expected_value,
        };

        if !matched {
            return false;
        }
    }

    true
}

fn is_server_version(value: &PyValue) -> bool {
    let items = match value {
        PyValue::PyTuple(items) => items,
        _ => return false,
    };

    items.len() == 7
        && items[0] == PyValue::PyInteger(BIRTHDAY)
        && items[1] == PyValue::PyInteger(MACHO_VERSION)
        && items[4] == PyValue::PyInteger(BUILD)
}

fn expected_text(expected: &[Expected]) -> String {
    if expected.is_empty() {
        return "no reply".to_string();
    }

    let mut parts = Vec::new();

    for item in expected {
        match item {
            Expected::Version => parts.push("the server's version".to_string()),
            Expected::Value(value) => parts.push(value.to_string()),
        }
    }

    parts.join(", then ")
}

fn send(stream: &mut TcpStream, value: &PyValue) -> io::Result<()> {
    let framed = match wire::frame(&wire::encode(value)) {
        Ok(framed) => framed,
        Err(error) => {
            let message = format!("couldn't frame the message: {error:?}");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        }
    };

    stream.write_all(&framed)
}

/// Reads messages until the server hangs up, or says nothing for `quiet_time`.
fn read_replies(stream: &mut TcpStream, quiet_time: Duration) -> io::Result<Replies> {
    stream.set_read_timeout(Some(quiet_time))?;

    let mut frames = FrameBuffer::new();
    let mut messages = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];

    loop {
        let count = match stream.read(&mut chunk) {
            Ok(count) => count,
            Err(error) => {
                // Windows calls running out of time TimedOut, Linux calls it WouldBlock
                let kind = error.kind();

                if kind == io::ErrorKind::TimedOut || kind == io::ErrorKind::WouldBlock {
                    return Ok(Replies {
                        messages,
                        server_hung_up: false,
                    });
                }

                return Err(error);
            }
        };

        if count == 0 {
            return Ok(Replies {
                messages,
                server_hung_up: true,
            });
        }

        frames.push(&chunk[..count]);

        loop {
            match frames.next_message() {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => break,
                Err(error) => {
                    let message = format!("the server sent a bad frame: {error:?}");
                    return Err(io::Error::new(io::ErrorKind::InvalidData, message));
                }
            }
        }
    }
}

fn describe(message: &[u8]) -> String {
    match wire::decode(message) {
        Ok(value) => value.to_string(),
        Err(error) => format!("can't decode, {error:?}: {} bytes", message.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn send_writes_one_framed_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            socket.read_to_end(&mut received).unwrap();
            received
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let value = PyValue::PyInteger(5);
        send(&mut stream, &value).unwrap();
        drop(stream);

        let received = fake_server.join().unwrap();
        assert_eq!(received, wire::frame(&wire::encode(&value)).unwrap());
    }

    #[test]
    fn reads_every_reply_until_the_server_hangs_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.write_all(&wire::frame(b"one").unwrap()).unwrap();
            socket.write_all(&wire::frame(b"two").unwrap()).unwrap();
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let replies = read_replies(&mut stream, Duration::from_secs(5)).unwrap();
        fake_server.join().unwrap();

        assert_eq!(replies.messages, vec![b"one".to_vec(), b"two".to_vec()]);
        assert!(replies.server_hung_up);
    }

    #[test]
    fn stops_waiting_when_the_server_goes_quiet() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (done, wait_until_done) = mpsc::channel::<()>();

        let fake_server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.write_all(&wire::frame(b"one").unwrap()).unwrap();

            // Keeps the connection open until the probe has given up
            let _ = wait_until_done.recv();
        });

        let mut stream = TcpStream::connect(address).unwrap();
        let replies = read_replies(&mut stream, Duration::from_millis(100)).unwrap();
        done.send(()).unwrap();
        fake_server.join().unwrap();

        assert_eq!(replies.messages, vec![b"one".to_vec()]);
        assert!(!replies.server_hung_up);
    }

    fn server_version(players_online: i64) -> PyValue {
        PyValue::PyTuple(vec![
            PyValue::PyInteger(BIRTHDAY),
            PyValue::PyInteger(MACHO_VERSION),
            PyValue::PyInteger(players_online),
            PyValue::PyFloat(24.02),
            PyValue::PyInteger(BUILD),
            PyValue::PyString(b"V24.02@ccp".to_vec()),
            PyValue::PyNone,
        ])
    }

    #[test]
    fn any_number_of_players_is_a_version() {
        assert!(is_server_version(&server_version(0)));
        assert!(is_server_version(&server_version(65)));
        assert!(!is_server_version(&PyValue::PyInteger(0)));
    }

    #[test]
    fn replies_must_match_in_order() {
        let expected = [Expected::Value(PyValue::PyInteger(0)), Expected::Version];

        assert!(all_as_expected(
            &[PyValue::PyInteger(0), server_version(3)],
            &expected
        ));

        assert!(!all_as_expected(
            &[server_version(3), PyValue::PyInteger(0)],
            &expected
        ));

        assert!(!all_as_expected(&[PyValue::PyInteger(0)], &expected));
        assert!(all_as_expected(&[], &[]));
    }

    #[test]
    fn says_what_it_expected() {
        let expected = [Expected::Value(PyValue::PyInteger(0)), Expected::Version];

        assert_eq!(expected_text(&expected), "0, then the server's version");
        assert_eq!(expected_text(&[]), "no reply");
    }

    #[test]
    fn finds_values_in_the_session() {
        let key = |name: &str| PyValue::PyString(name.as_bytes().to_vec());

        let acknowledgement = PyValue::PyDict(vec![(
            key("session_init"),
            PyValue::PyDict(vec![(key("userid"), PyValue::PyInteger(505))]),
        )]);

        assert_eq!(
            find_in_session(&acknowledgement, b"userid"),
            Some(PyValue::PyInteger(505))
        );

        assert_eq!(find_in_session(&acknowledgement, b"role"), None);
        assert_eq!(find_in_session(&PyValue::PyNone, b"userid"), None);
    }

    #[test]
    fn reads_the_fields_of_a_named_packet() {
        let user_id = PyValue::PyInteger(505);
        let request = packet("CallReq", 6, 3, PyValue::PyNone, &user_id, PyValue::PyNone);

        let fields = packet_fields(&request, "CallReq").unwrap();
        assert_eq!(fields.len(), 14);
        assert_eq!(fields[1], client_address(3));
        assert_eq!(fields[3], user_id);

        assert_eq!(packet_fields(&request, "CallRsp"), None);
        assert_eq!(packet_fields(&PyValue::PyNone, "CallReq"), None);
    }

    #[test]
    fn describes_what_it_cannot_decode() {
        assert_eq!(describe(&wire::encode(&PyValue::PyInteger(5))), "5");
        assert_eq!(describe(&[0x01]), "can't decode, BadHeader(1): 1 bytes");
    }
}
