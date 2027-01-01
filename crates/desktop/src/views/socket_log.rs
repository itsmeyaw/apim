//! The rows and the detail of what WebSocket Routes told of, in the Logs view.

use mockaw_core::Method;
use rune::El;

use crate::Window;
use crate::state::{Document, SocketEntry, SocketEvent, local_time};
use crate::theme::Theme;
use crate::views::logs::{
    Lines, body, head, headers, lines, route_button, scrolled, without_prefix,
};

fn target(entry: &SocketEntry) -> String {
    let connection = &entry.connection;
    if connection.query.is_empty() {
        connection.path.clone()
    } else {
        format!("{}?{}", connection.path, connection.query)
    }
}

/// What a screen reader calls the row, what it says of it, and its two lines.
pub(super) fn row_lines(
    entry: &SocketEntry,
    prefix: &str,
    theme: &Theme,
) -> (String, String, [El; 2]) {
    let k = &theme.kit;
    let mut words = entry.words();
    if let SocketEvent::Message { text, .. } = &entry.event
        && let Some(start) = text.lines().next().filter(|start| !start.is_empty())
    {
        words = format!("{words}: {start}");
    }
    let path = target(entry);
    let said = Lines {
        method: ("WS", theme.method(Method::All)),
        short: without_prefix(&path, prefix),
        path,
        status: None,
        time: local_time(entry.time, "%H:%M:%S"),
        became: (words, k.c.text_muted),
    };
    let lines = lines(said, k);
    let label = format!("WS {} {}", entry.connection.path, entry.words());
    (label, String::new(), lines)
}

/// A way to the Route the client connected to, while that is there.
fn go_to_route(document: Option<&Document>, entry: &SocketEntry, theme: &Theme) -> Option<El> {
    let route = &entry.connection.route_uuid;
    let mut routes = document?.environment.routes.iter();
    routes.any(|r| &r.uuid == route).then(|| {
        let to = (route.clone(), String::new());
        route_button(("Go to Route", "go-to-route"), to, theme)
    })
}

/// What happened, as a sentence, and the same in more detail.
fn summary(entry: &SocketEntry, route_is_there: bool) -> (String, String) {
    let happened = match &entry.event {
        SocketEvent::Connected => "Client connected".to_owned(),
        SocketEvent::Message { .. } => "Message from the client".to_owned(),
        SocketEvent::Closed { code, reason } if reason.is_empty() => {
            format!("Closed with code {code}")
        }
        SocketEvent::Closed { code, reason } => format!("Closed with code {code}, {reason},"),
    };
    let time = local_time(entry.time, "%H:%M:%S");
    let deleted = if route_is_there {
        ""
    } else {
        " The Route was deleted."
    };
    let route = entry.connection.route_path.trim_start_matches('/');
    let more = local_time(entry.time, "%Y-%m-%d %H:%M:%S%.3f");
    (
        format!("{happened} at {time}.{deleted}"),
        format!("{more}, Route /{route}"),
    )
}

/// What the detail of one entry is made of, from the top. It has only the one side.
pub(super) fn detail(
    window: &Window,
    document: Option<&Document>,
    entry: &SocketEntry,
    theme: &Theme,
) -> Vec<El> {
    let message = body(
        window,
        ("Message", "message"),
        window.form.logs.request_body.as_ref(),
        |window| window.form.logs.request_body.as_mut(),
        theme,
    );
    let part = ("Connection headers", "request-headers");
    let headers = headers(window, part, &entry.connection.request_headers, theme);
    let go = go_to_route(document, entry, theme);
    let head = head(
        ("WS", theme.method(Method::All)),
        target(entry),
        summary(entry, go.is_some()),
        go.into_iter().collect(),
        theme,
    );
    let parts = message.into_iter().chain(headers).collect();
    vec![head, scrolled(parts, &theme.kit)]
}
