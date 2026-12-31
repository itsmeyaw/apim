//! The window, one module for each region.

mod body;
mod callbacks;
pub(crate) mod commands;
mod data;
mod dialogs;
mod environments;
mod footer;
mod fuzzy;
mod header;
mod headers;
mod library;
mod logs;
mod master;
mod notices;
pub(crate) mod openapi;
pub(crate) mod palette;
pub(crate) mod preferences;
mod proxy;
mod route;
mod routes;
mod settings;
mod socket_log;
mod status;
mod update;
mod widgets;

pub(crate) use widgets::pretty;

use std::path::Path;

use rune::{Cx, El, KeyPlatform, TextStyle, Tx, col, el, row, text};
use rune_kit::shell::SplitPane;
use rune_kit::{Button, ButtonVariant, Kit, native_menu_bar, root as with_overlays};

use crate::Window;
use crate::state::{Action, Columns, Content, OpenEnvironment, ThemeChoice, View};
use crate::theme::Theme;

pub(crate) use route::Tab;

/// The sizes of the last frame's editor box and Route editor.
type Room = (Option<[f32; 2]>, Option<[f32; 2]>);

/// A handler that sends an [`Action`] to the state.
fn send(action: impl Fn() -> Action + 'static) -> impl Fn(&mut Window, &mut Tx) + 'static {
    move |window: &mut Window, tx: &mut Tx| window.dispatch(action(), tx)
}

/// The menu bar in the window, only where the system shows none, as on most Linux desktops.
fn menu_bar(window: &Window, cx: &mut Cx<Window>, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    let items = commands::menu_items(KeyPlatform::current(), &window.workspace);
    let bar = native_menu_bar(
        "menubar",
        &items,
        &window.menubar,
        |window: &mut Window| &mut window.menubar,
        cx,
        k,
        layer,
    )?;
    let divider = el().w_full().h(1.0).fill(k.c.border_muted);
    Some(col().key("menubar-row").w_full().child(bar).child(divider))
}

pub(crate) fn root(window: &Window, cx: &mut Cx<Window>) -> El {
    // Return presses the focused control, not only Space.
    cx.press_on_return();
    let dark = match window.workspace.settings.theme {
        ThemeChoice::System => cx.system_dark(),
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
    };
    let theme = Theme::new(dark, cx.system_increased_contrast());
    let k = &theme.kit;
    // Menus, open selects, dialogs and notices above the window.
    let mut layer = Vec::new();
    // The code editors need their height in points, and the Response tabs their width.
    let room = (cx.layout_size(widgets::BOX), cx.layout_size("route"));
    let columns = SplitPane::horizontal(
        window.workspace.columns.environments,
        environments::view(window, &theme, &mut layer),
        main_area(window, room, &theme, &mut layer),
    )
    .key("columns")
    .min_sizes(200.0, MAIN_MIN_WIDTH)
    .label("Resize the Environment column")
    .tab_stop(true)
    .divider_color(k.c.border_muted)
    .on_change_tx(|window: &mut Window, environments, tx| {
        let columns = Columns {
            environments,
            ..window.workspace.columns
        };
        window.dispatch(Action::Resize(columns), tx);
    })
    .build(k);
    let bar = menu_bar(window, cx, k, &mut layer);
    let page = col()
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .on_drop_files(|window: &mut Window, files, tx| {
            window.dispatch(Action::Open(files.to_vec()), tx);
        })
        .children(bar)
        .child(
            col()
                .key("panes")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(columns),
        )
        .child(footer::view(&window.workspace, &theme).key("foot"));
    library::offer(window, &theme, &mut layer);
    openapi::view(window, &theme, &mut layer);
    preferences::view(window, &theme, &mut layer);
    dialogs::views(window, &theme, &mut layer);
    update::dialog(window, &theme, &mut layer);
    palette::view(window, &theme, &mut layer);
    with_overlays(page, layer)
}

fn main_area(window: &Window, room: Room, theme: &Theme, layer: &mut Vec<El>) -> El {
    let area = col()
        .key("main")
        .w_full()
        .h_full()
        .min_w(0.0)
        .children(notices::messages(window, theme))
        .children(update::notice(window, theme));
    let Some(environment) = window.workspace.selected_environment() else {
        return area.child(library::welcome(theme));
    };
    area.child(header::view(environment, window.workspace.view, theme))
        .children(notices::environment(window, environment, theme))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content(
            window,
            environment,
            room,
            theme,
            layer,
        )))
}

fn content(
    window: &Window,
    environment: &OpenEnvironment,
    room: Room,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let view = window.workspace.view;
    match &environment.content {
        Content::Loading => centered().child(muted("Loading…", theme)),
        Content::Failed(reason) => failed(environment, reason, theme),
        Content::Loaded(document) => match view {
            View::Routes => SplitPane::horizontal(
                window.workspace.columns.routes,
                routes::view(window, document, theme, layer),
                route::view(window, document, room, theme, layer),
            )
            .key("route-columns")
            .min_sizes(220.0, 360.0)
            .label("Resize the Route column")
            .tab_stop(true)
            .divider_color(k.c.border_muted)
            .on_change_tx(|window: &mut Window, routes, tx| {
                let columns = Columns {
                    routes,
                    ..window.workspace.columns
                };
                window.dispatch(Action::Resize(columns), tx);
            })
            .build(k),
            View::Data => data::view(window, document, room.0, theme),
            View::Headers => headers::view(window, theme),
            View::Callbacks => callbacks::view(window, document, room.0, theme, layer),
            View::Proxy => proxy::view(window, document, theme),
            View::Settings => settings::view(window, &document.environment, theme, layer),
            View::Logs => logs::view(window, environment, theme),
        },
    }
}

/// The width the area right of the Environment column keeps.
const MAIN_MIN_WIDTH: f32 = 660.0;

/// Shows a file in the system's file manager.
fn reveal(window: &mut Window, path: &Path, tx: &mut Tx) {
    if let Err(error) = tx.reveal_path(path) {
        let message = format!("Cannot show {}: {error}.", path.display());
        window.dispatch(Action::Failed(message), tx);
    }
}

/// The name of a tab with how much is in it.
fn counted(name: &str, count: usize) -> String {
    match count {
        0 => name.to_owned(),
        count => format!("{name} ({count})"),
    }
}

/// The title of a column.
fn column_title(words: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let style = TextStyle {
        weight: 600.0,
        ..k.ty.ui
    };
    text(words.to_owned()).font(style).color(k.c.text_base)
}

/// The title of a group of settings, or of what an empty view says.
fn title(words: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let style = TextStyle {
        weight: 600.0,
        ..k.ty.body_medium
    };
    text(words.to_owned()).font(style).color(k.c.text_strong)
}

/// A column that centres what it holds, both ways.
fn centered() -> El {
    col().w_full().h_full().center().gap(10.0).padding(24.0)
}

fn muted(words: impl Into<String>, theme: &Theme) -> El {
    text(words.into())
        .font(theme.kit.ty.ui)
        .color(theme.kit.c.text_muted)
        .wrap()
}

fn failed(environment: &OpenEnvironment, reason: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let id = environment.id;
    centered()
        .key("failed")
        .child(
            text("This file cannot be opened")
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
        .child(muted(environment.path.display().to_string(), theme))
        .child(
            text(reason.to_owned())
                .font(k.ty.ui)
                .color(k.c.danger.fg)
                .wrap()
                .selectable(true),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    Button::new("Try again")
                        .variant(ButtonVariant::Neutral)
                        .on_press(send(move || Action::Retry(id)))
                        .build(k)
                        .key("retry"),
                )
                .child(
                    Button::new("Close")
                        .variant(ButtonVariant::Ghost)
                        .on_press(send(move || Action::Close(id)))
                        .build(k)
                        .key("close-failed"),
                ),
        )
}
