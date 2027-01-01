//! The window, one module for each region.

mod body;
mod callbacks;
pub(crate) mod commands;
mod data;
mod dialogs;
mod environments;
mod fuzzy;
mod header;
mod headers;
mod library;
mod logs;
mod notices;
pub(crate) mod openapi;
pub(crate) mod palette;
pub(crate) mod preferences;
mod proxy;
mod route;
mod routes;
mod settings;
mod setup;
mod socket_log;
mod status;
mod strip;
mod update;
pub(crate) mod widgets;

pub(crate) use widgets::{MenuAt, pretty};
use widgets::{blank, says};

use std::ops::Range;
use std::path::Path;

use rune::{
    Color, Cx, El, KeyPlatform, ScrollSpec, TextDecoration, TextStyle, Tx, col, el, row, text,
};
use rune_kit::shell::SplitPane;
use rune_kit::{
    Button, ButtonVariant, Kit, ScrollBar, ScrollBarStyle, TooltipAppearance, TooltipStyle,
    native_menu_bar, root as with_overlays,
};

use crate::motion;
use crate::state::{Action, Columns, Content, OpenEnvironment, ThemeChoice, View};
use crate::theme::{Theme, size, space};
use crate::{Place, Window};

pub(crate) use library::ask_destination;
pub(crate) use logs::{Half, focused_request, keep_focus};
pub(crate) use route::{About, Tab, reveal as reveal_response};
pub(crate) use strip::reveal as reveal_tab;

/// The sizes of the last frame's editor box and Route editor.
type Room = (Option<[f32; 2]>, Option<[f32; 2]>);

/// The space between the sidebar and the panel, which is what is dragged.
const GRIP: f32 = space::NEAR;
/// The panel from which there is a list beside a Route.
const WITH_LIST: f32 = 690.0;
/// What a Route keeps beside the list.
const ROUTE_LEAST: f32 = 440.0;
/// The list of Logs and Setup in a narrower panel.
const LIST_MOST: f32 = 228.0;
/// The tabs Routes, Logs and Setup, about. What is to their right has to fit in the rest.
const FIXED_TABS: f32 = 192.0;

/// How wide the columns are in this frame.
struct Widths {
    /// The width that the sidebar and the panel share.
    both: f32,
    sidebar: f32,
    panel: f32,
    list: f32,
    /// Whether the list of Routes is beside a Route.
    beside: bool,
}

impl Widths {
    fn new(window: f32, columns: Columns) -> Self {
        let both = window - GRIP - space::NEAR;
        let sidebar = columns.environments;
        let panel = both - sidebar;
        let beside = panel >= WITH_LIST;
        let most = if beside {
            panel - ROUTE_LEAST
        } else {
            LIST_MOST
        };
        Self {
            both,
            sidebar,
            panel,
            list: columns.list.min(most),
            beside,
        }
    }

    /// Whether `count` tabs of Routes do not fit, each of them at `least` so wide.
    fn overflow(&self, count: u16, least: f32) -> bool {
        let fixed = if self.beside { self.list } else { FIXED_TABS };
        fixed + f32::from(count) * (least + space::NEAR) > self.panel
    }
}

/// What lies at the top of the window. On macOS it drags and zooms the window as a titlebar does.
fn titlebar(strip: El) -> El {
    let strip = strip.w_full().h(size::STRIP);
    if cfg!(target_os = "macos") {
        strip.window_drag()
    } else {
        strip
    }
}

/// The tabs above the panel.
fn title_strip(window: &Window, widths: &Widths, theme: &Theme, layer: &mut Vec<El>) -> El {
    let open = window.workspace.selected_environment();
    let document = open.and_then(OpenEnvironment::document);
    let tabs = document.map(|document| strip::view(window, document, widths, theme, layer));
    titlebar(row().key("title-strip").items_center().children(tabs))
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
    let widths = Widths::new(cx.window_size().0, window.workspace.columns);
    window.list_beside.set(widths.beside);
    // The code editors need their height in points, and the tabs of a Response their width. Asking
    // for what the view does not have would lay out the whole window twice when the view changes.
    let view = window.workspace.view;
    let route = window.workspace.document().and_then(|d| d.route.as_ref());
    let routes = view == View::Routes && route.is_some();
    let edits = routes || matches!(view, View::Data | View::Callbacks);
    let room = (
        edits.then(|| cx.layout_size(widgets::BOX)).flatten(),
        routes.then(|| cx.layout_size("route")).flatten(),
    );
    let strip = title_strip(window, &widths, &theme, &mut layer);
    // The window's own buttons are above the sidebar, but not in full screen or on other systems.
    let buttons = (cx.titlebar_inset() > 0.0).then(|| titlebar(el().key("window-buttons")));
    let sidebar = environments::view(window, cx, &theme, &mut layer);
    // The space below is theirs, so that what is dragged between them reaches the window's edge.
    let sidebar = col()
        .w_full()
        .h_full()
        .pb(space::NEAR)
        .children(buttons)
        .child(sidebar.grow(1.0).min_h(0.0));
    let panel = panel(window, room, &widths, &theme, &mut layer);
    let panel = col()
        .w_full()
        .h_full()
        .pb(space::NEAR)
        .child(strip)
        .child(panel.grow(1.0).min_h(0.0));
    let columns = with_sidebar(sidebar, panel, &widths, &theme);
    let bar = menu_bar(window, cx, k, &mut layer);
    let page = col()
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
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
                .pr(space::NEAR)
                .child(columns),
        );
    dialogs(window, &theme, &mut layer);
    motion::root(with_overlays(page, layer), cx.system_reduced_motion())
}

/// The `sidebar` and the `panel`, with what is dragged between them.
fn with_sidebar(sidebar: El, panel: El, widths: &Widths, theme: &Theme) -> El {
    let both = widths.both;
    SplitPane::horizontal(widths.sidebar / both, sidebar, panel)
        .key("columns")
        .divider_width(GRIP)
        .handle_size(GRIP)
        .min_sizes(Columns::ENVIRONMENTS.0, both - Columns::ENVIRONMENTS.1)
        .label("Resize the sidebar")
        .tab_stop(true)
        .divider_color(Color::TRANSPARENT)
        .active_color(Color::TRANSPARENT)
        .on_change_tx(move |window: &mut Window, share, tx| {
            let columns = Columns {
                environments: share * both,
                ..window.workspace.columns
            };
            window.dispatch(Action::Resize(columns), tx);
        })
        .build(&theme.kit)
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
    window.preferences.is_some()
        || window.specification.is_some()
        || window.palette.is_some()
        || window.duplicating
        || dialogs::listed(window).is_some()
        || workspace.offer.is_some()
        || workspace.reimport.is_some()
        || workspace.update.open
        || workspace.quitting && workspace.unsaved().any(unwritten)
        || workspace
            .environments
            .iter()
            .any(|e| e.closing && unwritten(e))
}

/// What is worked in, on the right.
fn panel(window: &Window, room: Room, widths: &Widths, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let box_ = col()
        .key("main")
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .radius(k.radius.lg);
    // Apart, as what clips at the corners would also cut the shadow.
    let area = col().w_full().h_full().min_w(0.0).clip_rounded(k.radius.lg);
    let area = panel_content(window, area, (room, widths), theme, layer);
    k.elevate(box_, &k.elevation.raised).child(area)
}

/// The notices and the view, in `area`.
fn panel_content(
    window: &Window,
    area: El,
    (room, widths): (Room, &Widths),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let messages: Vec<El> = notices::messages(window, theme).into_iter().collect();
    let Some(environment) = window.workspace.selected_environment() else {
        let bands = bands(messages, false);
        return area.children(bands).child(library::welcome(theme));
    };
    let place = window.place();
    // All there is to say about a Mock Server is above the list of its Routes.
    let header = (place == Place::Routes).then(|| header::view(window, environment, theme));
    let shown = content(window, environment, (room, widths), theme, layer);
    let frame = col().key("view").w_full().grow(1.0).min_h(0.0).clip_x();
    let shown = col().w_full().h_full().child(shown);
    let shown = motion::tab(frame, window.view_side, format!("{place:?}"), shown);
    let about = notices::environment(window, environment, theme);
    let bands = bands(
        messages.into_iter().chain(about).collect(),
        header.is_some(),
    );
    area.children(header).children(bands).child(shown)
}

/// The `notices`, if there are any. Their words are in line with the titles of the panel.
fn bands(notices: Vec<El>, under_header: bool) -> Option<El> {
    (!notices.is_empty()).then(|| {
        col()
            .key("notices")
            .w_full()
            .px(space::NEAR)
            .pt(if under_header { 0.0 } else { space::NEAR })
            .pb(space::NEAR)
            .gap(space::NEAR)
            .children(notices)
    })
}

fn content(
    window: &Window,
    environment: &OpenEnvironment,
    (room, widths): (Room, &Widths),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let document = match &environment.content {
        Content::Loading => return centered().child(muted("Loading…", theme)),
        Content::Failed(reason) => return failed(environment, reason, theme),
        Content::Loaded(document) => document,
    };
    let view = window.workspace.view;
    let page = match view {
        View::Routes => {
            routes::row_menu(window, document, theme, layer);
            let list = (document.route.is_none() || widths.beside)
                .then(|| routes::view(window, document, theme));
            if document.route.is_none() {
                return list.unwrap_or_else(col);
            }
            let route = route::view(window, document, room, theme, layer);
            return match list {
                Some(list) => beside(list, route, widths, theme),
                None => route,
            };
        }
        View::Logs => return logs::view(window, environment, widths, theme, layer),
        View::Data => data::view(window, document, room.0, theme),
        View::Headers => headers::view(window, theme),
        View::Callbacks => callbacks::view(window, document, room.0, theme, layer),
        View::Proxy => proxy::view(window, document, theme),
        View::Settings => settings::view(window, &document.environment, theme, layer),
    };
    let list = setup::list(window, view, document, theme, layer);
    beside(list, page, widths, theme)
}

/// A `list` and what is `shown` of it. The line between them is at the same place everywhere.
fn beside(list: El, shown: El, widths: &Widths, theme: &Theme) -> El {
    /// The line itself.
    const LINE: f32 = 1.0;
    let both = widths.panel - LINE;
    let (least, most) = Columns::LIST;
    SplitPane::horizontal(widths.list / both, list, shown)
        .key("list-columns")
        .min_sizes(least, (both - most).max(ROUTE_LEAST.min(both - least)))
        .label("Resize the list")
        .tab_stop(true)
        .divider_color(theme.kit.c.border_muted)
        .active_color(theme.kit.c.border_muted)
        .on_change_tx(move |window: &mut Window, share, tx| {
            let columns = Columns {
                list: share * both,
                ..window.workspace.columns
            };
            window.dispatch(Action::Resize(columns), tx);
        })
        .build(&theme.kit)
}

/// The top of a pane: what it is about, then what can be done with it.
fn pane_header(title: El, actions: Vec<El>) -> El {
    row()
        .w_full()
        .h(size::HEADER)
        .pl(space::EDGE)
        .pr(space::APART)
        .gap(space::NEAR)
        .items_center()
        .child(title.grow(1.0).min_w(0.0))
        .children(actions)
}

/// The title in a [`pane_header`].
fn pane_title(words: &str, theme: &Theme) -> El {
    let k = &theme.kit;
    text(words.to_owned())
        .font(k.ty.ui_medium)
        .color(k.c.text_strong)
}

/// The quiet heading of a group of rows in a list, with the button that adds one.
fn group(words: &str, add: El, theme: &Theme) -> El {
    let k = &theme.kit;
    row()
        .w_full()
        .h(size::SMALL)
        .pl(ROW_PADDING)
        .items_center()
        .justify_between()
        .child(
            text(words.to_owned())
                .font(k.ty.small)
                .color(k.c.text_muted),
        )
        .child(add)
}

/// Shows a file in the system's file manager.
fn reveal(window: &mut Window, path: &Path, tx: &mut Tx) {
    if let Err(error) = tx.reveal_path(path) {
        let message = format!("Cannot show {}: {error}.", path.display());
        window.dispatch(Action::Failed(message), tx);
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
    let column = column.padding(space::TIGHT).pr(space::APART);
    let out = -space::TIGHT;
    scrolling(column.mx(out).mr(-space::APART).mt(out), k)
}

/// Lets the keyboard get to a `list` that only has words, to scroll it.
fn read(list: El, label: &str, k: &Kit) -> El {
    let list = list.role("group").label(label).focusable(true);
    k.focus_ring(list.radius(k.radius.sm), RING, -RING)
}

/// [`scrolling`] for rows in a padded box: their words are in line with those above them, and what
/// marks a row is in the padding of the box, with the bar beside it.
fn scrolling_rows(column: El, k: &Kit) -> El {
    let column = column.pr(space::EDGE - space::NEAR);
    scrolling(column.ml(-space::NEAR).mr(-space::EDGE), k)
}

/// The space inside a row of a list. The list is that much nearer to the edge of its column, which
/// keeps its words in line with everything above it.
const ROW_PADDING: f32 = space::NEAR;

/// Where a text first has `wanted` in it, which is in lower case.
fn found(text: &str, wanted: &str) -> Option<Range<usize>> {
    text.char_indices().find_map(|(start, _)| {
        let mut left = wanted;
        for (at, letter) in text[start..].char_indices() {
            for lower in letter.to_lowercase() {
                left = left.strip_prefix(lower)?;
            }
            if left.is_empty() {
                return Some(start..start + at + letter.len_utf8());
            }
        }
        None
    })
}

/// The line under what was found in a text.
fn found_line(found: Range<usize>, k: &Kit) -> TextDecoration {
    TextDecoration::underline(found)
        .color(k.c.border_focus)
        .thickness(2.0)
        .offset(3.0)
}

/// How wide the focus ring of a row is. It lies inside the row, on its fill, as the edge of a list
/// would cut off a ring around it.
const RING: f32 = 2.0;

/// The fill and the focus ring of a row, the same in every list.
fn marked(row: El, selected: bool, theme: &Theme) -> El {
    let (k, color) = (&theme.kit, theme.row(selected));
    let row = row
        .radius(k.radius.md)
        .focus_ring(RING, -RING, k.c.border_focus)
        .focus_selected(selected);
    if selected {
        row.fill(color)
    } else {
        row.hover(color)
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
    let path = muted(environment.path.display().to_string(), theme).selectable(true);
    let why = text(sentence(reason))
        .font(k.ty.ui)
        .color(k.c.danger.fg)
        .wrap()
        .selectable(true);
    let again = Button::new("Try again")
        .variant(ButtonVariant::Submit)
        .on_press(send(move || Action::Retry(id)))
        .build(k)
        .key("retry");
    let close = Button::new("Close")
        .variant(ButtonVariant::Neutral)
        .on_press(send(move || Action::Close(id)))
        .build(k)
        .key("close-failed");
    blank([
        says("This file cannot be opened", [path, why], theme),
        row().gap(space::NEAR).child(again).child(close),
    ])
    .key("failed")
}

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn what_was_looked_for_is_found_in_a_name_whatever_its_case() {
        for (name, wanted, at) in [
            ("Bookshop API", "shop", Some(4..8)),
            ("Bookshop API", "api", Some(9..12)),
            ("Ääh Öl", "öl", Some(6..9)),
            ("sshop", "shop", Some(1..5)),
            ("Bookshop", "", None),
            ("Bookshop", "shops", None),
        ] {
            assert_eq!(found(name, wanted), at, "{wanted} in {name}");
        }
    }
}
