//! The part of `JSONPath` that Mockoon can use: its own safety check already refuses most
//! scripts, so filters only compare and match (ADR 0004). Results follow `jsonpath-plus`.
//!
//! Templates use it, and so can Rules.

use crate::regexp::{Expression, GAVE_UP, Searches, compile};
use crate::template::Error;
use crate::template::value::Value;

/// Mockoon refuses a longer path.
const MAX_PATH: usize = 1000;
/// Parentheses inside each other in a filter.
const MAX_DEPTH: usize = 32;
/// Values looked at for one path.
const MAX_VISITS: usize = 1_000_000;

enum Step {
    Name(String),
    Union(Vec<String>),
    Wildcard,
    /// `..`: this value and everything below it.
    Descend,
    Slice(Option<i64>, Option<i64>, Option<i64>),
    /// `[(@.length-1)]`
    FromEnd(usize),
    Filter(Filter),
}

enum Filter {
    Any(Vec<Filter>),
    All(Vec<Filter>),
    Compare(Box<Filter>, &'static str, Box<Filter>),
    Literal(Value),
    Current(Vec<String>),
    Root(Vec<String>),
    /// `@property`: the name or index of the value.
    Property,
    Match(Box<Filter>, Expression),
}

/// A value found, and whether the path may have found several.
type Found = (Value, bool);

/// What `path` finds in `data`: one value, or an array when the path has a wildcard, filter,
/// slice, union or `..`. `None` if nothing is found or the path is not one Mockoon allows.
/// Adds the values looked at to `visits`.
pub(crate) fn query(data: &Value, path: &str, visits: &mut usize) -> Result<Option<Value>, Error> {
    let Some(steps) = parse(path) else {
        return Ok(None);
    };
    let mut run = Run {
        root: data,
        visits: 0,
        searches: Searches::default(),
    };
    let mut found = vec![(data.clone(), false)];
    for step in &steps {
        let mut next = Vec::new();
        for item in found {
            run.step(step, item, &mut next)?;
        }
        found = next;
    }
    if run.searches.gave_up() {
        return Err(Error::new(GAVE_UP));
    }
    *visits += run.visits;
    Ok(match found.as_slice() {
        [] => None,
        [(value, false)] => Some(value.clone()),
        _ => Some(Value::array(
            found.into_iter().map(|(value, _)| value).collect(),
        )?),
    })
}

struct Run<'a> {
    root: &'a Value,
    visits: usize,
    searches: Searches,
}

impl Run<'_> {
    fn visit(&mut self) -> Result<(), Error> {
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return Err(Error::new("the JSONPath looks at too many values"));
        }
        Ok(())
    }

    fn keep(&mut self, value: Value, several: bool, into: &mut Vec<Found>) -> Result<(), Error> {
        self.visit()?;
        if !matches!(value, Value::Undefined) {
            into.push((value, several));
        }
        Ok(())
    }

    fn step(&mut self, step: &Step, item: Found, into: &mut Vec<Found>) -> Result<(), Error> {
        let (value, several) = item;
        match step {
            Step::Name(name) => self.keep(value.get(name), several, into),
            Step::Union(names) => names
                .iter()
                .try_for_each(|name| self.keep(value.get(name), true, into)),
            Step::Wildcard => value
                .entries()
                .into_iter()
                .try_for_each(|(_, child)| self.keep(child, true, into)),
            Step::Descend => self.descend(value, several, into),
            Step::Slice(start, end, step) => self.slice(&value, (*start, *end, *step), into),
            Step::FromEnd(back) => {
                let length = value.get("length").to_number();
                #[expect(clippy::cast_precision_loss, reason = "a small offset")]
                let index = length - *back as f64;
                let name = crate::template::value::number_text(index);
                self.keep(value.get(&name), several, into)
            }
            Step::Filter(filter) => self.filter(filter, &value, into),
        }
    }

    /// The value, then everything below it, in the order it is written.
    fn descend(&mut self, value: Value, several: bool, into: &mut Vec<Found>) -> Result<(), Error> {
        let mut pending = vec![(value, several)];
        while let Some((value, several)) = pending.pop() {
            if matches!(value, Value::Array(_) | Value::Object(_)) {
                let children = value.entries().into_iter().rev();
                pending.extend(
                    children
                        .filter(|(_, child)| matches!(child, Value::Array(_) | Value::Object(_)))
                        .map(|(_, child)| (child, true)),
                );
            }
            self.keep(value, several, into)?;
        }
        Ok(())
    }

    fn slice(
        &mut self,
        value: &Value,
        (start, end, step): (Option<i64>, Option<i64>, Option<i64>),
        into: &mut Vec<Found>,
    ) -> Result<(), Error> {
        let Value::Array(array) = value else {
            return Ok(());
        };
        let length = i64::try_from(array.items.len()).unwrap_or(i64::MAX);
        let clamp = |index: i64| {
            let index = if index < 0 {
                index.saturating_add(length).max(0)
            } else {
                index.min(length)
            };
            usize::try_from(index).unwrap_or(0)
        };
        let start = clamp(start.unwrap_or(0));
        let end = clamp(end.filter(|&end| end != 0).unwrap_or(length));
        let step = usize::try_from(step.unwrap_or(1)).unwrap_or(1).max(1);
        let items = array.items.iter().take(end).skip(start).step_by(step);
        items
            .into_iter()
            .try_for_each(|item| self.keep(item.clone(), true, into))
    }

    fn filter(
        &mut self,
        filter: &Filter,
        value: &Value,
        into: &mut Vec<Found>,
    ) -> Result<(), Error> {
        let is_array = matches!(value, Value::Array(_));
        for (index, (name, child)) in value.entries().into_iter().enumerate() {
            self.visit()?;
            let property = if is_array {
                Value::count(index)
            } else {
                Value::String(name)
            };
            if self.evaluate(filter, &child, &property).truthy() {
                self.keep(child, true, into)?;
            }
        }
        Ok(())
    }

    fn evaluate(&mut self, filter: &Filter, current: &Value, property: &Value) -> Value {
        let follow = |from: &Value, names: &[String]| {
            names
                .iter()
                .fold(from.clone(), |value, name| value.get(name))
        };
        match filter {
            Filter::Any(parts) => Value::Bool(
                parts
                    .iter()
                    .any(|part| self.evaluate(part, current, property).truthy()),
            ),
            Filter::All(parts) => Value::Bool(
                parts
                    .iter()
                    .all(|part| self.evaluate(part, current, property).truthy()),
            ),
            Filter::Compare(left, operator, right) => {
                let left = self.evaluate(left, current, property);
                let right = self.evaluate(right, current, property);
                Value::Bool(compare(&left, operator, &right))
            }
            Filter::Literal(value) => value.clone(),
            Filter::Current(names) => follow(current, names),
            Filter::Root(names) => follow(self.root, names),
            Filter::Property => property.clone(),
            Filter::Match(text, pattern) => {
                let text = self.evaluate(text, current, property);
                let text = text.to_text(64 * 1024);
                Value::Bool(text.is_ok_and(|text| self.searches.test(pattern, &text)))
            }
        }
    }
}

/// JavaScript's comparison operators.
fn compare(left: &Value, operator: &str, right: &Value) -> bool {
    match operator {
        "===" => left.strict_equals(right),
        "!==" => !left.strict_equals(right),
        "==" => left.loose_equals(right),
        "!=" => !left.loose_equals(right),
        _ => {
            let order = match (left.as_str(), right.as_str()) {
                (Some(left), Some(right)) => Some(left.encode_utf16().cmp(right.encode_utf16())),
                _ => left.to_number().partial_cmp(&right.to_number()),
            };
            order.is_some_and(|order| match operator {
                "<" => order.is_lt(),
                "<=" => order.is_le(),
                ">" => order.is_gt(),
                _ => order.is_ge(),
            })
        }
    }
}

struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

fn parse(path: &str) -> Option<Vec<Step>> {
    if path.len() > MAX_PATH {
        return None;
    }
    let mut parser = Parser {
        rest: path.strip_prefix('$')?,
        depth: 0,
    };
    let mut steps = Vec::new();
    while !parser.rest.is_empty() {
        if parser.eat("..") {
            steps.push(Step::Descend);
        } else if !parser.eat(".") && !parser.rest.starts_with('[') {
            return None;
        }
        if parser.eat("[") {
            steps.push(parser.bracket()?);
        } else {
            steps.push(parser.name()?);
        }
    }
    Some(steps)
}

impl<'a> Parser<'a> {
    fn eat(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take_while(&mut self, wanted: impl Fn(char) -> bool) -> &'a str {
        let end = self.rest.find(|c| !wanted(c)).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    fn name(&mut self) -> Option<Step> {
        match self.take_while(|c| c != '.' && c != '[') {
            "" => None,
            "*" => Some(Step::Wildcard),
            // Operators of `jsonpath-plus` that are not supported.
            name if name.starts_with(['^', '~', '@']) => None,
            name => Some(Step::Name(name.to_owned())),
        }
    }

    /// What follows `[`, through its `]`.
    fn bracket(&mut self) -> Option<Step> {
        self.space();
        if self.eat("?(") {
            let filter = self.any()?;
            self.space();
            return self.eat(")]").then_some(Step::Filter(filter));
        }
        if self.eat("(@.length-") {
            let back = self.take_while(|c| c.is_ascii_digit()).parse().ok()?;
            return self.eat(")]").then_some(Step::FromEnd(back));
        }
        let mut names = Vec::new();
        loop {
            self.space();
            let name = match self.rest.chars().next()? {
                quote @ ('\'' | '"') => self.string(quote)?,
                _ => self
                    .take_while(|c| c != ',' && c != ']')
                    .trim_end()
                    .to_owned(),
            };
            names.push(name);
            self.space();
            if self.eat("]") {
                break;
            }
            if !self.eat(",") {
                return None;
            }
        }
        match names.as_mut_slice() {
            [name] if name == "*" => Some(Step::Wildcard),
            [name] if name.contains(':') => slice(name),
            [name] if !name.is_empty() => Some(Step::Name(std::mem::take(name))),
            [_] => None,
            _ => Some(Step::Union(names)),
        }
    }

    fn string(&mut self, quote: char) -> Option<String> {
        let inner = self.rest.strip_prefix(quote)?;
        let (text, rest) = inner.split_once(quote)?;
        self.rest = rest;
        Some(text.to_owned())
    }

    fn any(&mut self) -> Option<Filter> {
        let mut parts = vec![self.all()?];
        while self.operator(&["||"]).is_some() {
            parts.push(self.all()?);
        }
        Some(single(parts).unwrap_or_else(Filter::Any))
    }

    fn all(&mut self) -> Option<Filter> {
        let mut parts = vec![self.comparison()?];
        while self.operator(&["&&"]).is_some() {
            parts.push(self.comparison()?);
        }
        Some(single(parts).unwrap_or_else(Filter::All))
    }

    fn operator(&mut self, operators: &[&'static str]) -> Option<&'static str> {
        self.space();
        operators
            .iter()
            .copied()
            .find(|operator| self.eat(operator))
    }

    fn comparison(&mut self) -> Option<Filter> {
        let left = self.operand()?;
        let operators = ["===", "!==", "==", "!=", "<=", ">=", "<", ">"];
        Some(match self.operator(&operators) {
            Some(operator) => Filter::Compare(Box::new(left), operator, Box::new(self.operand()?)),
            None => left,
        })
    }

    fn operand(&mut self) -> Option<Filter> {
        self.space();
        if self.eat("(") {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return None;
            }
            let inner = self.any()?;
            self.depth -= 1;
            self.space();
            return self.eat(")").then_some(inner);
        }
        if self.eat("@property") {
            return self.matched(Filter::Property);
        }
        if self.eat("@") {
            let names = self.names()?;
            return self.matched(Filter::Current(names));
        }
        if self.eat("$") {
            return Some(Filter::Root(self.names()?));
        }
        self.literal().map(Filter::Literal)
    }

    /// `.a['b'][0]`, up to `.match(`.
    fn names(&mut self) -> Option<Vec<String>> {
        let mut names = Vec::new();
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '$';
        loop {
            if self.rest.starts_with(".match(") {
                return Some(names);
            }
            if self.eat(".") {
                names.push(self.take_while(word).to_owned());
            } else if self.eat("[") {
                self.space();
                let name = match self.rest.chars().next()? {
                    quote @ ('\'' | '"') => self.string(quote)?,
                    _ => self.take_while(|c| c != ']').trim_end().to_owned(),
                };
                if !self.eat("]") {
                    return None;
                }
                names.push(name);
            } else {
                return Some(names);
            }
        }
    }

    /// The operand, or whether it matches when `.match(/…/)` follows.
    fn matched(&mut self, operand: Filter) -> Option<Filter> {
        if !self.eat(".match(") {
            return Some(operand);
        }
        self.space();
        if !self.eat("/") {
            return None;
        }
        let mut escaped = false;
        let mut in_class = false;
        let end = self.rest.find(|c| {
            let ends = c == '/' && !escaped && !in_class;
            if !escaped && (c == '[' || c == ']') {
                in_class = c == '[';
            }
            escaped = c == '\\' && !escaped;
            ends
        })?;
        let pattern = &self.rest[..end];
        self.rest = &self.rest[end + 1..];
        let flags = self.take_while(|c| c.is_ascii_alphabetic());
        let pattern = compile(pattern, flags).ok()?;
        self.space();
        self.eat(")")
            .then(|| Filter::Match(Box::new(operand), pattern))
    }

    fn literal(&mut self) -> Option<Value> {
        if let Some(quote @ ('\'' | '"')) = self.rest.chars().next() {
            return self.string(quote).map(Value::string);
        }
        let word = self.take_while(|c| c.is_alphanumeric() || c == '.' || c == '-' || c == '+');
        Some(match word {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" => Value::Null,
            "undefined" => Value::Undefined,
            number => {
                let value = crate::template::value::parse_number(number);
                if number.is_empty() || value.is_nan() {
                    return None;
                }
                Value::Number(value)
            }
        })
    }
}

/// The only part of a list, or else the list.
fn single(mut parts: Vec<Filter>) -> Result<Filter, Vec<Filter>> {
    match parts.pop() {
        Some(only) if parts.is_empty() => Ok(only),
        Some(last) => {
            parts.push(last);
            Err(parts)
        }
        None => Err(parts),
    }
}

/// `start:end:step`, each optional.
fn slice(text: &str) -> Option<Step> {
    let mut parts = text.split(':').map(str::trim).map(|part| {
        if part.is_empty() {
            Some(None)
        } else {
            part.parse().ok().map(Some)
        }
    });
    let mut part = || parts.next().unwrap_or(Some(None));
    let (start, end, step) = (part()?, part()?, part()?);
    Some(Step::Slice(start, end, step))
}
