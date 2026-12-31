//! `JMESPath` (jmespath.org) with its standard functions.

use std::cmp::Ordering;

use crate::template::Error;
use crate::template::value::{Object, Value};

/// Longer expressions are not valid here.
const MAX_PATH: usize = 1000;
/// Parts of one expression, which also bounds how deep it nests.
const MAX_NODES: usize = 256;
/// Values looked at for one expression.
const MAX_VISITS: usize = 1_000_000;
/// Bytes of one string a function makes.
const MAX_TEXT: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq)]
enum Token {
    Name(String),
    QuotedName(String),
    Literal(Json),
    Number(i64),
    Symbol(&'static str),
}

/// A literal, kept as its text until evaluated.
#[derive(Debug, PartialEq)]
enum Json {
    Text(String),
    Json(String),
}

enum Node {
    Identity,
    Field(String),
    Literal(Value),
    Index(i64),
    Slice(Option<i64>, Option<i64>, i64),
    /// The right side of what the left one gives; nothing of `null`.
    Sub(Box<Node>, Box<Node>),
    Pipe(Box<Node>, Box<Node>),
    /// The right side of each item of the left array.
    Project(Box<Node>, Box<Node>),
    /// The same of each value of the left object.
    ProjectValues(Box<Node>, Box<Node>),
    ProjectIf(Box<Node>, Box<Node>, Box<Node>),
    Flatten(Box<Node>),
    Or(Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Not(Box<Node>),
    Compare(Box<Node>, &'static str, Box<Node>),
    List(Vec<Node>),
    Hash(Vec<(String, Node)>),
    Function(String, Vec<Node>),
    /// `&expression`, for a function.
    Reference(Box<Node>),
}

/// Why there is no result.
enum Stop {
    /// The expression does not apply.
    Invalid,
    Limit(Error),
}

/// What `expression` finds in `data`. Undefined for an expression that is not valid or does not
/// apply; `null` when nothing is found. Adds the values looked at to `visits`.
pub(crate) fn search(data: &Value, expression: &str, visits: &mut usize) -> Result<Value, Error> {
    let Some(node) = parse(expression) else {
        return Ok(Value::Undefined);
    };
    let mut run = Run { visits: 0 };
    let found = run.node(&node, data);
    *visits += run.visits;
    match found {
        Ok(value) => Ok(value),
        Err(Stop::Invalid) => Ok(Value::Undefined),
        Err(Stop::Limit(error)) => Err(error),
    }
}

const SYMBOLS: [&str; 24] = [
    "[]", "[?", "||", "&&", "==", "!=", "<=", ">=", ".", "*", "[", "]", "{", "}", "(", ")", ",",
    ":", "&", "|", "!", "<", ">", "@",
];

fn tokens(mut rest: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return Some(tokens);
        };
        if let Some(symbol) = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol)) {
            tokens.push(Token::Symbol(symbol));
            rest = &rest[symbol.len()..];
        } else if matches!(first, '"' | '\'' | '`') {
            let (text, after) = quoted(rest, first)?;
            tokens.push(match first {
                '"' => Token::QuotedName(serde_json::from_str(&format!("\"{text}\"")).ok()?),
                '\'' => Token::Literal(Json::Text(text.replace("\\'", "'"))),
                _ => Token::Literal(Json::Json(text.replace("\\`", "`"))),
            });
            rest = after;
        } else {
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let number = first == '-' || first.is_ascii_digit();
            let length = rest[first.len_utf8()..]
                .find(|c| !word(c))
                .map_or(rest.len(), |length| length + first.len_utf8());
            let (text, after) = rest.split_at(length);
            tokens.push(if number {
                Token::Number(text.parse().ok()?)
            } else if word(first) {
                Token::Name(text.to_owned())
            } else {
                return None;
            });
            rest = after;
        }
    }
}

/// The text between quotes, as written, and what follows.
fn quoted(rest: &str, quote: char) -> Option<(&str, &str)> {
    let inner = &rest[1..];
    let mut escaped = false;
    let end = inner.find(|c| {
        let ends = c == quote && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    })?;
    Some((&inner[..end], &inner[end + 1..]))
}

fn binding(token: Option<&Token>) -> u8 {
    let Some(Token::Symbol(symbol)) = token else {
        return 0;
    };
    match *symbol {
        "|" => 1,
        "||" => 2,
        "&&" => 3,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 5,
        "[]" => 9,
        "*" => 20,
        "[?" => 21,
        "." => 40,
        "!" => 45,
        "{" => 50,
        "[" => 55,
        "(" => 60,
        _ => 0,
    }
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    nodes: usize,
}

fn parse(expression: &str) -> Option<Node> {
    if expression.len() > MAX_PATH {
        return None;
    }
    let mut parser = Parser {
        tokens: tokens(expression)?.into_iter().peekable(),
        nodes: 0,
    };
    let node = parser.expression(0)?;
    parser.tokens.next().is_none().then_some(node)
}

impl Parser {
    fn count(&mut self) -> Option<()> {
        self.nodes += 1;
        (self.nodes <= MAX_NODES).then_some(())
    }

    fn eat(&mut self, symbol: &str) -> bool {
        self.tokens
            .next_if(|token| matches!(token, Token::Symbol(found) if *found == symbol))
            .is_some()
    }

    fn expect(&mut self, symbol: &str) -> Option<()> {
        self.eat(symbol).then_some(())
    }

    fn peek_is(&mut self, symbol: &str) -> bool {
        matches!(self.tokens.peek(), Some(Token::Symbol(found)) if *found == symbol)
    }

    fn expression(&mut self, right: u8) -> Option<Node> {
        self.count()?;
        let mut left = self.start()?;
        while right < binding(self.tokens.peek()) {
            self.count()?;
            left = self.operator(left)?;
        }
        Some(left)
    }

    fn start(&mut self) -> Option<Node> {
        Some(match self.tokens.next()? {
            Token::Name(name) if self.eat("(") => Node::Function(name, self.list(")")?),
            Token::Name(name) | Token::QuotedName(name) => Node::Field(name),
            Token::Literal(Json::Text(text)) => Node::Literal(Value::string(text)),
            Token::Literal(Json::Json(text)) => {
                let json = serde_json::from_str::<serde_json::Value>(&text).ok()?;
                Node::Literal(json.into())
            }
            Token::Number(_) => return None,
            Token::Symbol(symbol) => match symbol {
                "@" => Node::Identity,
                "!" => Node::Not(Box::new(self.expression(45)?)),
                "&" => Node::Reference(Box::new(self.expression(0)?)),
                "(" => {
                    let inner = self.expression(0)?;
                    self.expect(")")?;
                    inner
                }
                "*" => self.project_values(Node::Identity)?,
                "{" => self.hash()?,
                "[]" => self.flatten(Node::Identity)?,
                "[?" => self.filter(Node::Identity)?,
                "[" => match self.tokens.peek() {
                    Some(Token::Number(_) | Token::Symbol(":")) => self.index(Node::Identity)?,
                    Some(Token::Symbol("*")) => self.star_or_list()?,
                    _ => Node::List(self.list("]")?),
                },
                _ => return None,
            },
        })
    }

    /// `[*]`, or a list that starts with `*`.
    fn star_or_list(&mut self) -> Option<Node> {
        let mut after = Vec::new();
        after.extend(self.tokens.next());
        if self.eat("]") {
            return self.project(Node::Identity);
        }
        // Not `[*]`: the `*` starts the first item of a list.
        let first = self.project_values(Node::Identity)?;
        let mut items = vec![first];
        if self.eat(",") {
            items.extend(self.list("]")?);
        } else {
            self.expect("]")?;
        }
        Some(Node::List(items))
    }

    fn operator(&mut self, left: Node) -> Option<Node> {
        let Some(Token::Symbol(symbol)) = self.tokens.next() else {
            return None;
        };
        let left_box = |left: Node| Box::new(left);
        Some(match symbol {
            "." if self.eat("*") => self.project_values(left)?,
            "." => Node::Sub(left_box(left), Box::new(self.after_dot(40)?)),
            "|" => Node::Pipe(left_box(left), Box::new(self.expression(1)?)),
            "||" => Node::Or(left_box(left), Box::new(self.expression(2)?)),
            "&&" => Node::And(left_box(left), Box::new(self.expression(3)?)),
            "[]" => self.flatten(left)?,
            "[?" => self.filter(left)?,
            "[" => {
                if let Some(Token::Number(_) | Token::Symbol(":")) = self.tokens.peek() {
                    self.index(left)?
                } else {
                    self.expect("*")?;
                    self.expect("]")?;
                    self.project(left)?
                }
            }
            "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                Node::Compare(left_box(left), symbol, Box::new(self.expression(5)?))
            }
            _ => return None,
        })
    }

    fn list(&mut self, end: &str) -> Option<Vec<Node>> {
        let mut items = Vec::new();
        while !self.eat(end) {
            if !items.is_empty() {
                self.expect(",")?;
            }
            items.push(self.expression(0)?);
        }
        Some(items)
    }

    fn hash(&mut self) -> Option<Node> {
        let mut entries = Vec::new();
        loop {
            let (Token::Name(key) | Token::QuotedName(key)) = self.tokens.next()? else {
                return None;
            };
            self.expect(":")?;
            entries.push((key, self.expression(0)?));
            if self.eat("}") {
                return Some(Node::Hash(entries));
            }
            self.expect(",")?;
        }
    }

    fn after_dot(&mut self, right: u8) -> Option<Node> {
        if self.eat("[") {
            return Some(Node::List(self.list("]")?));
        }
        if self.eat("{") {
            return self.hash();
        }
        match self.tokens.peek()? {
            Token::Name(_) | Token::QuotedName(_) | Token::Symbol("*") => self.expression(right),
            _ => None,
        }
    }

    /// What applies to each item of a projection.
    fn each(&mut self, right: u8) -> Option<Node> {
        if binding(self.tokens.peek()) < 10 {
            Some(Node::Identity)
        } else if self.peek_is("[") || self.peek_is("[?") {
            self.expression(right)
        } else if self.eat(".") {
            self.after_dot(right)
        } else {
            None
        }
    }

    fn project(&mut self, left: Node) -> Option<Node> {
        Some(Node::Project(Box::new(left), Box::new(self.each(20)?)))
    }

    fn project_values(&mut self, left: Node) -> Option<Node> {
        Some(Node::ProjectValues(
            Box::new(left),
            Box::new(self.each(20)?),
        ))
    }

    fn flatten(&mut self, left: Node) -> Option<Node> {
        let flat = Node::Flatten(Box::new(left));
        Some(Node::Project(Box::new(flat), Box::new(self.each(9)?)))
    }

    fn filter(&mut self, left: Node) -> Option<Node> {
        let condition = self.expression(0)?;
        self.expect("]")?;
        let each = if self.peek_is("[]") {
            Node::Identity
        } else {
            self.each(21)?
        };
        Some(Node::ProjectIf(
            Box::new(left),
            Box::new(condition),
            Box::new(each),
        ))
    }

    /// `[1]` or `[1:2:3]`, after the `[`.
    fn index(&mut self, left: Node) -> Option<Node> {
        let mut parts = [None; 3];
        let mut part = 0;
        let mut sliced = false;
        loop {
            match self.tokens.next()? {
                Token::Number(number) => *parts.get_mut(part)? = Some(number),
                Token::Symbol(":") => {
                    part += 1;
                    sliced = true;
                }
                Token::Symbol("]") => break,
                _ => return None,
            }
        }
        let left = Box::new(left);
        if !sliced {
            return Some(Node::Sub(left, Box::new(Node::Index(parts[0]?))));
        }
        let [start, end, step] = parts;
        let step = step.unwrap_or(1);
        if step == 0 || part > 2 {
            return None;
        }
        let slice = Node::Sub(left, Box::new(Node::Slice(start, end, step)));
        self.project(slice)
    }
}

/// `JMESPath`'s truth: `null`, `false` and anything empty are false.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Undefined | Value::Null => false,
        Value::Bool(value) => *value,
        Value::String(text) | Value::Safe(text) => !text.is_empty(),
        Value::Array(array) => !array.items.is_empty(),
        Value::Object(object) => !object.items.is_empty(),
        Value::Number(_) | Value::Date(_) => true,
    }
}

fn equals(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => {
            a.items.len() == b.items.len()
                && a.items.iter().zip(&b.items).all(|(a, b)| equals(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.items.len() == b.items.len()
                && a.items
                    .iter()
                    .all(|(key, a)| b.items.get(key).is_some_and(|b| equals(a, b)))
        }
        _ => match (a.as_str(), b.as_str()) {
            (Some(a), Some(b)) => a == b,
            _ => a.strict_equals(b),
        },
    }
}

fn array(items: Vec<Value>) -> Result<Value, Stop> {
    Value::array(items).map_err(Stop::Limit)
}

fn object(items: Object) -> Result<Value, Stop> {
    Value::object(items).map_err(Stop::Limit)
}

fn items(value: &Value) -> Result<&[Value], Stop> {
    match value {
        Value::Array(array) => Ok(&array.items),
        _ => Err(Stop::Invalid),
    }
}

fn text(value: &Value) -> Result<&str, Stop> {
    value.as_str().ok_or(Stop::Invalid)
}

fn number(value: &Value) -> Result<f64, Stop> {
    match value {
        Value::Number(number) => Ok(*number),
        _ => Err(Stop::Invalid),
    }
}

/// Python's slice, as `JMESPath` defines it.
fn slice(items: &[Value], start: Option<i64>, end: Option<i64>, step: i64) -> Vec<Value> {
    let length = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let (low, high) = if step < 0 {
        (-1, length - 1)
    } else {
        (0, length)
    };
    let clamp = |index: i64| {
        let index = if index < 0 {
            index.saturating_add(length)
        } else {
            index
        };
        index.clamp(low, high)
    };
    let mut index = start.map_or(if step < 0 { high } else { low }, clamp);
    let end = end.map_or(if step < 0 { low } else { high }, clamp);
    let mut taken = Vec::new();
    while (step > 0 && index < end) || (step < 0 && index > end) {
        let item = usize::try_from(index)
            .ok()
            .and_then(|index| items.get(index));
        taken.extend(item.cloned());
        index = index.saturating_add(step);
    }
    taken
}

struct Run {
    visits: usize,
}

impl Run {
    fn visit(&mut self, count: usize) -> Result<(), Stop> {
        self.visits = self.visits.saturating_add(count);
        if self.visits > MAX_VISITS {
            let error = Error::new("the JMESPath looks at too many values");
            return Err(Stop::Limit(error));
        }
        Ok(())
    }

    fn node(&mut self, node: &Node, value: &Value) -> Result<Value, Stop> {
        self.visit(1)?;
        Ok(match node {
            Node::Identity => value.clone(),
            Node::Field(name) => match value {
                Value::Object(object) => object.items.get(name.as_str()).cloned(),
                _ => None,
            }
            .unwrap_or(Value::Null),
            Node::Literal(literal) => literal.clone(),
            Node::Index(index) => index_of(value, *index),
            Node::Slice(start, end, step) => self.slice(value, (*start, *end, *step))?,
            Node::Sub(left, right) => match self.node(left, value)? {
                Value::Null => Value::Null,
                left => self.node(right, &left)?,
            },
            Node::Pipe(left, right) => {
                let left = self.node(left, value)?;
                self.node(right, &left)?
            }
            Node::Project(left, each) => match self.node(left, value)? {
                Value::Array(all) => self.project(&all.items, None, each)?,
                _ => Value::Null,
            },
            Node::ProjectValues(left, each) => match self.node(left, value)? {
                Value::Object(all) => {
                    let values: Vec<Value> = all.items.values().cloned().collect();
                    self.project(&values, None, each)?
                }
                _ => Value::Null,
            },
            Node::ProjectIf(left, condition, each) => match self.node(left, value)? {
                Value::Array(all) => self.project(&all.items, Some(condition), each)?,
                _ => Value::Null,
            },
            Node::Flatten(inner) => self.flatten(inner, value)?,
            Node::Or(left, right) => self.either(left, right, value, true)?,
            Node::And(left, right) => self.either(left, right, value, false)?,
            Node::Not(inner) => Value::Bool(!truthy(&self.node(inner, value)?)),
            Node::Compare(left, operator, right) => {
                let left = self.node(left, value)?;
                let right = self.node(right, value)?;
                compare(&left, operator, &right)
            }
            Node::List(_) | Node::Hash(_) if matches!(value, Value::Null) => Value::Null,
            Node::List(parts) => array(self.each_of(parts, value)?)?,
            Node::Hash(entries) => self.hash(entries, value)?,
            Node::Function(name, args) => self.function(name, args, value)?,
            Node::Reference(_) => return Err(Stop::Invalid),
        })
    }

    fn slice(
        &mut self,
        value: &Value,
        (start, end, step): (Option<i64>, Option<i64>, i64),
    ) -> Result<Value, Stop> {
        let Value::Array(all) = value else {
            return Ok(Value::Null);
        };
        self.visit(all.items.len())?;
        array(slice(&all.items, start, end, step))
    }

    /// The left side if its truth is `wanted`, as `||` asks for true and `&&` for false.
    fn either(
        &mut self,
        left: &Node,
        right: &Node,
        value: &Value,
        wanted: bool,
    ) -> Result<Value, Stop> {
        let left = self.node(left, value)?;
        if truthy(&left) == wanted {
            Ok(left)
        } else {
            self.node(right, value)
        }
    }

    fn hash(&mut self, entries: &[(String, Node)], value: &Value) -> Result<Value, Stop> {
        let mut hash = Object::new();
        for (key, part) in entries {
            hash.insert(key.as_str().into(), self.node(part, value)?);
        }
        object(hash)
    }

    fn each_of(&mut self, parts: &[Node], value: &Value) -> Result<Vec<Value>, Stop> {
        parts.iter().map(|part| self.node(part, value)).collect()
    }

    fn project(
        &mut self,
        all: &[Value],
        condition: Option<&Node>,
        each: &Node,
    ) -> Result<Value, Stop> {
        let mut found = Vec::new();
        for item in all {
            if let Some(condition) = condition
                && !truthy(&self.node(condition, item)?)
            {
                continue;
            }
            match self.node(each, item)? {
                Value::Null => {}
                value => found.push(value),
            }
        }
        array(found)
    }

    fn flatten(&mut self, inner: &Node, value: &Value) -> Result<Value, Stop> {
        let Value::Array(all) = self.node(inner, value)? else {
            return Ok(Value::Null);
        };
        let mut flat = Vec::new();
        for item in &all.items {
            match item {
                Value::Array(nested) => {
                    self.visit(nested.items.len())?;
                    flat.extend(nested.items.iter().cloned());
                }
                item => {
                    self.visit(1)?;
                    flat.push(item.clone());
                }
            }
        }
        array(flat)
    }

    /// Each item with what `&expression` gives for it.
    fn keyed(&mut self, list: &Value, by: &Node) -> Result<Vec<(Value, Value)>, Stop> {
        let Node::Reference(by) = by else {
            return Err(Stop::Invalid);
        };
        items(list)?
            .iter()
            .map(|item| Ok((self.node(by, item)?, item.clone())))
            .collect()
    }

    fn function(&mut self, name: &str, args: &[Node], value: &Value) -> Result<Value, Stop> {
        match (name, args) {
            ("map", [by, list]) => {
                let list = self.node(list, value)?;
                let keys = self.keyed(&list, by)?;
                array(keys.into_iter().map(|(key, _)| key).collect())
            }
            ("sort_by" | "max_by" | "min_by", [list, by]) => {
                let list = self.node(list, value)?;
                let keyed = self.keyed(&list, by)?;
                ordered_by(name, keyed)
            }
            _ => {
                let args = self.each_of(args, value)?;
                let weight: usize = args.iter().map(Value::weight).sum();
                self.visit(weight)?;
                call(name, &args)
            }
        }
    }
}

fn index_of(value: &Value, index: i64) -> Value {
    let Value::Array(array) = value else {
        return Value::Null;
    };
    let index = if index < 0 {
        usize::try_from(index.unsigned_abs())
            .ok()
            .and_then(|back| array.items.len().checked_sub(back))
    } else {
        usize::try_from(index).ok()
    };
    let item = index.and_then(|index| array.items.get(index));
    item.cloned().unwrap_or(Value::Null)
}

/// Only numbers have an order.
fn compare(left: &Value, operator: &str, right: &Value) -> Value {
    match operator {
        "==" => Value::Bool(equals(left, right)),
        "!=" => Value::Bool(!equals(left, right)),
        _ => match (left, right) {
            (Value::Number(left), Value::Number(right)) => Value::Bool(match operator {
                "<" => left < right,
                "<=" => left <= right,
                ">" => left > right,
                _ => left >= right,
            }),
            _ => Value::Null,
        },
    }
}

/// The order of two numbers or two strings; anything else has none.
fn order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
        _ => a.as_str().cmp(&b.as_str()),
    }
}

/// All numbers, or all strings.
fn sortable<'a>(mut values: impl Iterator<Item = &'a Value>) -> Result<(), Stop> {
    let Some(first) = values.next() else {
        return Ok(());
    };
    let kind = |value: &Value| match value {
        Value::Number(_) => Some(true),
        Value::String(_) | Value::Safe(_) => Some(false),
        _ => None,
    };
    let wanted = kind(first).ok_or(Stop::Invalid)?;
    if values.all(|value| kind(value) == Some(wanted)) {
        Ok(())
    } else {
        Err(Stop::Invalid)
    }
}

/// `sort_by`, `max_by` and `min_by`, of items with their keys.
fn ordered_by(name: &str, mut keyed: Vec<(Value, Value)>) -> Result<Value, Stop> {
    sortable(keyed.iter().map(|(key, _)| key))?;
    if name == "sort_by" {
        keyed.sort_by(|a, b| order(&a.0, &b.0));
        return array(keyed.into_iter().map(|(_, item)| item).collect());
    }
    Ok(extreme(keyed.into_iter(), name == "max_by"))
}

/// The first of the largest or smallest keys; `null` if there is none.
fn extreme(keyed: impl Iterator<Item = (Value, Value)>, largest: bool) -> Value {
    let better = if largest {
        Ordering::Greater
    } else {
        Ordering::Less
    };
    keyed
        .reduce(|best, next| {
            if order(&next.0, &best.0) == better {
                next
            } else {
                best
            }
        })
        .map_or(Value::Null, |(_, item)| item)
}

/// The functions whose arguments are plain values.
fn call(name: &str, args: &[Value]) -> Result<Value, Stop> {
    match args {
        [value] => one(name, value),
        [first, second] => two(name, first, second),
        _ => match name {
            "merge" => merge(args),
            "not_null" => Ok(not_null(args)),
            _ => Err(Stop::Invalid),
        },
    }
}

fn not_null(args: &[Value]) -> Value {
    let found = args.iter().find(|value| !matches!(value, Value::Null));
    found.cloned().unwrap_or(Value::Null)
}

fn merge(args: &[Value]) -> Result<Value, Stop> {
    let mut merged = Object::new();
    for value in args {
        let Value::Object(entries) = value else {
            return Err(Stop::Invalid);
        };
        for (key, value) in &entries.items {
            merged.insert(key.clone(), value.clone());
        }
    }
    object(merged)
}

fn two(name: &str, first: &Value, second: &Value) -> Result<Value, Stop> {
    Ok(match name {
        "contains" => Value::Bool(match first {
            Value::Array(all) => all.items.iter().any(|item| equals(item, second)),
            value => second
                .as_str()
                .is_some_and(|part| value.as_str().is_some_and(|all| all.contains(part))),
        }),
        "starts_with" => Value::Bool(text(first)?.starts_with(text(second)?)),
        "ends_with" => Value::Bool(text(first)?.ends_with(text(second)?)),
        "join" => join(text(first)?, items(second)?)?,
        "merge" | "not_null" => return call_many(name, &[first.clone(), second.clone()]),
        _ => return Err(Stop::Invalid),
    })
}

fn call_many(name: &str, args: &[Value]) -> Result<Value, Stop> {
    if name == "merge" {
        merge(args)
    } else {
        Ok(not_null(args))
    }
}

fn join(separator: &str, all: &[Value]) -> Result<Value, Stop> {
    let parts = all.iter().map(text).collect::<Result<Vec<_>, _>>()?;
    let length: usize = parts.iter().map(|part| part.len() + separator.len()).sum();
    if length > MAX_TEXT {
        return Err(Stop::Limit(Error::new("join() makes too long a text")));
    }
    Ok(Value::string(parts.join(separator)))
}

fn one(name: &str, value: &Value) -> Result<Value, Stop> {
    Ok(match name {
        "abs" => Value::Number(number(value)?.abs()),
        "ceil" => Value::Number(number(value)?.ceil()),
        "floor" => Value::Number(number(value)?.floor()),
        "avg" | "sum" => total(name, items(value)?)?,
        "length" => Value::count(match value {
            Value::String(text) | Value::Safe(text) => text.chars().count(),
            Value::Array(array) => array.items.len(),
            Value::Object(object) => object.items.len(),
            _ => return Err(Stop::Invalid),
        }),
        "keys" | "values" => entries(name, value)?,
        "max" | "min" => {
            let all = items(value)?;
            sortable(all.iter())?;
            let keyed = all.iter().map(|item| (item.clone(), item.clone()));
            extreme(keyed, name == "max")
        }
        "sort" => {
            let mut all = items(value)?.to_vec();
            sortable(all.iter())?;
            all.sort_by(order);
            array(all)?
        }
        "reverse" => match value {
            Value::Array(all) => array(all.items.iter().rev().cloned().collect())?,
            value => Value::string(text(value)?.chars().rev().collect::<String>()),
        },
        "to_array" => match value {
            Value::Array(_) => value.clone(),
            value => array(vec![value.clone()])?,
        },
        "to_number" => to_number(value),
        "to_string" => {
            if value.as_str().is_some() {
                value.clone()
            } else {
                let json = value.to_json(0, MAX_TEXT).map_err(Stop::Limit)?;
                Value::string(json.unwrap_or_default())
            }
        }
        "type" => Value::string(kind(value)),
        "not_null" => not_null(std::slice::from_ref(value)),
        "merge" => merge(std::slice::from_ref(value))?,
        _ => return Err(Stop::Invalid),
    })
}

fn total(name: &str, all: &[Value]) -> Result<Value, Stop> {
    let numbers = all.iter().map(number).collect::<Result<Vec<_>, _>>()?;
    let sum: f64 = numbers.iter().sum();
    Ok(match name {
        "sum" => Value::Number(sum),
        _ if numbers.is_empty() => Value::Null,
        _ => Value::Number(sum / Value::count(numbers.len()).to_number()),
    })
}

fn entries(name: &str, value: &Value) -> Result<Value, Stop> {
    let Value::Object(object) = value else {
        return Err(Stop::Invalid);
    };
    array(if name == "keys" {
        let keys = object.items.keys().cloned();
        keys.map(Value::String).collect()
    } else {
        object.items.values().cloned().collect()
    })
}

fn to_number(value: &Value) -> Value {
    match value {
        Value::Number(_) => value.clone(),
        value => value
            .as_str()
            .and_then(|text| serde_json::from_str::<f64>(text).ok())
            .map_or(Value::Null, Value::Number),
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Number(_) => "number",
        Value::String(_) | Value::Safe(_) => "string",
        Value::Bool(_) => "boolean",
        Value::Array(_) => "array",
        Value::Object(_) | Value::Date(_) => "object",
        Value::Null | Value::Undefined => "null",
    }
}
