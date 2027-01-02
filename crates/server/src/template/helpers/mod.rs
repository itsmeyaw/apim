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

/// Helpers that look at the items of a list and not at what is in them.
const SHALLOW: [&str; 9] = [
    "array",
    "len",
    "lookup",
    "objectPath",
    "oneOf",
    "reverse",
    "setVar",
    "slice",
    "someOf",
];

impl<'a> Args<'a> {
    /// Whether what the Helper looks through fits into `room`. What a block renders is not known
    /// yet.
    pub(crate) fn fit(&self, mut room: usize) -> bool {
        let mut values = self.values.iter().chain(self.hash.values());
        if self.block.is_some() || SHALLOW.contains(&self.name) {
            values.map(Value::weight).sum::<usize>() <= room
        } else {
            values.all(|value| value.fits(&mut room))
        }
    }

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

/// Every name [`find`] knows, so that a call of any other can be told.
pub const NAMES: [&str; 118] = [
    "add",
    "array",
    "base64",
    "base64Decode",
    "base64url",
    "base64urlDecode",
    "baseUrl",
    "body",
    "bodyRaw",
    "boolean",
    "case",
    "ceil",
    "city",
    "color",
    "company",
    "concat",
    "cookie",
    "country",
    "countryCode",
    "data",
    "dataRaw",
    "date",
    "dateFormat",
    "dateTimeShift",
    "default",
    "divide",
    "domain",
    "each",
    "email",
    "eq",
    "faker",
    "filter",
    "find",
    "firstName",
    "float",
    "floor",
    "getEnvVar",
    "getGlobalVar",
    "getVar",
    "gt",
    "gte",
    "guid",
    "header",
    "headers",
    "hexColor",
    "hostname",
    "if",
    "includes",
    "indexOf",
    "int",
    "ip",
    "ipv4",
    "ipv6",
    "isValidDate",
    "jmesPath",
    "join",
    "jsonParse",
    "jsonPath",
    "jwtHeader",
    "jwtPayload",
    "lastName",
    "lat",
    "len",
    "log",
    "long",
    "lookup",
    "lorem",
    "lowercase",
    "lt",
    "lte",
    "method",
    "modulo",
    "multiply",
    "newline",
    "now",
    "object",
    "objectId",
    "objectMerge",
    "objectPath",
    "oneOf",
    "padEnd",
    "padStart",
    "parseInt",
    "phone",
    "postcode",
    "queryParam",
    "queryParamRaw",
    "queryParams",
    "repeat",
    "replace",
    "replaceAll",
    "reverse",
    "round",
    "setData",
    "setGlobalVar",
    "setVar",
    "slice",
    "someOf",
    "sort",
    "sortBy",
    "split",
    "status",
    "street",
    "stringify",
    "substr",
    "subtract",
    "switch",
    "time",
    "title",
    "tld",
    "toFixed",
    "unless",
    "uppercase",
    "urlParam",
    "urlParams",
    "uuid",
    "with",
    "zipcode",
];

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
    let found = render.through(data, |_| json_path::query(data, path, &mut visits))?;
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    const GUIDE: &str = include_str!("../../../../../skills/mockaw/references/templates.md");

    /// The names in the `match` of the function that looks Helpers up: `"name" =>` and
    /// `"name" | "other" =>`.
    fn names(source: &str) -> impl Iterator<Item = &str> {
        let start = ["fn find(", "fn helper("]
            .iter()
            .find_map(|start| source.find(&format!("pub(super) {start}")))
            .or_else(|| source.find("pub(crate) fn helper("));
        let lines = start.map_or("", |start| &source[start..]).lines();
        lines
            .take_while(|line| *line != "}")
            .filter_map(|line| line.trim_start().split_once(" =>"))
            .filter(|(pattern, _)| pattern.starts_with('"'))
            .flat_map(|(pattern, _)| pattern.split('|'))
            .map(|name| name.trim().trim_matches('"'))
    }

    #[test]
    fn the_guide_lists_the_helpers_there_are() {
        let sources = [
            include_str!("block.rs"),
            include_str!("date.rs"),
            include_str!("list.rs"),
            include_str!("number.rs"),
            include_str!("random.rs"),
            include_str!("request.rs"),
            include_str!("state.rs"),
            include_str!("text.rs"),
            include_str!("../fake/mod.rs"),
        ];
        let mut code: BTreeSet<&str> = sources.into_iter().flat_map(names).collect();
        // What Handlebars calls for a name it does not know, and the one `find` adds itself.
        code.remove("helperMissing");
        code.insert("status");

        let list = GUIDE
            .split("\n## ")
            .find(|part| part.starts_with("Helpers"));
        let listed: BTreeSet<&str> = list.unwrap_or("").split('`').skip(1).step_by(2).collect();

        assert_eq!(listed, code);
        assert_eq!(BTreeSet::from(super::NAMES), code);
    }
}
