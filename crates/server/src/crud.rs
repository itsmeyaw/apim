//! What a CRUD Route does with its Data Bucket: the operations, and filtering, sorting and paging
//! a list.
//!
//! Ported from Mockoon's `crud.ts` and `filters.ts`, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::cmp::Ordering;

use hyper::StatusCode;
use regress::Regex;

use crate::data_bucket::{self, Bucket, Highest, get, merged, segments, spread};
use crate::query;
use crate::request_data::RequestData;
use crate::template::value::{Object, Value, number_text, parse_number};
use crate::template::{Scope, Templates};

/// What is compared as text, at most.
const MAX_TEXT: usize = 32 * 1024 * 1024;

/// What a request to a CRUD Route asks for. `One` names an item by the `:id` after the path.
#[derive(Clone, Copy)]
pub(crate) enum Operation {
    List,
    GetOne,
    Create,
    Replace,
    ReplaceOne,
    Merge,
    MergeOne,
    Delete,
    DeleteOne,
}

impl Operation {
    pub(crate) fn of(method: &str, one: bool) -> Option<Self> {
        let method = method.to_ascii_uppercase();
        Some(match (method.as_str(), one) {
            ("GET", false) => Self::List,
            ("GET", true) => Self::GetOne,
            ("POST", false) => Self::Create,
            ("PUT", false) => Self::Replace,
            ("PUT", true) => Self::ReplaceOne,
            ("PATCH", false) => Self::Merge,
            ("PATCH", true) => Self::MergeOne,
            ("DELETE", false) => Self::Delete,
            ("DELETE", true) => Self::DeleteOne,
            _ => return None,
        })
    }
}

/// Each request that [`Operation::of`] knows.
pub(crate) const REQUESTS: [(&str, bool); 9] = [
    ("get", false),
    ("post", false),
    ("put", false),
    ("patch", false),
    ("delete", false),
    ("get", true),
    ("put", true),
    ("patch", true),
    ("delete", true),
];

pub(crate) struct Answer {
    /// `None` keeps the status of the Response.
    pub(crate) status: Option<StatusCode>,
    pub(crate) body: Value,
    /// How many items a list has, and how many of them match.
    pub(crate) counts: Option<(usize, usize)>,
}

/// One request to a CRUD Route.
pub(crate) struct Call<'a> {
    pub(crate) templates: &'a Templates,
    pub(crate) request: &'a RequestData,
    pub(crate) bucket: &'a Bucket,
    /// The property that identifies an item, such as `id` or `data.id`.
    pub(crate) key: &'a str,
    /// The Template the Data Bucket makes that property with, from [`id_template`].
    pub(crate) id_template: Option<&'a str>,
}

fn nothing() -> Value {
    Value::shallow_object(Object::new())
}

fn is_object(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// The text of a value, or nothing if it is too long to compare.
fn text(value: &Value) -> Cow<'_, str> {
    match value.as_str() {
        Some(text) => Cow::Borrowed(text),
        None => value
            .to_text(MAX_TEXT)
            .map_or(Cow::Borrowed(""), Cow::Owned),
    }
}

impl Call<'_> {
    pub(crate) fn answer(&self, operation: Operation) -> Answer {
        let answer = |status, body| Answer {
            status,
            body,
            counts: None,
        };
        match operation {
            Operation::List => self.list(),
            Operation::GetOne => {
                let (status, body) = self.one();
                answer(status, body)
            }
            _ => {
                let (status, body) = self.write(operation);
                answer(Some(status), body)
            }
        }
    }

    /// The `:id` of the path.
    fn id(&self) -> String {
        text(&self.request.params().get("id")).into_owned()
    }

    fn value(&self) -> Value {
        let content = self.bucket.content();
        content.map_or(Value::Undefined, |content| content.value)
    }

    fn one(&self) -> (Option<StatusCode>, Value) {
        let value = self.value();
        let Value::Array(array) = &value else {
            return (None, value);
        };
        match self.find(&array.items, &self.id()) {
            Some(index) => (None, value.get(&index.to_string())),
            None => (Some(StatusCode::NOT_FOUND), nothing()),
        }
    }

    /// The item named `id`: by its key if it is an object, or else by its position.
    fn find(&self, items: &[Value], id: &str) -> Option<usize> {
        let key: Vec<String> = self.key.split('.').map(str::to_owned).collect();
        // Comparing numbers spares writing each as text.
        let number = Some(parse_number(id)).filter(|&number| number_text(number) == id);
        let position = query::parse_int(id).unwrap_or(0);
        items.iter().enumerate().position(|(index, item)| {
            if !is_object(item) {
                return i64::try_from(index) == Ok(position);
            }
            match get(item, &key) {
                Value::Undefined | Value::Null => false,
                Value::Number(found) => Some(found) == number,
                found => text(&found) == id,
            }
        })
    }

    /// The request's body as parsed, or else its text, or else an empty object.
    fn body(&self) -> Value {
        match self.request.body() {
            Value::Undefined if self.request.raw().is_empty() => nothing(),
            Value::Undefined => Value::String(self.request.text()),
            body => body.clone(),
        }
    }

    /// A new id from the Template the Data Bucket makes its ids with.
    fn template_id(&self) -> Option<Value> {
        let scope = Scope {
            request: Some(self.request),
            response: false,
        };
        let rendered = self.templates.render(self.id_template?, scope).text.ok()?;
        let id = rendered.trim();
        let number = parse_number(id);
        match id {
            "" => None,
            id if number_text(number) == id => Some(Value::Number(number)),
            id => Some(Value::string(id)),
        }
    }

    fn write(&self, operation: Operation) -> (StatusCode, Value) {
        let body = match operation {
            Operation::Delete | Operation::DeleteOne => Value::Undefined,
            _ => self.body(),
        };
        // Rendered before anything waits for this request.
        let id = matches!(operation, Operation::Create)
            .then(|| self.template_id())
            .flatten();
        let _writing = self.templates.writing();
        if matches!(operation, Operation::Create) {
            let done = self
                .bucket
                .add(|value, highest| self.create(value, highest, body, id));
            return done.unwrap_or((StatusCode::NOT_FOUND, nothing()));
        }
        let done = self.bucket.change(|value| match operation {
            Operation::ReplaceOne => self.replace_one(value, body),
            Operation::Merge => merge(value, body),
            Operation::MergeOne => self.merge_one(value, &body),
            Operation::Delete => {
                *value = Value::Undefined;
                (StatusCode::OK, nothing())
            }
            Operation::DeleteOne => self.delete_one(value),
            _ => {
                *value = body.clone();
                (StatusCode::OK, body)
            }
        });
        done.unwrap_or((StatusCode::NOT_FOUND, nothing()))
    }

    /// Adds the body to a list, with an id if it has none; anything else is replaced by it.
    fn create(
        &self,
        value: &mut Value,
        highest: &mut Option<Highest>,
        mut body: Value,
        id: Option<Value>,
    ) -> (StatusCode, Value) {
        let known = highest.take().filter(|(key, _)| &**key == self.key);
        let mut known = known.map(|(_, number)| number);
        let Value::Array(array) = value else {
            *value = body.clone();
            return (StatusCode::CREATED, body);
        };
        let key = segments(self.key);
        if is_object(&body) && matches!(get(&body, &key), Value::Undefined) {
            let id = id.unwrap_or_else(|| {
                let highest = known.get_or_insert_with(|| highest_id(&array.items, &key));
                next_id(*highest)
            });
            // An id cannot be put into what is not an object, which stops Mockoon.
            drop(data_bucket::set(&mut body, &key, id));
        }
        let added = get(&body, &key);
        if let Some(items) = value.items_mut(body.depth()) {
            items.push(body.clone());
            *highest = known.map(|known| (self.key.into(), higher(known, &added)));
        }
        (StatusCode::CREATED, body)
    }

    /// Replaces an item, which keeps its id if the body has none.
    fn replace_one(&self, value: &mut Value, body: Value) -> (StatusCode, Value) {
        let Value::Array(array) = value else {
            *value = body.clone();
            return (StatusCode::OK, body);
        };
        let Some(index) = self.find(&array.items, &self.id()) else {
            return (StatusCode::NOT_FOUND, nothing());
        };
        let mut new = body;
        if let Some(old) = array.items.get(index).filter(|old| is_object(old)) {
            let key = segments(self.key);
            let has_id = !matches!(get(&new, &key), Value::Undefined);
            let id = get(old, &key);
            new = Value::shallow_object(spread(&new));
            if !has_id {
                drop(data_bucket::set(&mut new, &key, id));
            }
        }
        set_item(value, index, new.clone());
        (StatusCode::OK, new)
    }

    fn merge_one(&self, value: &mut Value, body: &Value) -> (StatusCode, Value) {
        let Value::Array(array) = value else {
            return merge_whole(value, body.clone());
        };
        let Some(index) = self.find(&array.items, &self.id()) else {
            return (StatusCode::NOT_FOUND, nothing());
        };
        let new = match array.items.get(index) {
            Some(old) if is_object(old) => merged(old, body),
            _ => body.clone(),
        };
        set_item(value, index, new.clone());
        (StatusCode::OK, new)
    }

    fn delete_one(&self, value: &mut Value) -> (StatusCode, Value) {
        let Value::Array(array) = value else {
            *value = Value::Undefined;
            return (StatusCode::OK, nothing());
        };
        let Some(index) = self.find(&array.items, &self.id()) else {
            return (StatusCode::NOT_FOUND, nothing());
        };
        if let Some(items) = value.items_mut(0) {
            items.remove(index);
        }
        (StatusCode::OK, nothing())
    }

    fn list(&self) -> Answer {
        let value = self.value();
        let Value::Array(array) = &value else {
            return Answer {
                status: None,
                body: value,
                counts: None,
            };
        };
        let (filtered, page) = Listing::of(self.request.query()).apply(&array.items);
        let counts = Some((array.items.len(), filtered));
        // The whole list is shared, not copied.
        let body = page.map_or_else(|| value.clone(), Value::shallow_array);
        Answer {
            status: None,
            body,
            counts,
        }
    }
}

fn set_item(value: &mut Value, index: usize, new: Value) {
    let holds = new.depth();
    if let Some(item) = value
        .items_mut(holds)
        .and_then(|items| items.get_mut(index))
    {
        *item = new;
    }
}

/// `PATCH` of the whole value: two lists are joined, objects merged.
fn merge(value: &mut Value, body: Value) -> (StatusCode, Value) {
    let Value::Array(added) = &body else {
        return merge_whole(value, body);
    };
    let Some(items) = value.items_mut(body.depth().saturating_sub(1)) else {
        return merge_whole(value, body);
    };
    items.extend_from_slice(&added.items);
    (StatusCode::OK, value.clone())
}

fn merge_whole(value: &mut Value, body: Value) -> (StatusCode, Value) {
    *value = if is_object(value) {
        merged(value, &body)
    } else {
        body
    };
    (StatusCode::OK, value.clone())
}

fn higher(highest: Option<f64>, id: &Value) -> Option<f64> {
    match id {
        Value::Number(id) if highest.is_none_or(|highest| *id > highest) => Some(*id),
        _ => highest,
    }
}

fn highest_id(items: &[Value], key: &[String]) -> Option<f64> {
    let ids = items.iter().map(|item| get(item, key));
    ids.fold(None, |highest, id| higher(highest, &id))
}

/// One more than the highest number in use, or else a UUID.
fn next_id(highest: Option<f64>) -> Value {
    highest.map_or_else(
        || Value::string(uuid::Uuid::new_v4().to_string()),
        |highest| Value::Number(highest + 1.0),
    )
}

const EXPRESSION: &str = r"(?:\{\{\{[\s\S]*?\}\}\}|\{\{[\s\S]*?\}\})";

/// The expression a Data Bucket's Template gives the property `key` of its items, so that new
/// items get the same kind of id.
pub(crate) fn id_template(source: &str, key: &str) -> Option<String> {
    if !source.contains("{{") {
        return None;
    }
    let key = segments(key);
    // Blanked, so that their braces and colons are not taken for those of the JSON.
    let structure = Regex::new(EXPRESSION)
        .ok()?
        .replace_all_with(source, |found| " ".repeat(found.range().len()));
    let tokens = Regex::new(r#"\{|\}|["']?([A-Za-z_$][\w$]*)["']?\s*:"#).ok()?;
    let value = Regex::new(&format!(r#"^\s*"?({EXPRESSION}+)"?"#)).ok()?;
    let mut paths: Vec<Vec<&str>> = Vec::new();
    let mut pending = None;
    for token in tokens.find_iter(&structure) {
        match &structure[token.range()] {
            "{" => {
                let path = pending.take().or_else(|| paths.last().cloned());
                paths.push(path.unwrap_or_default());
            }
            "}" => {
                paths.pop();
                pending = None;
            }
            _ => {
                let name = &structure[token.group(1)?];
                let mut path = paths.last().cloned().unwrap_or_default();
                path.push(name);
                if path == key {
                    let after = value.find(&source[token.end()..]);
                    if let Some(found) = after.and_then(|found| found.group(1)) {
                        return Some(source[token.end()..][found].to_owned());
                    }
                }
                pending = Some(path);
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operator {
    Equals,
    NotEquals,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    Like,
    Start,
    End,
}

struct Filter {
    path: String,
    operator: Operator,
    /// Any of them, or for `ne` all of them, must hold.
    values: Vec<String>,
}

/// Text as ECMAScript compares it without regard to case.
fn fold(text: &str) -> String {
    let upper = |c: char| {
        let mut upper = c.to_uppercase();
        match (upper.next(), upper.next()) {
            (Some(upper), None) if c.is_ascii() || !upper.is_ascii() => upper,
            _ => c,
        }
    };
    text.chars().map(upper).collect()
}

/// JavaScript's `parseFloat(text)` is not `NaN`.
fn starts_with_number(text: &str) -> bool {
    let text = text.trim_start();
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    let digits = text.strip_prefix('.').unwrap_or(text);
    digits.starts_with(|c: char| c.is_ascii_digit()) || text.starts_with("Infinity")
}

/// JavaScript orders text by its UTF-16 units.
fn utf16_order(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// What JavaScript compares with `<`: text, or else a number.
enum Comparable {
    Text(String),
    Number(f64),
}

impl Comparable {
    fn of(value: &Value) -> Self {
        match value {
            Value::Undefined | Value::Null | Value::Bool(_) | Value::Number(_) => {
                Self::Number(value.to_number())
            }
            value => Self::Text(text(value).into_owned()),
        }
    }

    fn number(&self) -> f64 {
        match self {
            Self::Text(text) => parse_number(text),
            Self::Number(number) => *number,
        }
    }

    /// `None` where neither `<`, `>` nor equality holds, as with `NaN`.
    fn order(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => Some(utf16_order(a, b)),
            (a, b) => a.number().partial_cmp(&b.number()),
        }
    }
}

impl Operator {
    /// Splits `name_like` into the path and what to do with it.
    fn split(key: &str) -> Option<(&str, Self)> {
        let (path, name) = key.rsplit_once('_')?;
        let operator = match name {
            "eq" => Self::Equals,
            "ne" => Self::NotEquals,
            "gt" => Self::Greater,
            "gte" => Self::GreaterOrEqual,
            "lt" => Self::Less,
            "lte" => Self::LessOrEqual,
            "like" => Self::Like,
            "start" => Self::Start,
            "end" => Self::End,
            _ => return None,
        };
        Some((path, operator))
    }

    fn equals(data: &Value, query: &str) -> bool {
        let written = text(data);
        #[expect(clippy::float_cmp, reason = "`===` compares numbers exactly")]
        let same_number = || data.to_number() == parse_number(query);
        written == query
            || starts_with_number(&written) && starts_with_number(query) && same_number()
    }

    fn holds(self, data: &Value, query: &str) -> bool {
        let order = || Comparable::of(data).order(&Comparable::Text(query.to_owned()));
        match self {
            Self::Equals => Self::equals(data, query),
            Self::NotEquals => !Self::equals(data, query),
            Self::Greater => order().is_some_and(Ordering::is_gt),
            Self::GreaterOrEqual => order().is_some_and(Ordering::is_ge),
            Self::Less => order().is_some_and(Ordering::is_lt),
            Self::LessOrEqual => order().is_some_and(Ordering::is_le),
            Self::Like => fold(&text(data)).contains(&fold(query)),
            Self::Start => fold(&text(data)).starts_with(&fold(query)),
            Self::End => fold(&text(data)).ends_with(&fold(query)),
        }
    }
}

impl Filter {
    fn read((key, value): (std::sync::Arc<str>, Value)) -> Option<Self> {
        let (path, operator) = Operator::split(&key)?;
        let one = |value: &Value| value.as_str().map(str::to_owned);
        let values: Vec<String> = match &value {
            Value::Array(array) => array.items.iter().filter_map(one).collect(),
            value => one(value).into_iter().collect(),
        };
        (!values.is_empty()).then(|| Self {
            path: path.to_owned(),
            operator,
            values,
        })
    }

    fn keeps(&self, item: &Value) -> bool {
        let data = if self.path.is_empty() {
            item.clone()
        } else {
            get(item, &segments(&self.path))
        };
        let holds = |value: &String| self.operator.holds(&data, value);
        if self.operator == Operator::NotEquals {
            self.values.iter().all(holds)
        } else {
            self.values.iter().any(holds)
        }
    }
}

/// Whether any text or number in `value` holds `needle`, which is folded.
fn found(value: &Value, needle: &str) -> bool {
    match value {
        Value::Object(object) => object.items.values().any(|value| found(value, needle)),
        Value::Array(array) => array.items.iter().any(|value| found(value, needle)),
        Value::Null | Value::Bool(_) => false,
        value => fold(&text(value)).contains(needle),
    }
}

struct Listing {
    search: Option<String>,
    filters: Vec<Filter>,
    sort: Option<String>,
    descending: bool,
    /// The first and last position of the page.
    page: Option<(i64, i64)>,
}

impl Listing {
    fn of(query: &Value) -> Self {
        let asked = |name: &str| query.get(name).as_str().map(str::to_owned);
        let number = |name: &str, default| {
            let number = asked(name).and_then(|text| query::parse_int(&text));
            number.filter(|&number| number != 0).unwrap_or(default)
        };
        let paged = ["limit", "page"]
            .iter()
            .any(|name| !matches!(query.get(name), Value::Undefined));
        let (limit, page) = (number("limit", 10), number("page", 1));
        let start = page.saturating_sub(1).saturating_mul(limit);
        Self {
            search: asked("search")
                .filter(|search| !search.is_empty())
                .map(|search| fold(&search)),
            filters: query
                .entries()
                .into_iter()
                .filter_map(Filter::read)
                .collect(),
            sort: asked("sort"),
            descending: asked("order").is_some_and(|order| order == "desc"),
            page: paged.then(|| (start, page.saturating_mul(limit))),
        }
    }

    /// How many items match, and those of the page; `None` if that is all of them as they are.
    fn apply(&self, items: &[Value]) -> (usize, Option<Vec<Value>>) {
        let narrows = self.search.is_some() || !self.filters.is_empty();
        if !narrows && self.sort.is_none() && self.page.is_none() {
            return (items.len(), None);
        }
        let mut kept: Vec<&Value> = items
            .iter()
            .filter(|item| {
                self.search
                    .as_ref()
                    .is_none_or(|needle| found(item, needle))
            })
            .filter(|item| self.filters.iter().all(|filter| filter.keeps(item)))
            .collect();
        let count = kept.len();
        if let Some(sort) = &self.sort {
            kept = sorted(&kept, sort, self.descending);
        }
        let page = match self.page {
            Some((start, end)) => query::slice(&kept, start, end),
            None => &kept,
        };
        (count, Some(page.iter().map(|&item| item.clone()).collect()))
    }
}

/// Mockoon's sort: by one property, or the item itself, text without regard to case.
fn sorted<'a>(items: &[&'a Value], property: &str, descending: bool) -> Vec<&'a Value> {
    let key = |item: &Value| {
        let value = if is_object(item) {
            item.get(property)
        } else {
            item.clone()
        };
        match value.as_str() {
            Some(text) => Comparable::Text(text.to_lowercase()),
            None => Comparable::of(&value),
        }
    };
    let keyed: Vec<(Comparable, &Value)> = items.iter().map(|&item| (key(item), item)).collect();
    let mut order: Vec<usize> = (0..keyed.len()).collect();
    js_sort(&mut order, |&a, &b| {
        let found = keyed[a].0.order(&keyed[b].0).unwrap_or(Ordering::Equal);
        if descending { found.reverse() } else { found }
    });
    order.iter().map(|&index| keyed[index].1).collect()
}

/// Below this many items, V8 sorts them as here.
const RUN: usize = 64;

/// Sorts as V8 does: an ascending or descending start is kept and the rest inserted by binary
/// search, longer lists in runs that are then merged.
///
/// A list in which some items lack the property to sort by has no total order. This then still
/// gives Mockoon's order, where the standard library's sort may panic.
fn js_sort<T: Copy>(items: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
    for run in items.chunks_mut(RUN) {
        insertion_sort(run, &compare);
    }
    let mut width = RUN;
    while width < items.len() {
        for pair in items.chunks_mut(width * 2) {
            merge_runs(pair, width, &compare);
        }
        width *= 2;
    }
}

fn insertion_sort<T: Copy>(items: &mut [T], compare: &impl Fn(&T, &T) -> Ordering) {
    let descends = |pair: &[T]| compare(&pair[1], &pair[0]).is_lt();
    let Some(descending) = items.get(..2).map(descends) else {
        return;
    };
    let sorted = items
        .windows(2)
        .position(|pair| descends(pair) != descending)
        .map_or(items.len(), |at| at + 1);
    if descending {
        items[..sorted].reverse();
    }
    for next in sorted..items.len() {
        let pivot = items[next];
        let at = items[..next].partition_point(|item| !compare(&pivot, item).is_lt());
        items[at..=next].rotate_right(1);
    }
}

/// Merges `items[..middle]` and `items[middle..]`, both sorted.
fn merge_runs<T: Copy>(items: &mut [T], middle: usize, compare: &impl Fn(&T, &T) -> Ordering) {
    if middle >= items.len() {
        return;
    }
    let left = items[..middle].to_vec();
    let (mut from_left, mut from_right) = (0, middle);
    for to in 0..items.len() {
        let Some(&next) = left.get(from_left) else {
            break;
        };
        let right = items.get(from_right).copied();
        if let Some(right) = right.filter(|right| compare(right, &next).is_lt()) {
            items[to] = right;
            from_right += 1;
        } else {
            items[to] = next;
            from_left += 1;
        }
    }
}
