//! The messages waiting to be sent to one chat client.

use std::sync::Arc;

use tokio::sync::Notify;
use tokio::sync::mpsc::{self, Receiver, Sender};

/// A client that falls further behind than this is disconnected. It connects again by itself.
const MOST_WAITING: usize = 256;

#[derive(Clone)]
pub struct Outbox {
    messages: Sender<Arc<str>>,
    closed: Arc<Notify>,
}

impl Outbox {
    pub fn new() -> (Self, Receiver<Arc<str>>) {
        let (messages, waiting) = mpsc::channel(MOST_WAITING);

        let outbox = Outbox {
            messages,
            closed: Arc::new(Notify::new()),
        };

        (outbox, waiting)
    }

    pub fn send(&self, message: impl Into<Arc<str>>) {
        if self.messages.try_send(message.into()).is_err() {
            self.close();
        }
    }

    /// Disconnects the client.
    pub fn close(&self) {
        self.closed.notify_one();
    }

    pub async fn closed(&self) {
        self.closed.notified().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_client_that_falls_behind_is_disconnected() {
        let (outbox, mut waiting) = Outbox::new();

        for _ in 0..=MOST_WAITING {
            outbox.send("hello");
        }

        outbox.closed().await;

        assert_eq!(waiting.recv().await.as_deref(), Some("hello"));
        assert_eq!(waiting.len(), MOST_WAITING - 1);
    }
}
