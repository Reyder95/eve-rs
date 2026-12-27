//! One client's TCP connection, read as whole messages.

use std::fmt;
use std::io;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use wire::{FrameBuffer, FrameError, PyValue};

/// How much is read from the socket at a time. It lives inside each connection's task, so it's
/// kept small. Bigger messages just take a few reads.
const CHUNK_SIZE: usize = 16 * 1024;

#[derive(Debug)]
pub enum ConnectionError {
    Io(io::Error),
    Frame(FrameError),
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ConnectionError::Io(error) => write!(f, "{error}"),
            ConnectionError::Frame(error) => write!(f, "{error:?}"),
        }
    }
}

pub struct Connection {
    socket: TcpStream,
    frames: FrameBuffer,
}

impl Connection {
    pub fn new(socket: TcpStream) -> io::Result<Connection> {
        // EVE's messages are small, and waiting to batch them up would only add lag
        socket.set_nodelay(true)?;

        Ok(Connection {
            socket,
            frames: FrameBuffer::new(),
        })
    }

    /// The next whole message, or `None` once the client has closed the connection.
    pub async fn next_message(&mut self) -> Result<Option<Vec<u8>>, ConnectionError> {
        let mut chunk = [0_u8; CHUNK_SIZE];

        loop {
            match self.frames.next_message() {
                Ok(Some(message)) => return Ok(Some(message)),
                Ok(None) => {}
                Err(error) => return Err(ConnectionError::Frame(error)),
            }

            let count = match self.socket.read(&mut chunk).await {
                Ok(count) => count,
                Err(error) => return Err(ConnectionError::Io(error)),
            };

            if count == 0 {
                return Ok(None);
            }

            self.frames.push(&chunk[..count]);
        }
    }

    /// Encodes the value and sends it as one message.
    pub async fn send(&mut self, value: &PyValue) -> Result<(), ConnectionError> {
        let framed = match wire::frame(&wire::encode(value)) {
            Ok(framed) => framed,
            Err(error) => return Err(ConnectionError::Frame(error)),
        };

        match self.socket.write_all(&framed).await {
            Ok(()) => Ok(()),
            Err(error) => Err(ConnectionError::Io(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn connected() -> (Connection, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();

        let client = TcpStream::connect(address).await.unwrap();
        let (socket, _) = listener.accept().await.unwrap();

        (Connection::new(socket).unwrap(), client)
    }

    #[tokio::test]
    async fn messages_come_out_whole() {
        let (mut connection, mut client) = connected().await;

        let mut bytes = wire::frame(b"hello").unwrap();
        bytes.extend_from_slice(&wire::frame(b"world").unwrap());

        // The first message is cut in the middle of its length
        client.write_all(&bytes[..2]).await.unwrap();
        client.write_all(&bytes[2..]).await.unwrap();

        let first = connection.next_message().await.unwrap();
        let second = connection.next_message().await.unwrap();

        assert_eq!(first, Some(b"hello".to_vec()));
        assert_eq!(second, Some(b"world".to_vec()));
    }

    #[tokio::test]
    async fn sent_values_arrive_encoded_and_framed() {
        let (mut connection, mut client) = connected().await;
        let value = PyValue::PyString(b"OK CC".to_vec());

        connection.send(&value).await.unwrap();
        drop(connection);

        let mut received = Vec::new();
        client.read_to_end(&mut received).await.unwrap();

        assert_eq!(received, wire::frame(&wire::encode(&value)).unwrap());
    }

    #[tokio::test]
    async fn none_once_the_client_closes() {
        let (mut connection, client) = connected().await;
        drop(client);

        assert_eq!(connection.next_message().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_bad_length_is_an_error() {
        let (mut connection, mut client) = connected().await;
        client.write_all(&[0, 0, 0, 0]).await.unwrap();

        match connection.next_message().await {
            Err(ConnectionError::Frame(FrameError::BadLength(0))) => {}
            other => panic!("expected a bad length, got {other:?}"),
        }
    }
}
