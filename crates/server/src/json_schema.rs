//! `valid_json_schema`: JSON Schema draft-07 as Mockoon's validator reads it (Ajv in strict mode
//! with ajv-formats), which refuses a schema that has a keyword or format it does not know.

mod formats;

use std::collections::HashSet;

use crate::regexp::{Searches, compile};
use crate::template::value::{Object, Value};

/// Schemas inside each other, `$ref` included.
const MAX_DEPTH: usize = 64;
/// Schemas applied to values, for one Rule.
const MAX_STEPS: usize = 200_000;

/// Whether `data` is valid. `None` when the work limit was reached, so that nothing is known.
pub(crate) fn valid(schema: &Value, data: &Value, searches: &mut Searches) -> Option<bool> {
    let mut validation = Validation {
        root: schema,
        searches,
        steps: 0,
        gave_up: false,
    };
    if !well_formed(schema, schema, 0) {
        return Some(false);
    }
    let valid = validation.is(schema, data, 0);
    (!validation.gave_up && !validation.searches.gave_up()).then_some(valid)
}

/// The text of each string in an array of at least `least`.
fn strings(value: &Value, least: usize) -> Option<Vec<&str>> {
    let Value::Array(array) = value else {
        return None;
    };
    let strings: Option<Vec<_>> = array.items.iter().map(Value::as_str).collect();
    strings.filter(|strings| strings.len() >= least)
}

fn is_type_name(name: &str) -> bool {
    matches!(
        name,
        "string" | "number" | "integer" | "boolean" | "object" | "array" | "null"
    )
}

fn is_count(value: &Value) -> bool {
    matches!(value, Value::Number(number) if *number >= 0.0 && number.fract() == 0.0)
}

/// What a `$ref` within the schema points at.
fn target<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if pointer.is_empty() {
        return Some(root);
    }
    pointer
        .strip_prefix('/')?
        .split('/')
        .try_fold(root, |value, part| {
            let part = part.replace("~1", "/").replace("~0", "~");
            match value {
                Value::Object(object) => object.items.get(part.as_str()),
                Value::Array(array) => array.items.get(part.parse::<usize>().ok()?),
                _ => None,
            }
        })
}

/// Whether Ajv would compile the schema.
fn well_formed(root: &Value, schema: &Value, depth: usize) -> bool {
    match schema {
        Value::Bool(_) => true,
        Value::Object(object) => object
            .items
            .iter()
            .all(|(keyword, value)| known(root, &object.items, (keyword, value), depth)),
        _ => false,
    }
}

fn known(root: &Value, schema: &Object, (keyword, value): (&str, &Value), depth: usize) -> bool {
    let sub = |schema: &Value| depth < MAX_DEPTH && well_formed(root, schema, depth + 1);
    let subs = |value: &Value| matches!(value, Value::Array(a) if !a.items.is_empty() && a.items.iter().all(sub));
    let map = |value: &Value| matches!(value, Value::Object(o) if o.items.values().all(sub));
    match keyword {
        "title" | "description" | "default" | "examples" | "$comment" | "$id" | "readOnly"
        | "writeOnly" | "contentEncoding" | "contentMediaType" | "const" => true,
        "$schema" => value.as_str().is_some_and(|draft| {
            draft.trim_end_matches('#') == "http://json-schema.org/draft-07/schema"
        }),
        // A schema a `$ref` leads back to is not walked again.
        "$ref" => value
            .as_str()
            .is_some_and(|r| target(root, r).is_some_and(|t| depth >= 8 || sub(t))),
        "type" => value.as_str().map_or_else(
            || strings(value, 1).is_some_and(|names| names.into_iter().all(is_type_name)),
            is_type_name,
        ),
        "nullable" => matches!(value, Value::Bool(_)) && schema.contains_key("type"),
        "enum" => matches!(value, Value::Array(values) if !values.items.is_empty()),
        "required" => strings(value, 0).is_some(),
        "minLength" | "maxLength" | "minItems" | "maxItems" | "minProperties" | "maxProperties" => {
            is_count(value)
        }
        "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => {
            matches!(value, Value::Number(_))
        }
        "multipleOf" => matches!(value, Value::Number(number) if *number > 0.0),
        "uniqueItems" => matches!(value, Value::Bool(_)),
        "pattern" => value.as_str().is_some_and(|p| compile(p, "u").is_ok()),
        "format" => value.as_str().is_some_and(formats::is_known),
        "items" => match value {
            Value::Array(array) => array.items.iter().all(sub),
            value => sub(value),
        },
        "additionalProperties" | "propertyNames" | "contains" | "not" => sub(value),
        // Ajv refuses a keyword that would have no effect.
        "additionalItems" => matches!(schema.get("items"), Some(Value::Array(_))) && sub(value),
        "if" => (schema.contains_key("then") || schema.contains_key("else")) && sub(value),
        "then" | "else" => schema.contains_key("if") && sub(value),
        "allOf" | "anyOf" | "oneOf" => subs(value),
        "properties" | "definitions" | "$defs" => map(value),
        "patternProperties" => {
            map(value)
                && matches!(value, Value::Object(o) if o.items.keys().all(|p| compile(p, "u").is_ok()))
        }
        "dependencies" => {
            matches!(value, Value::Object(o) if o.items.values().all(|d| strings(d, 0).is_some() || sub(d)))
        }
        _ => false,
    }
}

/// The text in quotes, with what could be read as the end of it escaped.
fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// Deep equality, as `const`, `enum` and `uniqueItems` compare.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Array(array) => {
            out.push('[');
            for item in &array.items {
                canonical(item, out);
                out.push(',');
            }
            out.push(']');
        }
        Value::Object(object) => {
            out.push('{');
            let mut entries: Vec<_> = object.items.iter().collect();
            entries.sort_by_key(|(key, _)| *key);
            for (key, value) in entries {
                quoted(key, out);
                out.push(':');
                canonical(value, out);
                out.push(',');
            }
            out.push('}');
        }
        Value::String(text) | Value::Safe(text) => quoted(text, out),
        Value::Undefined | Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::Date(time) => {
            out.push('d');
            out.push_str(&time.to_string());
        }
    }
}

fn key(value: &Value) -> String {
    let mut out = String::new();
    canonical(value, &mut out);
    out
}

fn has_type(data: &Value, name: &str) -> bool {
    match name {
        "string" => data.as_str().is_some(),
        "number" => matches!(data, Value::Number(_)),
        "integer" => matches!(data, Value::Number(number) if number.fract() == 0.0),
        "boolean" => matches!(data, Value::Bool(_)),
        "object" => matches!(data, Value::Object(_) | Value::Date(_)),
        "array" => matches!(data, Value::Array(_)),
        _ => matches!(data, Value::Null),
    }
}

struct Validation<'a> {
    root: &'a Value,
    searches: &'a mut Searches,
    steps: usize,
    gave_up: bool,
}

impl Validation<'_> {
    fn is(&mut self, schema: &Value, data: &Value, depth: usize) -> bool {
        self.steps += 1;
        self.gave_up |= self.steps > MAX_STEPS || depth > MAX_DEPTH || self.searches.gave_up();
        if self.gave_up {
            return false;
        }
        let Value::Object(object) = schema else {
            return schema.truthy();
        };
        let schema = &object.items;
        schema.iter().all(|(keyword, value)| {
            self.general(schema, (keyword, value), data, depth)
                && match data {
                    Value::Number(number) => number_keyword(keyword, value, *number),
                    Value::String(text) => self.string(keyword, value, text),
                    Value::Array(array) => {
                        self.array(schema, (keyword, value), &array.items, depth)
                    }
                    Value::Object(object) => {
                        self.object(schema, (keyword, value), &object.items, depth)
                    }
                    _ => true,
                }
        })
    }

    /// The keywords that apply to a value of any type.
    fn general(
        &mut self,
        schema: &Object,
        (keyword, value): (&str, &Value),
        data: &Value,
        depth: usize,
    ) -> bool {
        let next = depth + 1;
        let items = |value: &Value| match value {
            Value::Array(array) => array.items.clone(),
            _ => Vec::new(),
        };
        match keyword {
            "type" => {
                matches!(data, Value::Null) && schema.get("nullable").is_some_and(Value::truthy)
                    || value.as_str().map_or_else(
                        || strings(value, 1).is_some_and(|n| n.iter().any(|n| has_type(data, n))),
                        |name| has_type(data, name),
                    )
            }
            "enum" => {
                let data = key(data);
                items(value).iter().any(|one| key(one) == data)
            }
            "const" => key(value) == key(data),
            "$ref" => {
                let found = value.as_str().and_then(|r| target(self.root, r).cloned());
                found.is_some_and(|schema| self.is(&schema, data, next))
            }
            "not" => !self.is(value, data, next),
            "allOf" => items(value).iter().all(|one| self.is(one, data, next)),
            "anyOf" => items(value).iter().any(|one| self.is(one, data, next)),
            "oneOf" => {
                let passing = items(value)
                    .iter()
                    .filter(|one| self.is(one, data, next))
                    .count();
                passing == 1
            }
            "if" => {
                let branch = if self.is(value, data, next) {
                    "then"
                } else {
                    "else"
                };
                schema
                    .get(branch)
                    .is_none_or(|branch| self.is(branch, data, next))
            }
            _ => true,
        }
    }

    fn string(&mut self, keyword: &str, value: &Value, text: &str) -> bool {
        let length = || Value::count(text.chars().count()).to_number();
        match keyword {
            "minLength" => length() >= value.to_number(),
            "maxLength" => length() <= value.to_number(),
            "pattern" => value
                .as_str()
                .and_then(|pattern| compile(pattern, "u").ok())
                .is_some_and(|pattern| self.searches.test(&pattern, text)),
            "format" => value
                .as_str()
                .is_some_and(|format| formats::text(format, text, self.searches)),
            _ => true,
        }
    }

    fn array(
        &mut self,
        schema: &Object,
        (keyword, value): (&str, &Value),
        data: &[Value],
        depth: usize,
    ) -> bool {
        let next = depth + 1;
        let length = Value::count(data.len()).to_number();
        match keyword {
            "minItems" => length >= value.to_number(),
            "maxItems" => length <= value.to_number(),
            "uniqueItems" => {
                let mut seen = HashSet::new();
                !value.truthy() || data.iter().all(|item| seen.insert(key(item)))
            }
            "contains" => data.iter().any(|item| self.is(value, item, next)),
            "items" => match value {
                Value::Array(tuple) => {
                    let pairs = tuple.items.iter().zip(data);
                    pairs
                        .into_iter()
                        .all(|(schema, item)| self.is(schema, item, next))
                }
                schema => data.iter().all(|item| self.is(schema, item, next)),
            },
            "additionalItems" => match schema.get("items") {
                Some(Value::Array(tuple)) => {
                    let mut rest = data.iter().skip(tuple.items.len());
                    rest.all(|item| self.is(value, item, next))
                }
                _ => true,
            },
            _ => true,
        }
    }

    fn object(
        &mut self,
        schema: &Object,
        (keyword, value): (&str, &Value),
        data: &Object,
        depth: usize,
    ) -> bool {
        let next = depth + 1;
        let length = Value::count(data.len()).to_number();
        let entries = |value: &Value| match value {
            Value::Object(object) => object.items.clone(),
            _ => Object::new(),
        };
        let has = |names: &Value| {
            strings(names, 0).is_some_and(|names| names.iter().all(|name| data.contains_key(*name)))
        };
        match keyword {
            "minProperties" => length >= value.to_number(),
            "maxProperties" => length <= value.to_number(),
            "required" => has(value),
            "properties" => entries(value).iter().all(|(name, schema)| {
                data.get(name)
                    .is_none_or(|item| self.is(schema, item, next))
            }),
            "patternProperties" => entries(value).iter().all(|(pattern, schema)| {
                data.iter()
                    .all(|(name, item)| !self.named(pattern, name) || self.is(schema, item, next))
            }),
            "additionalProperties" => {
                let listed = schema.get("properties").map(entries);
                let patterns = schema.get("patternProperties").map(entries);
                data.iter().all(|(name, item)| {
                    listed.as_ref().is_some_and(|l| l.contains_key(name))
                        || patterns
                            .as_ref()
                            .is_some_and(|p| p.keys().any(|p| self.named(p, name)))
                        || self.is(value, item, next)
                })
            }
            "propertyNames" => data
                .keys()
                .all(|name| self.is(value, &Value::string(name.as_ref()), next)),
            "dependencies" => entries(value).iter().all(|(name, dependency)| {
                !data.contains_key(name)
                    || match dependency {
                        Value::Array(_) => has(dependency),
                        schema => self.is(schema, &Value::shallow_object(data.clone()), next),
                    }
            }),
            _ => true,
        }
    }

    fn named(&mut self, pattern: &str, name: &str) -> bool {
        compile(pattern, "u").is_ok_and(|pattern| self.searches.test(&pattern, name))
    }
}

fn number_keyword(keyword: &str, value: &Value, data: f64) -> bool {
    let limit = value.to_number();
    match keyword {
        "minimum" => data >= limit,
        "maximum" => data <= limit,
        "exclusiveMinimum" => data > limit,
        "exclusiveMaximum" => data < limit,
        "multipleOf" => (data / limit).fract() == 0.0,
        "format" => value
            .as_str()
            .is_some_and(|format| formats::number(format, data)),
        _ => true,
    }
}
