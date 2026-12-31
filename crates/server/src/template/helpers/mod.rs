//! The Helpers a Template can call, and Handlebars' built-in ones.
//!
//! Their behaviour follows Mockoon's, MIT licence, see `THIRD_PARTY_NOTICES.md`.

mod block;
mod date;
mod list;
mod number;
mod random;
mod request;
mod state;
mod text;

use std::sync::Arc;

use super::fake;
use super::parser::Node;
use super::render::Render;
use super::value::{Object, Value};
use super::{Error, MAX_OUTPUT};
use crate::json_path;

pub(crate) use block::block_helper_missing;
pub(crate) use random::uuid;
pub(crate) use request::REQUEST_NAMES;
pub(crate) use state::named;
pub(crate) use text::encode as base64;

pub(crate) type Helper = fn(&mut Render<'_>, Args<'_>) -> Result<Value, Error>;

/// What a Helper is called with.
pub(crate) struct Args<'a> {
    pub(crate) name: &'a str,
    pub(crate) values: Vec<Value>,
    pub(crate) hash: Object,
    pub(crate) block: Option<Block<'a>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Block<'a> {
    pub(crate) program: &'a [Node],
    pub(crate) inverse: &'a [Node],
    pub(crate) params: &'a [Arc<str>],
}

impl<'a> Args<'a> {
    fn count(&self) -> usize {
        self.values.len()
    }

    /// The argument at `index`, undefined if there is none.
    fn get(&self, index: usize) -> Value {
        self.values.get(index).cloned().unwrap_or_default()
    }

    /// The argument with a `SafeString` turned into a string, as Mockoon does.
    fn plain(&self, index: usize) -> Value {
        self.get(index).unsafed()
    }

    /// The argument as `String(value)`.
    fn text(&self, index: usize) -> Result<String, Error> {
        self.get(index).to_text(MAX_OUTPUT)
    }

    fn block(&self) -> Result<Block<'a>, Error> {
        self.block
            .ok_or_else(|| Error::new(format!("the `{}` helper needs a block", self.name)))
    }
}

/// The Helper `name` means here; `None` if it is none.
pub(crate) fn find(render: &Render<'_>, name: &str) -> Option<Helper> {
    block::find(name)
        .or_else(|| text::find(name))
        .or_else(|| number::find(name))
        .or_else(|| list::find(name))
        .or_else(|| date::find(name))
        .or_else(|| random::find(name))
        .or_else(|| fake::helper(name))
        .or_else(|| state::find(name))
        .or_else(|| render.request.and_then(|_| request::find(name)))
        .or_else(|| {
            (render.response && name == "status")
                .then_some((|render, args| state::status(render, &args)) as Helper)
        })
}

/// Mockoon's `getValueFromPath`: a `$` path is `JSONPath`, another one is `object-path`'s. Data
/// that is not an object, or an empty path, gives the data itself.
pub(crate) fn value_at(
    render: &mut Render<'_>,
    data: Value,
    path: &Value,
    default: Value,
) -> Result<Value, Error> {
    match path.as_str() {
        Some(path) if data.is_object_type() && !path.is_empty() => {
            let found = if path.starts_with('$') {
                json_path(render, &data, path)?
            } else {
                Some(object_path(&data, path))
            };
            Ok(match found {
                None | Some(Value::Undefined) => default,
                Some(found) => found,
            })
        }
        _ => Ok(data),
    }
}

fn json_path(render: &mut Render<'_>, data: &Value, path: &str) -> Result<Option<Value>, Error> {
    let mut visits = 0;
    let found = json_path::query(data, path, &mut visits)?;
    render.charge(visits)?;
    Ok(found)
}

/// `a.b.0`, where `\.` is a dot inside a name.
pub(crate) fn object_path(data: &Value, path: &str) -> Value {
    let mut value = data.clone();
    let mut name = String::new();
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'.') => name.extend(chars.next()),
            '.' => {
                value = value.get(&name);
                name.clear();
            }
            c => name.push(c),
        }
    }
    value.get(&name)
}
