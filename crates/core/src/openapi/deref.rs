//! Replacing every `$ref` with what it points to.
//!
//! The result shares what is referred to more than once, as Mockoon's does, so a specification
//! whose references multiply stays small here. What Mockoon's order of visits and its cache make of
//! circular references is reproduced: the second visit on a path is an empty object.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::Value;

use super::document;
use super::import::ImportError;

/// How deep the result, and the visit that builds it, may go. The stack in [`super::import`] is
/// sized for it.
pub(super) const MAX_DEPTH: u32 = 2000;

/// How many values may be visited. Each different pointer into a part of the specification visits
/// that part again.
const MAX_VISITS: u32 = 5_000_000;

/// A document an external `$ref` names.
pub struct Document {
    /// Where it was found. References inside it are relative to this.
    pub location: String,
    pub content: String,
}

/// Loads the document `reference` names (the part before `#`), as written in the document at
/// `from`, which is `None` for the specification itself.
pub type LoadReference<'a> = dyn FnMut(Option<&str>, &str) -> Result<Document, String> + Send + 'a;

pub(super) type Node = Rc<Tree>;

/// A JSON value whose parts can be shared.
pub(super) struct Tree {
    pub(super) kind: Kind,
    depth: u32,
}

pub(super) enum Kind {
    Scalar(Value),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl Tree {
    pub(super) fn new(kind: Kind) -> Result<Node, ImportError> {
        let deepest = match &kind {
            Kind::Scalar(_) => None,
            Kind::Array(items) => items.iter().map(|item| item.depth).max(),
            Kind::Object(entries) => entries.iter().map(|(_, item)| item.depth).max(),
        };
        let depth = deepest.map_or(0, |deepest| deepest + 1);
        if depth > MAX_DEPTH {
            return Err(ImportError::TooLarge);
        }
        Ok(Rc::new(Self { kind, depth }))
    }

    pub(super) fn from_value(value: &Value) -> Result<Node, ImportError> {
        let kind = match value {
            Value::Array(items) => Kind::Array(
                items
                    .iter()
                    .map(Self::from_value)
                    .collect::<Result<_, _>>()?,
            ),
            Value::Object(object) => Kind::Object(
                object
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), Self::from_value(value)?)))
                    .collect::<Result<_, ImportError>>()?,
            ),
            scalar => Kind::Scalar(scalar.clone()),
        };
        Self::new(kind)
    }

    /// The property of an object.
    pub(super) fn get(&self, key: &str) -> Option<&Node> {
        match &self.kind {
            Kind::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The property, unless it is missing or `null`.
    pub(super) fn present(&self, key: &str) -> Option<&Node> {
        self.get(key)
            .filter(|node| !matches!(node.kind, Kind::Scalar(Value::Null)))
    }

    /// The property, if JavaScript would take it as true.
    pub(super) fn truthy(&self, key: &str) -> Option<&Node> {
        self.get(key).filter(|node| match &node.kind {
            Kind::Scalar(value) => is_truthy(value),
            _ => true,
        })
    }

    pub(super) fn as_str(&self) -> Option<&str> {
        match &self.kind {
            Kind::Scalar(value) => value.as_str(),
            _ => None,
        }
    }

    pub(super) fn items(&self) -> Option<&[Node]> {
        match &self.kind {
            Kind::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Whether this is an object or an array.
    pub(super) fn is_object(&self) -> bool {
        !matches!(self.kind, Kind::Scalar(_))
    }

    /// What `Object.keys` lists, with the values. An array has its indexes as keys.
    pub(super) fn entries(&self) -> Vec<(String, &Node)> {
        match &self.kind {
            Kind::Scalar(_) => Vec::new(),
            Kind::Array(items) => items
                .iter()
                .enumerate()
                .map(|(index, item)| (index.to_string(), item))
                .collect(),
            Kind::Object(entries) => entries.iter().map(|(k, v)| (k.clone(), v)).collect(),
        }
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// What a `$ref` points to: a document and, within it, a JSON pointer without the leading `/`.
type Target = (usize, Option<String>);

struct Source {
    location: Option<String>,
    root: Rc<Value>,
}

struct Dereference<'a, 'b> {
    /// The specification first, then what was loaded.
    sources: Vec<Source>,
    load: Option<&'a mut LoadReference<'b>>,
    /// Which source a reference written in a source turned out to be.
    found: HashMap<(usize, String), usize>,
    cache: HashMap<Target, Node>,
    visiting: HashSet<Target>,
    depth: u32,
    visits: u32,
}

/// Whether `name` is a URL to read over HTTP, not a path.
pub fn is_url(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Whether a reference names another document this can follow.
fn is_followed(reference: &str, from: Option<&str>) -> bool {
    if is_url(reference) || from.is_some_and(is_url) {
        return true;
    }
    // Only files that look like a specification, so that a `$ref` in an example, or one meant to
    // read something private, is left as it is.
    let lower = reference.to_ascii_lowercase();
    let file = [".json", ".yaml", ".yml"]
        .iter()
        .any(|end| lower.ends_with(end));
    // A scheme is at least two characters, so a Windows drive letter is not one.
    let scheme = reference.find(':').is_some_and(|colon| colon > 1);
    file && !scheme
}

/// The value a pointer leads to.
fn follow<'v>(root: &'v Value, pointer: &str) -> Option<&'v Value> {
    pointer.split('/').try_fold(root, |current, segment| {
        let segment = segment.replace("~1", "/").replace("~0", "~");
        match current {
            Value::Object(object) => object.get(&segment),
            Value::Array(items) => items.get(segment.parse::<usize>().ok()?),
            _ => None,
        }
    })
}

impl Dereference<'_, '_> {
    fn crawl(&mut self, value: &Value, source: usize) -> Result<Node, ImportError> {
        self.depth += 1;
        self.visits += 1;
        if self.depth > MAX_DEPTH || self.visits > MAX_VISITS {
            return Err(ImportError::TooLarge);
        }
        let node = match value {
            Value::Object(object) => match object.get("$ref").and_then(Value::as_str) {
                Some(reference) if !reference.is_empty() => {
                    match self.reference(reference, source)? {
                        Some(node) => node,
                        None => Tree::from_value(value)?,
                    }
                }
                _ => {
                    let entries = object
                        .iter()
                        .map(|(key, value)| Ok((key.clone(), self.crawl(value, source)?)))
                        .collect::<Result<_, ImportError>>()?;
                    Tree::new(Kind::Object(entries))?
                }
            },
            Value::Array(items) => {
                let items = items.iter().map(|item| self.crawl(item, source));
                Tree::new(Kind::Array(items.collect::<Result<_, _>>()?))?
            }
            scalar => Tree::new(Kind::Scalar(scalar.clone()))?,
        };
        self.depth -= 1;
        Ok(node)
    }

    /// What replaces a `$ref`, or `None` to leave it as it is.
    fn reference(&mut self, reference: &str, from: usize) -> Result<Option<Node>, ImportError> {
        let Some(target) = self.target(reference, from)? else {
            return Ok(None);
        };
        if let Some(node) = self.cache.get(&target) {
            return Ok(Some(Rc::clone(node)));
        }
        if self.visiting.contains(&target) {
            return Tree::new(Kind::Object(Vec::new())).map(Some);
        }
        let Some(source) = self.sources.get(target.0) else {
            return Ok(None);
        };
        let root = Rc::clone(&source.root);
        let value = match &target.1 {
            Some(pointer) => follow(&root, pointer),
            None => Some(root.as_ref()),
        };
        let Some(value) = value.filter(|value| is_truthy(value)) else {
            return Ok(None);
        };
        self.visiting.insert(target.clone());
        let node = self.crawl(value, target.0)?;
        self.visiting.remove(&target);
        self.cache.insert(target, Rc::clone(&node));
        Ok(Some(node))
    }

    fn target(&mut self, reference: &str, from: usize) -> Result<Option<Target>, ImportError> {
        if reference.starts_with('#') {
            let pointer = reference.strip_prefix("#/");
            return Ok(pointer.map(|pointer| (from, Some(pointer.to_owned()))));
        }
        let (document, fragment) = reference.split_once('#').unwrap_or((reference, ""));
        let pointer = (!fragment.is_empty())
            .then(|| fragment.strip_prefix('/').unwrap_or(fragment).to_owned());
        Ok(self.open(document, from)?.map(|source| (source, pointer)))
    }

    /// The source a reference written in `from` names, loading it the first time.
    fn open(&mut self, reference: &str, from: usize) -> Result<Option<usize>, ImportError> {
        let location = self.sources.get(from).and_then(|s| s.location.as_deref());
        let Some(load) = self
            .load
            .as_deref_mut()
            .filter(|_| is_followed(reference, location))
        else {
            return Ok(None);
        };
        let key = (from, reference.to_owned());
        if let Some(&source) = self.found.get(&key) {
            return Ok(Some(source));
        }
        let failed = |reason| ImportError::Reference {
            reference: reference.to_owned(),
            reason,
        };
        let document = load(location, reference).map_err(failed)?;
        let known = self
            .sources
            .iter()
            .position(|s| s.location.as_ref() == Some(&document.location));
        let source = if let Some(source) = known {
            source
        } else {
            let root = document::parse(&document.content).map_err(failed)?;
            self.sources.push(Source {
                location: Some(document.location),
                root: Rc::new(root),
            });
            self.sources.len() - 1
        };
        self.found.insert(key, source);
        Ok(Some(source))
    }
}

pub(super) fn dereference(
    specification: Value,
    load: Option<&mut LoadReference<'_>>,
) -> Result<Node, ImportError> {
    let root = Rc::new(specification);
    let mut dereference = Dereference {
        sources: vec![Source {
            location: None,
            root: Rc::clone(&root),
        }],
        load,
        found: HashMap::new(),
        cache: HashMap::new(),
        visiting: HashSet::new(),
        depth: 0,
        visits: 0,
    };
    dereference.crawl(&root, 0)
}
