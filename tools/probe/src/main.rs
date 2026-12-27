//! Pretends to be an EVE client, so the server can be tried without starting the real one.

use std::env;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::process;
use std::time::Duration;

use wire::{FrameBuffer, PyValue};

const USAGE: &str = "Usage:
  probe hello [server address]        connect, send one message, and print what comes back
  probe handshake [server address]    go through the handshake like the real client, up to the login
  probe login [server address] [account name] [password]
                                      go through the handshake, then log in";

const DEFAULT_ADDRESS: &str = "127.0.0.1:26000";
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

/// Logs in after the handshake. The real client sends a hash of the password, and how it makes
/// that hash isn't known yet, so the probe sends the password's own bytes in its place.
fn login(address: &str, name: &str, password: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect(address)?;
    println!("Connected to {address}");

    run_handshake(&mut stream)?;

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

    send(&mut stream, &message)?;
    println!("probe -> server  the login for {name}");

    // 2, then either the server's handshake or the reason the login was refused
    let values = read_values(&mut stream)?;

    if values.len() != 2 || values[0] != PyValue::PyInteger(2) {
        return Err(io::Error::other(
            "expected 2, then the server's handshake or a refusal",
        ));
    }

    if let PyValue::PyObjectEx { header, .. } = &values[1] {
        println!("The login was refused: {header}");
        return Ok(());
    }

    // What the real client answers after running the signed function
    let function_result = PyValue::PyTuple(vec![
        PyValue::PyString(b"44596".to_vec()),
        PyValue::PyString(Vec::new()),
        PyValue::PyNone,
    ]);

    send(&mut stream, &function_result)?;
    println!("probe -> server  {function_result}");

    // The acknowledgement with the session, then the session's starting state
    let values = read_values(&mut stream)?;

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
    Ok(())
}

/// Reads the server's replies and decodes them. The server hanging up is an error here.
fn read_values(stream: &mut TcpStream) -> io::Result<Vec<PyValue>> {
    let replies = read_replies(stream, QUIET_TIME)?;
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
    fn describes_what_it_cannot_decode() {
        assert_eq!(describe(&wire::encode(&PyValue::PyInteger(5))), "5");
        assert_eq!(describe(&[0x01]), "can't decode, BadHeader(1): 1 bytes");
    }
}
