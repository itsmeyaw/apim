//! WebSocket Routes. Expected values were recorded from Mockoon 9.12.0 (MIT licence, see
//! `THIRD_PARTY_NOTICES.md`), except where `docs/known-differences.md` says otherwise.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::support::{response, start, uuid};

/// How long anything may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// A WebSocket Route; `changes` replaces properties.
fn socket(endpoint: &str, responses: &[Value], changes: Value) -> Value {
    let mut route = json!({
        "uuid": uuid(&format!("ws {endpoint}")),
        "type": "ws",
        "method": "",
        "endpoint": endpoint,
        "responses": responses,
    });
    if let (Some(target), Value::Object(changes)) = (route.as_object_mut(), changes) {
        target.extend(changes);
    }
    route
}

type Client = WebSocketStream<TcpStream>;

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn connect(address: SocketAddr, path: &str) -> Client {
    let stream = TcpStream::connect(address).await.expect("connects");
    let url = format!("ws://{address}{path}");
    let (client, _) = client_async(url, stream).await.expect("upgrades");
    client
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn say(client: &mut Client, text: &str) {
    client.send(Message::text(text)).await.expect("sends");
}

/// The next message that is not a ping or pong.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn next(client: &mut Client) -> Message {
    let next = async {
        loop {
            match client.next().await.expect("open").expect("reads") {
                Message::Ping(_) | Message::Pong(_) => {}
                message => return message,
            }
        }
    };
    timeout(PATIENCE, next).await.expect("answers in time")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn hear(client: &mut Client) -> String {
    let message = next(client).await;
    message.into_text().expect("text").as_str().to_owned()
}

#[tokio::test]
async fn each_message_gets_a_reply() {
    let echo = response("ECHO: {{bodyRaw}}");
    let server = start(&[socket("test/ws/echo", &[echo], json!({}))], json!({})).await;
    let mut client = connect(server.address(), "/test/ws/echo").await;
    for message in ["one", "two"] {
        say(&mut client, message).await;
        assert_eq!(hear(&mut client).await, format!("ECHO: {message}"));
    }
}
