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

pub(crate) use widgets::{MenuAt, pretty};

use std::path::Path;

use rune::{Cx, El, KeyPlatform, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::shell::SplitPane;
use rune_kit::{
    Button, ButtonVariant, Kit, ScrollBar, ScrollBarStyle, TooltipAppearance, TooltipStyle,
    native_menu_bar, root as with_overlays,
};

use crate::Window;
use crate::motion;
use crate::state::{Action, Columns, Content, OpenEnvironment, ThemeChoice, View};
use crate::theme::{Theme, space};

pub(crate) use library::ask_destination;
pub(crate) use route::Tab;

/// The sizes of the last frame's editor box, Route editor and header.
type Room = (Option<[f32; 2]>, Option<[f32; 2]>, Option<[f32; 2]>);

/// The height of a macOS titlebar.
const TITLEBAR: f32 = 28.0;

/// The strip the macOS window buttons lie on, which moves and zooms the window as a titlebar does.
fn title_strip(k: &Kit) -> El {
    let divider = el().w_full().h(1.0).fill(k.c.border_muted);
    col()
        .key("title-strip")
        .w_full()
        .h(TITLEBAR)
        .justify_end()
        .window_drag()
        .child(divider)
}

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
    motion::still(cx);
    let dark = match window.workspace.settings.theme {
        ThemeChoice::System => cx.system_dark(),
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
    };
    let theme = Theme::new(dark, cx.system_increased_contrast());
    let k = &theme.kit;
    // Rune's own tooltips rather than the system's, which the keyboard's focus does not open.
    cx.help_look(TooltipStyle::from_kit(k, TooltipAppearance::Standard).help_look());
    // Menus, open selects, dialogs and notices above the window.
    let mut layer = Vec::new();
    // The code editors need their height in points, and both kinds of tabs their width. Asking for
    // what the view does not have would lay out the whole window twice when the view changes.
    let view = window.workspace.view;
    let edits = matches!(view, View::Routes | View::Data | View::Callbacks);
    let room = (
        edits.then(|| cx.layout_size(widgets::BOX)).flatten(),
        (view == View::Routes)
            .then(|| cx.layout_size("route"))
            .flatten(),
        cx.layout_size("header"),
    );
    let columns = SplitPane::horizontal(
        window.workspace.columns.environments,
        environments::view(window, &theme, &mut layer),
        main_area(window, room, &theme, &mut layer),
    )
    .key("columns")
    .min_sizes(ENVIRONMENTS_MIN_WIDTH, MAIN_MIN_WIDTH)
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
    // Only macOS draws the window buttons over the content, and not in full screen.
    let strip = (cx.titlebar_inset() > 0.0).then(|| title_strip(k));
    let page = col()
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .on_drop_files(|window: &mut Window, files, tx| {
            window.dispatch(Action::Open(files.to_vec()), tx);
        })
        .children(strip)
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
    dialogs(window, &theme, &mut layer);
    motion::root(with_overlays(page, layer), cx.system_reduced_motion())
}

/// The dialogs that are open, over what is in `layer`.
fn dialogs(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let below = layer.len();
    library::offer(window, theme, layer);
    openapi::view(window, theme, layer);
    preferences::view(window, theme, layer);
    dialogs::views(window, theme, layer);
    update::dialog(window, theme, layer);
    palette::view(window, theme, layer);
    motion::dialogs(layer, below);
}

/// Whether one of the app's dialogs is open. Rune refuses drops then.
pub(crate) fn dialog_open(window: &Window) -> bool {
    let workspace = &window.workspace;
    let unwritten = |e: &OpenEnvironment| e.save.problem.is_some();
    let repairs = workspace.selected_environment();
    window.preferences.is_some()
        || window.specification.is_some()
        || window.palette.is_some()
        || window.duplicating
        || window.repairs_open && repairs.is_some_and(|e| !e.repairs.is_empty())
        || workspace.offer.is_some()
        || workspace.reimport.is_some()
        || workspace.update.open
        || workspace.quitting && workspace.unsaved().any(unwritten)
        || workspace
            .environments
            .iter()
            .any(|e| e.closing && unwritten(e))
}

fn main_area(window: &Window, room: Room, theme: &Theme, layer: &mut Vec<El>) -> El {
    let area = col()
        .key("main")
        .w_full()
        .h_full()
        .min_w(0.0)
        .children(notices::messages(window, theme));
    let Some(environment) = window.workspace.selected_environment() else {
        return area.child(library::welcome(theme));
    };
    let width = room.2.map(|[width, _]| width);
    let view = window.workspace.view;
    let header = header::view(environment, view, width, theme);
    let shown = content(window, environment, room, theme, layer);
    let tabs = col().key("view").w_full().grow(1.0).min_h(0.0).clip_x();
    let shown = col().w_full().h_full().child(shown);
    let shown = motion::tab(tabs, window.view_side, view.title().to_owned(), shown);
    area.child(header)
        .children(notices::environment(window, environment, theme))
        .child(shown)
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
            View::Logs => {
                let width = room.2.map(|[width, _]| width);
                logs::view(window, environment, width, theme, layer)
            }
        },
    }
}

/// The width in which the buttons above the Environments fit.
const ENVIRONMENTS_MIN_WIDTH: f32 = 224.0;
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

/// The title of a column, or of a part of a detail.
fn column_title(words: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let style = TextStyle {
        weight: 600.0,
        ..k.ty.ui
    };
    text(words.to_owned()).font(style).color(k.c.text_base)
}

/// What explains a title or a field, under it.
fn hint(words: &str, theme: &Theme) -> El {
    text(words.to_owned())
        .font(theme.kit.ty.caption())
        .color(theme.kit.c.text_muted)
        .wrap()
        .w_full()
}

/// A group of settings: its title, what it is `about`, and its fields.
fn section(words: &str, about: Option<&str>, fields: Vec<El>, theme: &Theme) -> El {
    let fields = (!fields.is_empty()).then(|| col().w_full().gap(space::FIELD).children(fields));
    col()
        .w_full()
        .gap(space::NEAR)
        .child(title(words, theme))
        .children(about.map(|about| hint(about, theme)))
        .children(fields)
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

/// The bar of what scrolls. It stays while there is more than fits, whatever the system says, as
/// nothing else tells that a list goes on. It is as thin as the space beside a selected row.
fn scroll_bar(k: &Kit) -> ScrollBarStyle {
    ScrollBarStyle::from_kit(k).width(4.0).always_visible()
}

/// Lets `column`, with all that is in it, scroll. The bar is over its end, so its padding has to
/// keep words clear of that.
fn scrolling(column: El, k: &Kit) -> El {
    column
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_bar_styled(scroll_bar(k))
}

/// [`scrolling`] for a column without padding, in a box that has some: the bar is in the padding of
/// the box. A field's edge is drawn just outside it and the column clips at its own, so that is a
/// little further out.
fn scrolling_within(column: El, k: &Kit) -> El {
    let column = column.padding(space::TIGHT).pr(space::NEAR);
    let out = -space::TIGHT;
    scrolling(column.mx(out).mr(-space::NEAR).mt(out), k)
}

/// The space inside a row of a list. The list is that much nearer to the edge of its column, which
/// keeps its words in line with everything above it.
const ROW_PADDING: f32 = space::NEAR;

/// What stands in a row for a named thing: its `name`, with `lines` about it under it, which are
/// read out as its description, `said`. None of them wraps.
fn entry(
    name: &str,
    title: El,
    (lines, said): (Vec<El>, String),
    action: impl Fn() -> Action + 'static,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let title = title
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .truncate()
        .help_when_truncated(name.to_owned())
        .w_full();
    col()
        .role("button")
        .label(name.to_owned())
        .description(said)
        .w_full()
        .px(ROW_PADDING)
        .py(space::NEAR)
        .gap(space::TIGHT)
        .radius(k.radius.md)
        .focusable(true)
        .press_on_return()
        .on_press(send(action))
        .child(title)
        .children(lines.into_iter().map(El::a11y_hidden))
}

/// A line under the name of an [`entry`].
fn detail(words: String, theme: &Theme) -> El {
    text(words)
        .font(theme.kit.ty.caption())
        .color(theme.kit.c.text_muted)
        .truncate()
}

/// The fill of a row, the same in every list.
fn marked(row: El, selected: bool, theme: &Theme) -> El {
    let c = &theme.kit.c;
    let row = row.radius(theme.kit.radius.md).focus_selected(selected);
    if selected {
        row.fill(c.surface_raised_hover)
    } else {
        row.hover(c.layer_02)
    }
}

/// A column that centres what it holds, both ways.
fn centered() -> El {
    col()
        .w_full()
        .h_full()
        .center()
        .gap(space::NEAR)
        .padding(space::GROUP)
}

fn muted(words: impl Into<String>, theme: &Theme) -> El {
    text(words.into())
        .font(theme.kit.ty.ui)
        .color(theme.kit.c.text_muted)
        .wrap()
}

/// A reason that follows a colon elsewhere, on its own.
fn sentence(reason: &str) -> String {
    let mut letters = reason.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).chain(['.']).collect()
}

fn failed(environment: &OpenEnvironment, reason: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    let id = environment.id;
    centered()
        .key("failed")
        .child(title("This file cannot be opened", theme))
        .child(muted(environment.path.display().to_string(), theme))
        .child(
            text(sentence(reason))
                .font(k.ty.ui)
                .color(k.c.danger.fg)
                .wrap()
                .selectable(true),
        )
        .child(
            row()
                .pt(space::NEAR)
                .gap(space::NEAR)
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
