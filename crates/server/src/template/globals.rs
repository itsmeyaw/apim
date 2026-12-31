//! Global variables. They last as long as the Mock Server, over changes of its Environment.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;

use super::Error;
use super::value::Value;

/// Global variables of one Mock Server, and their size altogether as JSON.
const MAX_GLOBALS: usize = 10_000;
const MAX_GLOBALS_SIZE: usize = 16 * 1024 * 1024;

/// Each value with its size.
#[derive(Default)]
pub(crate) struct Globals(Mutex<IndexMap<Arc<str>, (Value, usize)>>);

impl Globals {
    fn lock(&self) -> MutexGuard<'_, IndexMap<Arc<str>, (Value, usize)>> {
        // Nothing here can leave the map half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self, name: &str) -> Option<Value> {
        self.lock().get(name).map(|(value, _)| value.clone())
    }

    /// Every variable, as one object.
    pub(crate) fn all(&self) -> Value {
        let globals = self.lock();
        let all = globals
            .iter()
            .map(|(name, (value, _))| (Arc::clone(name), value.clone()));
        Value::shallow_object(all.collect())
    }

    /// Returns the size of what was stored.
    pub(crate) fn set(&self, name: Arc<str>, value: Value) -> Result<usize, Error> {
        let json = value.to_json(0, MAX_GLOBALS_SIZE)?;
        let size = json.map_or(0, |json| json.len()) + name.len();
        let mut globals = self.lock();
        let others = globals.iter().filter(|(other, _)| **other != name);
        let (count, total) = others.fold((0, 0), |(count, total), (_, (_, size))| {
            (count + 1, total + size)
        });
        if count >= MAX_GLOBALS || total + size > MAX_GLOBALS_SIZE {
            return Err(Error::new("there are too many global variables"));
        }
        globals.insert(name, (value, size));
        Ok(size)
    }

    pub(crate) fn clear(&self) {
        self.lock().clear();
    }
}
