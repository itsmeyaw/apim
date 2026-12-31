//! The word lists, taken from faker.js by `scripts/gen-faker-data.mjs`.
//!
//! The text stays in the program's read-only data. Where each entry lies is indexed at the first
//! use, so a Mock Server that makes no fake data takes no memory for them.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::{Fail, Render};

const DATA: &str = include_str!("words.txt");

/// Each list's name and entries.
static LISTS: LazyLock<HashMap<&str, Box<[&str]>>> = LazyLock::new(|| {
    let lists = DATA.split("\n==").skip(1);
    let lists = lists.filter_map(|list| list.split_once('\n'));
    lists
        .map(|(name, entries)| (name, entries.lines().collect()))
        .collect()
});

/// The name of the list `name`, if there is one.
pub(super) fn name(name: &str) -> Option<&'static str> {
    LISTS.get_key_value(name).map(|(&name, _)| name)
}

/// The entries of the list `name`, none if there is no such list.
pub(super) fn entries(name: &str) -> &'static [&'static str] {
    LISTS.get(name).map_or(&[], |entries| entries)
}

/// A random entry of the list `name`; a `FakerError` if there is no such list.
pub(super) fn pick(render: &mut Render<'_>, name: &str) -> Result<&'static str, Fail> {
    let entries = entries(name);
    let index = render.rng().below(entries.len());
    entries.get(index).copied().ok_or(Fail::Faker)
}
