//! Turning a schema into an example body with Mockoon's Helpers.

use std::rc::Rc;

use serde_json::{Map, Value};

use super::deref::{Kind, Node, Tree};
use super::document::key_order;
use super::import::ImportError;

/// About how many bytes of bodies one import may generate. References can make a small
/// specification describe a body of any size.
const BUDGET: usize = 128 * 1024 * 1024;

/// What is left of [`BUDGET`].
pub(super) struct Generator {
    left: usize,
}

impl Default for Generator {
    fn default() -> Self {
        Self { left: BUDGET }
    }
}

/// Stands for a literal `{{` of the specification in a generated text, which must not be run as a
/// Template. A noncharacter, so no specification needs it.
// Known: one that holds it anyway, in a generated body or a header, comes out with `\{{` there.
const LITERAL: &str = "\u{fdd0}";

/// Marks each literal `{{`, for [`escape_literals`].
pub(super) fn mark_literals(value: Value) -> Value {
    match value {
        Value::String(text) => text.replace("{{", LITERAL).into(),
        Value::Array(items) => items.into_iter().map(mark_literals).collect(),
        Value::Object(object) => {
            let entries = object.into_iter();
            let marked = entries.map(|(k, v)| (k.replace("{{", LITERAL), mark_literals(v)));
            Value::Object(marked.collect())
        }
        other => other,
    }
}

/// Writes the marked `{{` as `\{{`, which a Template gives as `{{`. Done on the finished text,
/// where JSON would otherwise double the backslash.
pub(super) fn escape_literals(text: &str) -> String {
    text.replace(LITERAL, "\\{{")
}

/// The template for a type and format.
fn of_type(kind: &str, format: &str) -> Option<&'static str> {
    Some(match (kind, format) {
        ("number", "float" | "double") => "{{faker 'number.float'}}",
        ("integer" | "number", _) => "{{faker 'number.int' max=99999}}",
        ("string", "date") => "{{date '2019' (now) 'yyyy-MM-dd'}}",
        ("string", "date-time") => "{{faker 'date.recent' 365}}",
        ("string", "email") => "{{faker 'internet.email'}}",
        ("string", "uuid") => "{{faker 'string.uuid'}}",
        ("boolean", _) => "{{faker 'datatype.boolean'}}",
        _ => return None,
    })
}

/// A value of an enum as the argument of `oneOf`.
fn argument(value: &Tree) -> String {
    match &value.kind {
        Kind::Scalar(Value::String(text)) => format!("'{text}'"),
        _ => text_of(value),
    }
}

/// JavaScript's `String(value)`.
pub(super) fn text_of(value: &Tree) -> String {
    match &value.kind {
        Kind::Scalar(Value::String(text)) => text.clone(),
        Kind::Scalar(scalar) => scalar.to_string(),
        Kind::Array(items) => {
            let items: Vec<String> = items.iter().map(|item| text_of(item)).collect();
            items.join(",")
        }
        Kind::Object(_) => "[object Object]".to_owned(),
    }
}

/// The first type of a schema, which may list several.
fn type_of(schema: &Tree) -> &str {
    let kind = schema.get("type");
    let first = kind.and_then(|kind| match kind.items() {
        Some(items) => items.first(),
        None => Some(kind),
    });
    first.and_then(|kind| kind.as_str()).unwrap_or_default()
}

/// What `allOf` describes as one object, as far as generating a body needs.
fn merge(schemas: &[Node]) -> Result<Node, ImportError> {
    let mut properties: Vec<(String, Node)> = Vec::new();
    let mut example: Option<Vec<(String, Node)>> = None;
    let mut default = None;
    let mut values: Option<Vec<Node>> = None;
    for schema in schemas {
        if let Some(more) = schema.truthy("properties") {
            spread(&mut properties, more)?;
        }
        if let Some(more) = schema.truthy("example") {
            spread(example.get_or_insert_default(), more)?;
        }
        default = default.or_else(|| schema.get("default").cloned());
        if let Some(more) = schema.get("enum").and_then(|values| values.items()) {
            unite(values.get_or_insert_default(), more);
        }
    }
    let object = |entries| Tree::new(Kind::Object(key_order(entries)));
    let text = Tree::new(Kind::Scalar("object".into()))?;
    let mut merged = vec![
        ("type".to_owned(), text),
        ("properties".to_owned(), object(properties)?),
    ];
    if let Some(example) = example {
        merged.push(("example".to_owned(), object(example)?));
    }
    merged.extend(default.map(|default| ("default".to_owned(), default)));
    if let Some(values) = values {
        merged.push(("enum".to_owned(), Tree::new(Kind::Array(values))?));
    }
    Tree::new(Kind::Object(merged))
}

/// JavaScript's `{...into, ...from}`. A string spreads into its characters.
fn spread(into: &mut Vec<(String, Node)>, from: &Tree) -> Result<(), ImportError> {
    let characters = from.as_str().unwrap_or_default().chars().enumerate();
    let characters = characters
        .map(|(index, c)| {
            let text = Tree::new(Kind::Scalar(c.to_string().into()))?;
            Ok((index.to_string(), text))
        })
        .collect::<Result<Vec<_>, ImportError>>()?;
    let entries = from.entries().into_iter().map(|(k, v)| (k, Rc::clone(v)));
    for (key, value) in entries.chain(characters) {
        match into.iter_mut().find(|(known, _)| *known == key) {
            Some(entry) => entry.1 = value,
            None => into.push((key, value)),
        }
    }
    Ok(())
}

/// Adds the values that are not listed yet.
fn unite(into: &mut Vec<Node>, more: &[Node]) {
    for value in more {
        let same = |known: &Node| match (&known.kind, &value.kind) {
            (Kind::Scalar(a), Kind::Scalar(b)) => a == b,
            _ => Rc::ptr_eq(known, value),
        };
        if !into.iter().any(same) {
            into.push(Rc::clone(value));
        }
    }
}

impl Generator {
    fn spend(&mut self, level: usize, length: usize) -> Result<(), ImportError> {
        // A line of the body: its indentation, its text, and punctuation.
        let cost = 2 * level + length + 8;
        self.left = self.left.checked_sub(cost).ok_or(ImportError::TooLarge)?;
        Ok(())
    }

    /// A value from the specification as it is.
    pub(super) fn copy(&mut self, node: &Tree, level: usize) -> Result<Value, ImportError> {
        let length = node.as_str().map_or(0, str::len);
        self.spend(level, length)?;
        Ok(match &node.kind {
            Kind::Scalar(value) => value.clone(),
            Kind::Array(items) => {
                let items = items.iter().map(|item| self.copy(item, level + 1));
                Value::Array(items.collect::<Result<_, _>>()?)
            }
            Kind::Object(entries) => {
                let mut object = Map::new();
                for (key, value) in entries {
                    self.spend(level, key.len())?;
                    object.insert(key.clone(), self.copy(value, level + 1)?);
                }
                Value::Object(object)
            }
        })
    }

    /// The example body for a schema, or `None` when it is not an object, which leaves the property
    /// that has it out.
    pub(super) fn generate(
        &mut self,
        schema: &Tree,
        level: usize,
    ) -> Result<Option<Value>, ImportError> {
        self.spend(level, 0)?;
        if !schema.is_object() {
            return Ok(None);
        }
        if let Some(values) = schema.get("enum").and_then(|values| values.items()) {
            let arguments: Vec<String> = values.iter().map(|value| argument(value)).collect();
            let template = format!("{{{{oneOf {}}}}}", arguments.join(" "));
            self.spend(level, template.len())?;
            return Ok(Some(template.into()));
        }
        if let Some(value) = schema.get("example").or_else(|| schema.get("default")) {
            return self.copy(value, level).map(mark_literals).map(Some);
        }
        if let Some(all) = schema.get("allOf").and_then(|all| all.items())
            && !all.is_empty()
        {
            return self.generate(merge(all)?.as_ref(), level);
        }
        let first = ["oneOf", "anyOf"]
            .iter()
            .find_map(|key| schema.get(key)?.items()?.first());
        if let Some(first) = first {
            return self.generate(first, level);
        }
        self.generate_type(schema, level).map(Some)
    }

    fn generate_type(&mut self, schema: &Tree, level: usize) -> Result<Value, ImportError> {
        let mut kind = type_of(schema);
        let properties = schema.truthy("properties");
        if kind.is_empty() && properties.is_some_and(|p| p.is_object()) {
            kind = "object";
        }
        let format = schema.get("format").and_then(|format| format.as_str());
        if let Some(template) = of_type(kind, format.unwrap_or_default()) {
            return Ok(template.into());
        }
        Ok(match kind {
            "array" => {
                let item = match schema.get("items") {
                    Some(items) => self.generate(items, level + 1)?,
                    None => None,
                };
                let csv = schema.get("collectionFormat").and_then(|f| f.as_str()) == Some("csv");
                if csv {
                    item.unwrap_or_default()
                } else {
                    Value::Array(vec![item.into()])
                }
            }
            "object" => {
                let mut object = Map::new();
                for (name, property) in properties.into_iter().flat_map(|p| p.entries()) {
                    self.spend(level, name.len())?;
                    if let Some(value) = self.generate(property, level + 1)? {
                        object.insert(name, value);
                    }
                }
                Value::Object(object)
            }
            _ => "".into(),
        })
    }
}
