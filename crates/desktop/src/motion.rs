//! How things move. `docs/motion.md` has the rules: whatever is not named here stands still.

use rune::{Cx, El, KeyEvent, Spring, SpringPair, Transition, Tx};
use rune_kit::Kit;

use crate::Window;
use crate::state::Action;

/// How long what comes or changes its place takes.
const COME: Spring = Spring::new(0.2, 0.0);
/// How long what goes takes: half of that.
const GO: Spring = Spring::new(0.1, 0.0);
/// The points between where something comes from and where it stays.
const STEP: f32 = 12.0;
/// The same for a menu, which is nearer to its button than that.
const DROP: f32 = 6.0;

/// Lets nothing in the window come or go by itself.
pub(crate) fn still<S>(cx: &mut Cx<S>) {
    cx.default_transition(Transition::none());
}

/// The same for places, sizes and colours in all that `window` holds.
pub(crate) fn root(window: El) -> El {
    window.motion(Spring::NONE)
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

/// Lets the rows of `list` step aside for a dragged one and close the gap of a deleted one. Rune
/// puts rows that are added or moved in their place at once, as it only lays out those in sight.
pub(crate) fn rows(list: El) -> El {
    list.motion(COME)
}

/// Keeps still what is in such a row.
pub(crate) fn in_row(content: El) -> El {
    content.motion(Spring::NONE)
}

/// Sets apart the actions that move nothing, or that move something nobody pressed for.
pub(crate) fn pace(action: &Action, tx: &mut Tx) {
    match action {
        // Done many times a minute, and all of what is shown is replaced.
        Action::Select(_)
        | Action::SelectRoute(_)
        | Action::SelectResponse(_)
        | Action::SelectBucket(_)
        | Action::SelectCallback(_)
        | Action::Filter(_)
        | Action::ToggleFolder(_)
        | Action::Resize(_) => tx.instant(),
        Action::HideNote(_) | Action::HideUndo(_) | Action::Failed(_) => tx.animated(),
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

fn faded(x: f32, y: f32) -> Transition {
    Transition::offset(x, y)
        .combined(Transition::opacity())
        .springs(SpringPair::new(COME, GO))
}

/// What the tab `key` shows, in the `frame` of all of them. It comes from the `side` its tab is on
/// while what was there goes to the other.
pub(crate) fn tab(frame: El, side: Side, key: impl Into<String>, content: El) -> El {
    let from = match side {
        Side::Left => -STEP,
        Side::Right => STEP,
        Side::Same => return frame.child(content.key(key.into())),
    };
    frame
        .child_exit(faded(-from, 0.0))
        .child(content.key(key.into()).transition(faded(from, 0.0)))
}

/// A notice that comes down from the top edge. What is under it takes its room at once.
pub(crate) fn notice(notice: El) -> El {
    notice.transition(faded(0.0, -DROP).springs(SpringPair::new(COME, Spring::NONE)))
}

/// A notice that comes up from the bottom edge.
pub(crate) fn toast(toast: El) -> El {
    toast.transition(faded(0.0, STEP)).motion(COME)
}

fn over(layer: &mut Vec<El>, below: usize, transition: &Transition) {
    let above = layer.split_off(below);
    layer.extend(above.into_iter().map(|el| el.transition(*transition)));
}

/// Lets the menu or list in `layer` over the first `below` come down from its button.
pub(crate) fn drop_down(layer: &mut Vec<El>, below: usize) {
    over(layer, below, &faded(0.0, -DROP));
}

/// Lets the dialogs in `layer` over the first `below` fade in where they are.
pub(crate) fn dialogs(layer: &mut Vec<El>, below: usize) {
    over(layer, below, &faded(0.0, 0.0));
}
