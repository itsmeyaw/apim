//! The selected Environment's name, address and server controls, and the view tabs.

use mockaw_core::Environment;
use rune::{Color, El, Icon, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, SegmentedLook, Spinner};

use crate::Window;
use crate::motion::{self, sliding};
use crate::state::{Action, OpenEnvironment, Problem, Server, View};
use crate::theme::{Theme, leading, space};
use crate::views::commands::Command;
use crate::views::widgets::{beside, explain, lucide, with_keys};
use crate::views::{MAIN_MIN_WIDTH, counted, environments, send};

/// The size of the icons of the Kit's buttons.
const BUTTON_ICON: f32 = 16.0;

/// The Restart button's icon, which gives way to a spinner when a restart takes long.
fn restart_icon(restarting: bool, color: Color, k: &Kit) -> El {
    let size = BUTTON_ICON;
    let shown = if restarting {
        Spinner::new()
            .size(size)
            .color(color)
            .essential(true)
            .build(k)
            .key("restarting")
            .enter_delay(motion::BUSY_AFTER)
    } else {
        rune::icon(&lucide::ROTATE_CW, size)
            .color(color)
            .key("restart-icon")
            .exit_delay(motion::BUSY_AFTER)
    };
    el().size(size, size)
        .child(shown.transition(motion::fades()))
}

/// The key of the button that starts and stops. It is one button all the time, so that it keeps the
/// focus.
const START_STOP: &str = "start-stop";

/// That button while the Mock Server is `doing` what it was pressed for. It stays as wide, so that
/// a quick start does not flicker.
fn busy(label: &str, icon: &'static Icon, variant: ButtonVariant, doing: &str, k: &Kit) -> El {
    let button = Button::new(label)
        .icon(icon)
        .variant(variant)
        .aria_disabled(true)
        .build(k)
        .key(START_STOP)
        .label(format!("{doing} the Mock Server"))
        .busy(true);
    let why = format!("The Mock Server is {}.", doing.to_lowercase());
    explain(button, START_STOP, &why)
}

fn server_buttons(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let k = &theme.kit;
    let id = environment.id;
    let button = |label: &str, variant, action: fn(_) -> Action| {
        Button::new(label)
            .variant(variant)
            .on_press(send(move || action(id)))
    };
    if environment.document().is_none() {
        return Vec::new();
    }
    match environment.server {
        Server::Stopped | Server::Failed(_) => {
            let start = button("Start", ButtonVariant::Contrast, Action::Start);
            let start = start.icon(&lucide::PLAY).build(k).key(START_STOP);
            vec![shortcut(start, "Start the Mock Server")]
        }
        // A restart only switches both off, so that nothing moves and the focus stays.
        Server::Running { .. } | Server::Restarting { .. } => {
            let restarting = matches!(environment.server, Server::Restarting { .. });
            let stale = environment.needs_restart;
            let variant = if stale {
                ButtonVariant::Warning
            } else {
                ButtonVariant::Ghost
            };
            let kit = k.clone();
            let restart = button("Restart", variant, Action::Restart)
                .leading_with(move |color| restart_icon(restarting, color, &kit))
                .aria_disabled(restarting)
                .build(k)
                .key("restart");
            let stop = button("Stop", ButtonVariant::Neutral, Action::Stop)
                .icon(&lucide::SQUARE)
                .aria_disabled(restarting)
                .build(k)
                .key(START_STOP);
            // The one shortcut restarts a Mock Server that needs it and stops any other.
            if restarting {
                let why = "The Mock Server is restarting.";
                vec![
                    explain(restart, "restart", why),
                    explain(stop, START_STOP, why),
                ]
            } else if stale {
                vec![shortcut(restart, "Restart to apply the changes"), stop]
            } else {
                vec![restart, shortcut(stop, "Stop the Mock Server")]
            }
        }
        Server::Starting => {
            let variant = ButtonVariant::Contrast;
            vec![busy("Start", &lucide::PLAY, variant, "Starting", k)]
        }
        Server::Stopping => {
            let variant = ButtonVariant::Neutral;
            vec![busy("Stop", &lucide::SQUARE, variant, "Stopping", k)]
        }
    }
}

fn shortcut(button: El, words: &str) -> El {
    with_keys(button.help(words), Command::StartStop)
}

/// What of the Environment is not in its file yet, in words and as their colour.
fn saving(environment: &OpenEnvironment, theme: &Theme) -> Option<(&'static str, Color)> {
    let c = &theme.kit.c;
    match environment.save.problem {
        // Only the file is different, which the notice below says.
        Some(Problem::Changed) if !environment.save.dirty() => None,
        Some(_) => Some(("Not saved", c.danger.fg)),
        None if environment.save.dirty() => Some(("Saving…", c.text_muted)),
        None => None,
    }
}

/// The width of the tabs when the main area is narrowest, in which all labels fit.
const TABS_WIDTH: f32 = MAIN_MIN_WIDTH - 2.0 * space::EDGE;
/// The width of the tabs where there is room for their icons too.
const TABS_WITH_ICONS: f32 = 740.0;

fn view_icon(view: View) -> &'static Icon {
    match view {
        View::Routes => &lucide::ROUTE,
        View::Data => &lucide::DATABASE,
        View::Headers => &lucide::LIST,
        View::Callbacks => &lucide::WEBHOOK,
        View::Logs => &lucide::HISTORY,
        View::Proxy => &lucide::SHIELD,
        View::Settings => &lucide::SETTINGS,
    }
}

/// The views, with how much each holds. Logs are not counted: that would change all the time.
fn tabs(shown: View, environment: &Environment, room: f32, theme: &Theme) -> El {
    let titles = View::ALL.map(|view| {
        let count = match view {
            View::Routes => environment.routes.len(),
            View::Data => environment.data.len(),
            View::Headers => environment.headers.len(),
            View::Callbacks => environment.callbacks.len(),
            View::Logs | View::Proxy | View::Settings => 0,
        };
        counted(view.title(), count)
    });
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let selected = View::ALL.iter().position(|&view| view == shown);
    let k = &theme.kit;
    // Without the frame of the tabs of a Response, which these are above.
    let look = SegmentedLook {
        track_fill: k.c.bg_base.alpha(0.0),
        indicator_fill: k.c.surface_raised_hover,
        ..SegmentedLook::flat(k)
    };
    let icons = View::ALL.map(|view| Some(view_icon(view)));
    let with_icons = SegmentedControl::new(&titles, selected)
        .icons(&icons)
        .width(Some(room.clamp(TABS_WIDTH, TABS_WITH_ICONS)));
    // The icons go before a label is cut.
    let tabs = if with_icons.labels_fit(k) {
        with_icons
    } else {
        SegmentedControl::new(&titles, selected).width(Some(TABS_WIDTH))
    };
    tabs.look(look)
        .as_tabs()
        .label("Views of the Environment")
        .on_pick(|window: &mut Window, index, tx| {
            if let Some(&view) = View::ALL.get(index) {
                window.dispatch(Action::Show(view), tx);
            }
        })
        .build(&sliding(k))
        .key("views")
}

/// The state of the Mock Server, its address and what is not yet saved.
fn server_line(environment: &OpenEnvironment, theme: &Theme) -> El {
    let k = &theme.kit;
    let (state, glyph, color) = environments::status(environment, theme);
    let mut server = row()
        .gap(space::NEAR)
        .items_center()
        .child(beside(glyph, color).key("state-icon"));
    // The address comes first: the words after it change, and must not push it about.
    if let Some(address) = environment.address() {
        server = server.child(
            text(address)
                .key("address")
                .font(k.ty.mono)
                .color(k.c.text_muted)
                .truncate()
                .selectable(true),
        );
    }
    let word = text(state)
        .key("server-state")
        .font(k.ty.small_medium)
        .color(k.c.text_muted);
    server = server.child(if environment.server.is_up() {
        // As wide as the widest word a restart can bring, so that nothing moves for it.
        let widest = if environment.needs_restart {
            "Needs restart"
        } else {
            "Restarting"
        };
        let room = text(widest).font(k.ty.small_medium).a11y_hidden();
        col()
            .child(word)
            .child(col().h(0.0).clip_rounded(0.0).child(room))
    } else {
        word
    });
    if let Some((words, color)) = saving(environment, theme) {
        server = server.child(
            text(words)
                .key("save-state")
                .font(k.ty.small_medium)
                .color(color),
        );
    }
    server
}

/// The header, `width` points wide in the last frame.
pub(super) fn view(
    environment: &OpenEnvironment,
    shown: View,
    width: Option<f32>,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let server = server_line(environment, theme);
    let title = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::TIGHT)
        .child(
            text(environment.name())
                .key("environment-name")
                .font(leading())
                .color(k.c.text_strong)
                .truncate()
                .help_when_truncated(environment.name()),
        )
        .child(server);
    let tabs = environment.document().map(|document| {
        let bar = row()
            .key("tab-bar")
            .w_full()
            .px(space::EDGE)
            .pb(space::NEAR);
        let room = width.map_or(TABS_WIDTH, |width| width - 2.0 * space::EDGE);
        bar.child(tabs(shown, &document.environment, room, theme))
    });
    col()
        .key("header")
        .w_full()
        .child(
            row()
                .key("title")
                .w_full()
                .px(space::EDGE)
                .py(space::NEAR)
                .gap(space::NEAR)
                .items_center()
                .child(title)
                .children(server_buttons(environment, theme)),
        )
        .children(tabs)
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
}
