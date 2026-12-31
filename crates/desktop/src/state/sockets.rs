//! What the WebSocket Routes of a Mock Server tell of. These are not Transactions: the server keeps
//! none of them, so the Logs do.

use std::sync::Arc;
use std::time::SystemTime;

use mockaw_server::WebSocketConnection;

/// A client's connection, a message from it, or the end of it.
#[derive(Debug)]
pub struct SocketEntry {
    pub time: SystemTime,
    pub connection: Arc<WebSocketConnection>,
    pub event: SocketEvent,
}

#[derive(Debug)]
pub enum SocketEvent {
    Connected,
    /// From the client. What a Route sends is not told of.
    Message {
        text: String,
        truncated: bool,
    },
    Closed {
        code: u16,
        reason: String,
    },
}

impl SocketEntry {
    /// What happened, in words.
    pub fn words(&self) -> String {
        match &self.event {
            SocketEvent::Connected => "Connected".to_owned(),
            SocketEvent::Message { .. } => "Message".to_owned(),
            SocketEvent::Closed { code, .. } => format!("Closed {code}"),
        }
    }

    /// What the filter looks at.
    pub(super) fn searched(&self) -> String {
        let connection = &self.connection;
        let mut text = format!(
            "websocket ws {}?{} {}",
            connection.path,
            connection.query,
            self.words()
        );
        for (name, value) in connection.request_headers.pairs() {
            text.extend(["\n", &name, ": ", &value]);
        }
        let said = match &self.event {
            SocketEvent::Connected => "",
            SocketEvent::Message { text, .. } => text,
            SocketEvent::Closed { reason, .. } => reason,
        };
        text.push('\n');
        text.push_str(said);
        text
    }
}
