//! A choice from a long list, which can be searched.

use rune::{El, Tx};
use rune_kit::{Combobox, ComboboxOption, ComboboxState, Kit};

use crate::Window;
use crate::motion;
use crate::state::Action;

pub(crate) struct Combo<'a> {
    pub(crate) key: &'static str,
    /// The accessible name.
    pub(crate) label: &'a str,
    pub(crate) options: &'a [ComboboxOption],
    /// Which options what was typed leaves, in the order they are listed.
    pub(crate) rank: fn(&[ComboboxOption], &str) -> Vec<usize>,
    /// The id of the chosen one.
    pub(crate) current: &'a str,
    pub(crate) width: Option<f32>,
    /// Of the open list, when the names are wider than the field.
    pub(crate) menu_width: Option<f32>,
}

/// Lets a closure that is kept in a variable borrow for as long as its caller does.
fn access_lens<F>(lens: F) -> F
where
    F: for<'a> Fn(&'a mut Window) -> &'a mut ComboboxState,
{
    lens
}

/// What is typed in the search field of the list keyed `key`.
pub(crate) fn query<'a>(window: &'a Window, key: &str) -> &'a str {
    let state = window.comboboxes.get(key);
    state.map_or("", |state| state.search().text.as_str())
}

/// The open list goes into `layer`.
pub(crate) fn combo(
    window: &Window,
    combo: &Combo<'_>,
    change: impl Fn(&str) -> Option<Action> + 'static,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let key = combo.key;
    let state = window.comboboxes.get(key).cloned().unwrap_or_default();
    let access = access_lens(move |window| window.comboboxes.entry(key).or_default());
    let built = Combobox::new(key, &state, combo.options, access)
        .current(Some(combo.current))
        .label(combo.label)
        .filter_with(combo.rank)
        .max_height(320.0)
        .on_choose(move |window: &mut Window, id: &str, tx: &mut Tx| {
            if let Some(action) = change(id) {
                window.dispatch(action, tx);
            }
        });
    let built = match combo.width {
        Some(width) => built.width(width),
        None => built.fill(),
    };
    let built = match combo.menu_width {
        Some(width) => built.menu_width(width),
        None => built,
    };
    let below = layer.len();
    let built = built.build(k, layer);
    motion::drop_down(layer, below);
    built
}
