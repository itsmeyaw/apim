//! A choice from a list.

use rune::{El, Tx};
use rune_kit::{Kit, Select, SelectAppearance, SelectOption, SelectState};

use crate::Window;
use crate::motion;
use crate::state::Action;

pub(crate) struct Choice<'a> {
    pub(crate) key: &'a str,
    /// The accessible name.
    pub(crate) label: &'a str,
    /// The id and the words of each choice.
    pub(crate) options: &'a [SelectOption],
    /// The id of the chosen one.
    pub(crate) current: &'a str,
}

/// The options of a list, each as its id and its words.
pub(crate) fn options(choices: &[(&str, &str)]) -> Vec<SelectOption> {
    choices
        .iter()
        .map(|&(id, label)| SelectOption::new(id, label))
        .collect()
}

/// The kit, and the layer that the open list goes into.
pub(super) type OpensIn<'a> = (&'a Kit, &'a mut Vec<El>);

/// A boxed field as wide as what holds it. The open list goes into `layer`.
pub(crate) fn select(
    window: &Window,
    choice: &Choice<'_>,
    change: impl Fn(&str) -> Action + Clone + 'static,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let select = Select::options(choice.key, choice.options)
        .appearance(SelectAppearance::Field)
        .fill();
    built(window, select, choice, change, (k, layer))
}

/// `select` with what every list of choices has.
pub(super) fn built(
    window: &Window,
    select: Select,
    choice: &Choice<'_>,
    change: impl Fn(&str) -> Action + Clone + 'static,
    (k, layer): OpensIn<'_>,
) -> El {
    let key = choice.key.to_owned();
    let open = window.selects.get(&key).copied().unwrap_or_default();
    let below = layer.len();
    let built = select
        .current(Some(choice.current))
        .label(choice.label)
        .open_state(&open, move |window: &mut Window| -> &mut SelectState {
            window.selects.entry(key.clone()).or_default()
        })
        .on_choose(move |window: &mut Window, id: &str, tx: &mut Tx| {
            window.dispatch(change(id), tx);
        })
        .build(k, layer);
    motion::menus(layer, below);
    built
}
