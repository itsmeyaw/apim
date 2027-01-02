//! Environment variables as Templates and the Admin API see them, for the whole process as in
//! Mockoon. What the Admin API writes is kept here: changing the process's own environment is not
//! safe while other threads run.

use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

static WRITTEN: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// `name` with `prefix` in front of it, unless it is there.
pub(crate) fn prefixed(prefix: &str, name: &str) -> String {
    if name.starts_with(prefix) {
        name.to_owned()
    } else {
        format!("{prefix}{name}")
    }
}

/// Windows ignores the case of a name.
fn key(name: &str) -> String {
    if cfg!(windows) {
        name.to_uppercase()
    } else {
        name.to_owned()
    }
}

pub(crate) fn get(name: &str) -> Option<String> {
    let written = WRITTEN.read().unwrap_or_else(PoisonError::into_inner);
    if let Some(value) = written.get(&key(name)) {
        return Some(value.clone());
    }
    // `var_os` panics on no name; `=` and NUL are never part of one.
    if name.is_empty() || name.contains(['=', '\0']) {
        return None;
    }
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

pub(crate) fn set(name: &str, value: String) {
    let mut written = WRITTEN.write().unwrap_or_else(PoisonError::into_inner);
    written.insert(key(name), value);
}
