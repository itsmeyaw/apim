//! How things move. `docs/motion.md` has the rules: whatever is not named here stands still.

use rune::{Curve, Cx, Easing, El, KeyEvent, Spring, SpringPair, Transition, Tx, el};
use rune_kit::Kit;

use crate::Window;
use crate::state::{Action, Dismiss, Edit, ServerAction};

/// How long what comes or changes its place takes, such as a row that steps aside for a dragged one.
const COME: Spring = Spring::new(0.2, 0.0);
/// How long what a tab shows takes to fade in.
const SOON: Spring = Spring::new(0.1, 0.0);
/// The same for the buttons of what is hovered. With less motion Rune gives a spring 0.18 s, and
/// leaves this as short as it is.
const HOVER: Curve = Curve::tween(0.1, Easing::EASE_OUT);
/// How long what goes takes. It is soon out of the way of what comes.
const GO: Spring = Spring::new(0.06, 0.0);
/// The points between where something comes from and where it stays.
const STEP: f32 = 12.0;
/// The same for a notice, which is as wide as the panel and so moves less.
const LESS: f32 = 6.0;

/// The seconds a restart takes before its button shows that it works.
pub(crate) const BUSY_AFTER: f32 = 0.4;

/// Lets nothing in the window come or go by itself.
pub(crate) fn still<S>(cx: &mut Cx<S>) {
    cx.default_transition(Transition::none());
}

/// The same for places, sizes and colours in all that `window` holds. With the system's setting for
/// less motion, what already moves is at its end in the same frame.
pub(crate) fn root(window: El, less: bool) -> El {
    let land = |_: &mut Window, tx: &mut Tx| tx.settle_keep_scroll();
    let landing = less.then(|| {
        el().key("less-motion")
            .absolute(0.0, 0.0)
            .size(0.0, 0.0)
            .on_mount(land)
    });
    window.motion(Spring::NONE).children(landing)
}

/// The same for the kit's controls.
pub(crate) fn kit(kit: &mut Kit) {
    kit.motion.control = Spring::NONE;
    kit.motion.overlay = Spring::NONE;
}

/// The kit for a control with a part that slides: tabs and switches.
pub(crate) fn sliding(kit: &Kit) -> Kit {
    let mut kit = kit.clone();
    kit.motion.control = COME;
    kit
}

/// Sets apart the actions that move nothing, or that move something nobody pressed for.
pub(crate) fn pace(action: &Action, tx: &mut Tx) {
    match action {
        // Done many times a minute, and all of what is shown is replaced.
        Action::Select(_)
        | Action::SelectResponse(_)
        | Action::SelectBucket(_)
        | Action::SelectCallback(_)
        | Action::Filter(_)
        // Rune would keep the gap of a row that went for a moment before closing it.
        | Action::Edit(Edit::Delete(_) | Edit::MoveIn(_))
        | Action::ToggleFolder(_)
        | Action::Resize(_) => tx.instant(),
        Action::Dismiss(Dismiss::NoteOver(_) | Dismiss::UndoOver(_))
        | Action::Failed(_)
        | Action::Server(ServerAction::Started(_, Err(_))) => tx.animated(),
        _ => {}
    }
}

/// Lets what the keyboard does be there at once. The key goes on to whom it is for.
pub(crate) fn typed(_: &mut Window, _: &KeyEvent, tx: &mut Tx) -> bool {
    tx.instant();
    false
}

/// The side of the tab that is now shown, seen from the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    /// Nothing went to another tab: what holds the tabs came with them.
    #[default]
    Same,
}

/// Where the tab `to` lies from the tab `from`. Tabs are declared in the order they are shown.
pub(crate) fn side<T: PartialOrd + Copy>(from: T, to: T) -> Side {
    if to < from { Side::Left } else { Side::Right }
}

/// Fades in on the way from `x` and `y` points beside its place, and is gone at once.
fn comes(x: f32, y: f32) -> Transition {
    Transition::offset(x, y)
        .combined(Transition::opacity())
        .springs(SpringPair::new(COME, Spring::NONE))
}

/// What the tab `key` shows, in the `frame` of all of them. It comes from the `side` its tab is on.
/// What was there goes at once: both together are hard to read and take twice the time to draw.
pub(crate) fn tab(frame: El, side: Side, key: impl Into<String>, content: El) -> El {
    // It can be read before it has arrived, so that the change does not blink.
    let content = content
        .key(key.into())
        .transition_opacity_motion(SOON, Spring::NONE);
    frame.child(match side {
        Side::Left => content.transition(comes(-STEP, 0.0)),
        Side::Right => content.transition(comes(STEP, 0.0)),
        Side::Same => content,
    })
}

/// A notice that comes down from the top edge. What is under it takes its room at once.
pub(crate) fn notice(notice: El) -> El {
    notice.transition(comes(0.0, -LESS))
}

/// A notice that comes up from the bottom edge, also when all else is there at once.
pub(crate) fn toast(toast: El) -> El {
    toast
        .transition(comes(0.0, STEP).springs(SpringPair::new(COME, GO)))
        .motion(COME)
        .enter_in_instant()
}

/// How the rows of a list go to another place: only aside for a `dragged` one. Else the rows of the
/// list beside a Route would come from where they are in the overview.
pub(crate) fn rows(dragged: bool) -> Spring {
    if dragged { COME } else { Spring::NONE }
}

/// What comes when a row or a tab is hovered. It goes at once.
pub(crate) fn on_hover(shown: El) -> El {
    shown.group_motion(HOVER, Spring::NONE)
}

/// What goes and comes back at once when a row or a tab is hovered.
pub(crate) fn hover_at_once(shown: El) -> El {
    shown.group_motion(Spring::NONE, Spring::NONE)
}

/// What the tabs of the open Routes do once their places change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Tabs {
    /// One was closed.
    Slide,
    #[default]
    Jump,
}

/// The tab of an open Route, which fades in when the Route is opened.
pub(crate) fn route_tab(tab: El, tabs: Tabs) -> El {
    let fade = SpringPair::new(SOON, Spring::NONE);
    let tab = tab
        .transition(Transition::opacity().springs(fade))
        .enter_in_instant();
    match tabs {
        Tabs::Slide => tab.motion(COME),
        Tabs::Jump => tab,
    }
}

/// Fades in and out in its place.
pub(crate) fn fades() -> Transition {
    Transition::opacity().springs(SpringPair::new(COME, GO))
}

/// Lets what is in `layer` over the first `below` `fade`.
fn over(layer: &mut Vec<El>, below: usize, fade: Transition) {
    let above = layer.split_off(below);
    layer.extend(above.into_iter().map(|el| el.transition(fade)));
}

/// Lets the menu or list in `layer` over the first `below` fade out. It opens at once, as those of
/// the system do.
pub(crate) fn menus(layer: &mut Vec<El>, below: usize) {
    let springs = SpringPair::new(Spring::NONE, GO);
    over(layer, below, fades().springs(springs));
}

/// Lets the dialogs in `layer` over the first `below` fade in where they are.
pub(crate) fn dialogs(layer: &mut Vec<El>, below: usize) {
    over(layer, below, fades());
}
