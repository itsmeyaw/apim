//! The tabs above the panel: Routes, Logs and Setup, then every open Route.

use mockaw_core::Route;
use rune::{El, ScrollFade, Tx, col, el, memo, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit, MenuItem};

use crate::Window;
use crate::motion;
use crate::state::{Action, Document, OpenEnvironment, View};
use crate::theme::{Theme, naming, size, space};
use crate::views::commands::Command;
use crate::views::over::{Menu, close_menu};
use crate::views::routes::method_label;
use crate::views::widgets::{MenuAt, OpenMenu, lucide, menu, on_hover, with_keys};
use crate::views::{Widths, send};

/// The tab of a Route gets no narrower than this. What does not fit then scrolls.
const LEAST: f32 = 112.0;
const MOST: f32 = 224.0;
/// How much of its surplus the tab that is shown gives up, where the others give up all of theirs.
const KEEPS: f32 = 0.01;
/// Over which the end of a name fades, and the end of the tabs where there are more.
const FADE: f32 = 16.0;
/// The line between two tabs.
const DIVIDER: [f32; 2] = [1.5, 12.0];
/// The key of what the tabs of the Routes scroll in.
const OPEN: &str = "open-routes";
/// The key of the button that lists all open Routes.
const MORE: &str = "open-routes-more";

/// Brings the tab of a Route into sight.
pub(crate) fn reveal(uuid: &str, tx: &mut Tx) {
    tx.scroll_into_view_in(OPEN, key(uuid));
}

/// The key of the tab of a Route.
pub(super) fn key(uuid: &str) -> String {
    format!("tab-{uuid}")
}

/// What is the same for every tab. The line before it goes where a fill already parts the two.
fn tab(name: &str, selected: bool, divided: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let [width, height] = DIVIDER;
    let line = divided.then(|| {
        // It comes and goes before the other parts of the tab. All of them have keys, as else each
        // would go on with what the one before it was doing.
        let line = el()
            .key("tab-line")
            .absolute(-(space::NEAR + width) / 2.0, (size::CONTROL - height) / 2.0)
            .size(width, height)
            .radius(width / 2.0)
            .fill(theme.divider())
            .group_opacity(1.0, 0.0)
            .a11y_hidden();
        motion::hover_at_once(line)
    });
    let tab = row()
        .role("tab")
        .label(name.to_owned())
        .focus_selected(selected)
        .focusable(true)
        // Inside its edge, as what scrolls would cut it.
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .hover_group()
        .h(size::CONTROL)
        .pl(space::NEAR)
        .items_center()
        .radius(k.radius.md)
        .children(line);
    if selected {
        tab.fill(k.c.layer_01)
    } else {
        tab.hover(k.c.hover)
    }
}

fn fixed(window: &Window, shown: Option<View>, widths: &Widths, theme: &Theme) -> El {
    let k = &theme.kit;
    let setup = window.workspace.selected_environment().map(|e| e.setup);
    let tabs = [
        ("Routes", View::Routes),
        ("Logs", View::Logs),
        ("Setup", setup.unwrap_or(View::Settings)),
    ];
    let at = |view: View| match view {
        View::Routes => 0,
        View::Logs => 1,
        _ => 2,
    };
    let selected = shown.map(at);
    let tabs = tabs.into_iter().enumerate().map(|(index, (name, view))| {
        let picked = selected == Some(index);
        let divided = index > 0 && !picked && selected != Some(index - 1);
        tab(name, picked, divided, theme)
            .key(name)
            .pr(space::NEAR)
            .on_press(send(move || Action::Show(view)))
            .role("tab")
            .child(
                text(name)
                    .key("tab-words")
                    .font(k.ty.ui_medium)
                    .color(if picked {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    }),
            )
    });
    let fixed = row().key("fixed-tabs").gap(space::NEAR).children(tabs);
    // The tabs of the Routes begin above the Route, which is where the list beside it ends.
    if widths.beside {
        fixed.w(widths.list)
    } else {
        fixed.pr(space::NEAR)
    }
}

/// The button that closes the tab `name` with `action`.
fn close_button(name: &str, picked: bool, action: impl Fn() -> Action + 'static, k: &Kit) -> El {
    let button = IconButton::new(&lucide::X)
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Close {name}"))
        .on_press(send(action))
        .build(k)
        // The keyboard has the command Close Tab, and the arrows go from tab to tab.
        .focusable(false)
        .key("close");
    let button = if picked {
        with_keys(button, Command::CloseTab)
    } else {
        button
    };
    col()
        .key("tab-end")
        .size(size::CONTROL, size::CONTROL)
        .center()
        .child(on_hover(button, picked))
}

fn route_tab(route: &Route, (picked, divided): (bool, bool), theme: &Theme) -> El {
    let k = &theme.kit;
    let method = method_label(route);
    let path = format!("/{}", route.endpoint);
    let name = format!("{method} {path}");
    let close = {
        let uuid = route.uuid.clone();
        move || Action::CloseRoute(uuid.clone())
    };
    let word = |word: String| text(word).font(naming(k)).nowrap();
    let words = row()
        .gap(space::NEAR)
        .pr(FADE)
        .child(word(method).color(theme.method(route.method)))
        .child(word(path).color(if picked {
            k.c.text_base
        } else {
            k.c.text_muted
        }));
    let words = col()
        .key("tab-words")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_fade_x_edges(0.0, FADE)
        .child(words);
    let uuid = route.uuid.clone();
    let tab = tab(&name, picked, divided, theme)
        .key(key(&route.uuid))
        .w_full()
        .help(name.clone())
        .on_press(send(move || Action::SelectRoute(uuid.clone())))
        .on_middle_press(send(close.clone()))
        .role("tab")
        .child(words)
        .child(close_button(&name, picked, close, k));
    let place = col()
        .key(format!("place-{}", route.uuid))
        .min_w(LEAST)
        .max_w(MOST)
        .child(tab);
    if picked {
        place.shrink_by(KEEPS)
    } else {
        place.shrink()
    }
}

/// The open Routes in the order of their tabs.
fn open(document: &Document) -> impl Iterator<Item = &Route> {
    let routes = &document.environment.routes;
    let open = document.open.iter();
    open.filter_map(move |uuid| routes.iter().find(|r| &r.uuid == uuid))
}

/// The button at the end that lists all open Routes, for when not all tabs fit.
fn all(window: &Window, document: &Document, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let count = document.open.len();
    if let Some((Menu::Tabs, at)) = &window.menu {
        let item = |label: String, action: Action, selected: bool| {
            let action = std::cell::RefCell::new(Some(action));
            MenuItem::new(label).selected(selected).on_select_tx(
                move |window: &mut Window, tx: &mut Tx| {
                    close_menu(window);
                    if let Some(action) = action.take() {
                        window.dispatch(action, tx);
                    }
                },
            )
        };
        let routes = open(document).map(|route| {
            let label = format!("{} /{}", method_label(route), route.endpoint);
            let selected = window.workspace.view == View::Routes
                && document.route.as_ref() == Some(&route.uuid);
            item(label, Action::SelectRoute(route.uuid.clone()), selected)
        });
        let close = item("Close all".to_owned(), Action::CloseRoutes, false);
        let groups = vec![routes.collect(), vec![close]];
        let open = OpenMenu {
            key: "open-routes-menu",
            label: "Open Routes",
            at,
        };
        menu(open, groups, k, layer);
    }
    let ink = k.c.text_muted;
    row()
        .key(MORE)
        .role("button")
        .label(format!("All {count} open Routes"))
        .help("All open Routes")
        .expanded(matches!(window.menu, Some((Menu::Tabs, _))))
        .focusable(true)
        .h(size::CONTROL)
        .ml(space::NEAR)
        .px(space::NEAR)
        .gap(space::TIGHT)
        .items_center()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .on_press(|window: &mut Window| {
            window.menu = Some((Menu::Tabs, MenuAt::Button(MORE.to_owned())));
        })
        .child(text(count.to_string()).font(k.ty.ui_medium).color(ink))
        .child(rune::icon(&lucide::CHEVRON_DOWN, size::ICON).color(ink))
}

/// The tabs of the selected Environment in the space above the panel.
pub(super) fn view(
    window: &Window,
    document: &Document,
    widths: &Widths,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let view = window.workspace.view;
    let route = document.route.as_ref().filter(|_| view == View::Routes);
    let shown = route.is_none().then_some(view);
    let mut before = false;
    let tabs: Vec<El> = open(document)
        .enumerate()
        .map(|(index, route_)| {
            let picked = route == Some(&route_.uuid);
            // Nothing is before the first one where it begins above the Route.
            let first = index == 0 && (widths.beside || shown.is_some_and(View::is_setup));
            let divided = !picked && !before && !first;
            before = picked;
            let version = (
                (
                    route_.kind.as_str(),
                    route_.method.as_str(),
                    &route_.endpoint,
                ),
                (picked, divided),
                window.tabs_move,
                theme.look,
            );
            // Kept until something of its version changes.
            memo(format!("place-{}", route_.uuid), version, || {
                let tab = route_tab(route_, (picked, divided), theme);
                motion::route_tab(tab, window.tabs_move)
            })
        })
        .collect();
    let count = u16::try_from(tabs.len()).unwrap_or(u16::MAX);
    let more = widths
        .overflow(count, LEAST)
        .then(|| all(window, document, theme, layer));
    let open = row()
        .key(OPEN)
        .grow(1.0)
        .min_w(0.0)
        .h(size::CONTROL)
        .gap(space::NEAR)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_fade(ScrollFade::strength(space::GROUP))
        .children(tabs);
    let name = window
        .workspace
        .selected_environment()
        .map(OpenEnvironment::name);
    row()
        .key("views")
        .role("tablist")
        .label(format!("Open in {}", name.unwrap_or_default()))
        .focus_group()
        .focus_follows()
        .grow(1.0)
        .min_w(0.0)
        .child(fixed(window, shown, widths, theme))
        .child(open)
        .children(more)
}
