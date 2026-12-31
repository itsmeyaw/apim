//! Tooltips on what a kit builds. Rune shows one for the element under the pointer or the one the
//! keyboard focused, so the tooltip of a field has to be on the editor inside it.

use rune::{El, KeyPlatform, el};

use crate::views::commands::{self, Command};

/// Gives the element keyed `key`, which is `field` or in it, a tooltip with `words`, which screen
/// readers hear as its description.
pub(crate) fn explain(field: El, key: &str, words: &str) -> El {
    // The kit's number field turns a tooltip off as a description, so both are set.
    at(field, key, |found| {
        found.help(words).description(words.to_owned())
    })
}

/// Changes the element keyed `key`, which is `field` or in it.
pub(crate) fn at(mut field: El, key: &str, change: impl FnOnce(El) -> El) -> El {
    if let Some(found) = find(&mut field, key) {
        *found = change(std::mem::replace(found, el()));
    }
    field
}

fn find<'a>(element: &'a mut El, key: &str) -> Option<&'a mut El> {
    if element.key.as_deref() == Some(key) {
        return Some(element);
    }
    element
        .children
        .iter_mut()
        .find_map(|child| find(child, key))
}

/// Adds the keys of `command` to the tooltip of `button`.
pub(crate) fn with_keys(button: El, command: Command) -> El {
    button.help_keys(commands::keycaps(KeyPlatform::current(), command))
}
