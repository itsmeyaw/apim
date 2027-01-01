//! The rows and the detail of what WebSocket Routes told of, in the Logs view.

use mockaw_core::Method;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use crate::Window;
use crate::state::{Document, LogsAction, SocketEntry, SocketEvent, local_time};
use crate::theme::{Theme, space};
use crate::views::logs::{body, button, head, headers};
use crate::views::muted;
use crate::views::routes::METHOD_WIDTH;
use crate::views::widgets::lucide;

fn target(entry: &SocketEntry) -> String {
    let connection = &entry.connection;
    if connection.query.is_empty() {
        connection.path.clone()
    } else {
        format!("{}?{}", connection.path, connection.query)
    }
}

/// The two lines of a row, and what a screen reader calls it.
pub(super) fn row_lines(entry: &SocketEntry, theme: &Theme) -> (String, El, El) {
    let k = &theme.kit;
    let kind = text("WS")
        .font(k.ty.small_medium)
        .color(theme.method(Method::All))
        .min_w(METHOD_WIDTH);
    let path = text(target(entry))
        .font(k.ty.mono)
        .color(k.c.text_base)
        .truncate();
    let first = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(kind)
        .child(col().grow(1.0).min_w(0.0).child(path));
    let small = |words: String| text(words).font(k.ty.small).color(k.c.text_muted);
    let time = local_time(entry.time, "%H:%M:%S%.3f");
    let mut second = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(small(time))
        .child(small(entry.words()).color(k.c.info.fg));
    if let SocketEvent::Message { text, .. } = &entry.event {
        let start = text.lines().next().unwrap_or("").to_owned();
        second = second.child(col().grow(1.0).min_w(0.0).child(small(start).truncate()));
    }
    let label = format!("WS {} {}", entry.connection.path, entry.words());
    (label, first, second)
}

/// The Route the client connected to, and a way to it while that is there.
fn route_line(document: Option<&Document>, entry: &SocketEntry, theme: &Theme) -> (El, Option<El>) {
    let connection = &entry.connection;
    let known = document.is_some_and(|d| {
        let routes = &d.environment.routes;
        routes.iter().any(|r| r.uuid == connection.route_uuid)
    });
    let deleted = if known { "" } else { " (deleted)" };
    let path = connection.route_path.trim_start_matches('/');
    let words = format!("Route /{path}{deleted}");
    let go = known.then(|| {
        let route = connection.route_uuid.clone();
        let action = move || LogsAction::GoToRoute {
            route: route.clone(),
            response: String::new(),
        };
        button(
            ("Go to Route", &lucide::ARROW_RIGHT),
            "go-to-route",
            ButtonVariant::Neutral,
            action,
            theme,
        )
    });
    (muted(words, theme).key("answered-by"), go)
}

/// What the detail of one entry is made of, from the top.
pub(super) fn detail(
    window: &Window,
    document: Option<&Document>,
    entry: &SocketEntry,
    theme: &Theme,
) -> Vec<El> {
    let connection = &entry.connection;
    let happened = match &entry.event {
        SocketEvent::Connected => "Client connected".to_owned(),
        SocketEvent::Message { .. } => "Message from the client".to_owned(),
        SocketEvent::Closed { code, reason } if reason.is_empty() => {
            format!("Closed with code {code}")
        }
        SocketEvent::Closed { code, reason } => format!("Closed with code {code}: {reason}"),
    };
    let time = local_time(entry.time, "%Y-%m-%d %H:%M:%S%.3f");
    let summary = muted(format!("{happened} · {time}"), theme).key("summary");
    let message = body(
        window,
        ("Message", "message"),
        window.form.logs.request_body.as_ref(),
        |window| window.form.logs.request_body.as_mut(),
        theme,
    );
    let headers = headers(
        window,
        "Connection request headers",
        "request-headers",
        &connection.request_headers,
        theme,
    );
    let (route, go) = route_line(document, entry, theme);
    let request = format!("WS {}", target(entry));
    let head = head(request, [summary, route], go.into_iter().collect(), theme);
    std::iter::once(head)
        .chain(message)
        .chain(headers)
        .collect()
}
