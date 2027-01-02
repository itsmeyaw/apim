//! Rendering a parsed Template for one request.

use std::sync::Arc;

use indexmap::IndexMap;

use super::fake::Rng;
use super::helpers::{self, Args, Block};
use super::lexer::Path;
use super::parser::{Call, Expression, Node};
use super::value::{Object, Value, push};
use super::{Error, MAX_OUTPUT, MAX_STEPS, MAX_WORK, Scope, Templates};
use crate::request_data::RequestData;

/// The `@` variables: `@index`, and those `setVar` makes.
struct Frame {
    vars: Object,
    /// The frame `@../` reads.
    parent: Option<usize>,
}

pub(super) struct Render<'a> {
    pub(super) templates: &'a Templates,
    pub(super) request: Option<&'a RequestData>,
    pub(super) response: bool,
    pub(super) status: Option<u16>,
    /// Taken at the first random value, so that other renderings do not use up the seed.
    rng: Option<Rng>,
    /// Data Buckets before this one can be read.
    pub(super) visible_buckets: usize,
    /// Data Buckets being parsed inside each other.
    pub(super) bucket_depth: usize,
    frames: Vec<Frame>,
    /// What `this` and `../` refer to.
    contexts: Vec<Value>,
    block_params: Vec<(Arc<str>, Value)>,
    steps: usize,
    work: usize,
}

/// Whether Handlebars would see the same context, and so add no `../` level.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => Arc::ptr_eq(a, b),
        (Value::Object(a), Value::Object(b)) => Arc::ptr_eq(a, b),
        (Value::Number(a), Value::Number(b)) => a.total_cmp(b).is_eq(),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        _ => a.as_str().is_some() && a.as_str() == b.as_str(),
    }
}

fn escape(text: &str, out: &mut String) -> Result<(), Error> {
    let mut rest = text;
    while let Some(index) = rest.find(['&', '<', '>', '"', '\'', '`', '=']) {
        let (plain, special) = rest.split_at(index);
        push(out, plain, MAX_OUTPUT)?;
        let entity = match special.as_bytes().first() {
            Some(b'&') => "&amp;",
            Some(b'<') => "&lt;",
            Some(b'>') => "&gt;",
            Some(b'"') => "&quot;",
            Some(b'\'') => "&#x27;",
            Some(b'`') => "&#x60;",
            _ => "&#x3D;",
        };
        push(out, entity, MAX_OUTPUT)?;
        // Each is one byte.
        rest = &special[1..];
    }
    push(out, rest, MAX_OUTPUT)
}

impl<'a> Render<'a> {
    pub(super) fn new(templates: &'a Templates, scope: Scope<'a>) -> Self {
        Self {
            templates,
            request: scope.request,
            response: scope.response,
            status: None,
            rng: None,
            visible_buckets: usize::MAX,
            bucket_depth: 0,
            frames: vec![Frame {
                vars: IndexMap::new(),
                parent: None,
            }],
            contexts: vec![Value::shallow_object(Object::new())],
            block_params: Vec::new(),
            steps: 0,
            work: 0,
        }
    }

    pub(super) fn rng(&mut self) -> &mut Rng {
        let seeds = &self.templates.seeds;
        self.rng.get_or_insert_with(|| seeds.next_rng())
    }

    pub(super) fn step(&mut self) -> Result<(), Error> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(Error::new(format!(
                "the Template takes more than {MAX_STEPS} steps"
            )));
        }
        Ok(())
    }

    /// Counts bytes and elements made or looked through.
    pub(super) fn charge(&mut self, amount: usize) -> Result<(), Error> {
        self.work = self.work.saturating_add(amount);
        if self.work > MAX_WORK {
            return Err(Error::new("the Template works through too much data"));
        }
        Ok(())
    }

    pub(super) fn program(&mut self, nodes: &[Node]) -> Result<String, Error> {
        let mut out = String::new();
        for node in nodes {
            self.step()?;
            let before = out.len();
            self.node(node, &mut out)?;
            self.charge(out.len() - before)?;
        }
        Ok(out)
    }

    fn node(&mut self, node: &Node, out: &mut String) -> Result<(), Error> {
        match node {
            Node::Text(text) => push(out, text, MAX_OUTPUT),
            Node::Mustache { call, escaped } => {
                let value = self.mustache(call)?;
                match value {
                    Value::Undefined | Value::Null => Ok(()),
                    Value::Safe(text) => push(out, &text, MAX_OUTPUT),
                    Value::Number(_) | Value::Bool(_) => value.write_text(out, MAX_OUTPUT),
                    value if *escaped => escape(&value.to_text(MAX_OUTPUT)?, out),
                    value => value.write_text(out, MAX_OUTPUT),
                }
            }
            Node::Block {
                call,
                params,
                program,
                inverse,
            } => {
                let block = Block {
                    program,
                    inverse,
                    params,
                };
                // What a block Helper returns is not escaped.
                match self.block(call, block)? {
                    Value::Undefined | Value::Null => Ok(()),
                    value => value.write_text(out, MAX_OUTPUT),
                }
            }
        }
    }

    fn mustache(&mut self, call: &Call) -> Result<Value, Error> {
        if call.args.is_empty() && call.hash.is_empty() {
            if let Some(value) = self.block_param(&call.path) {
                return Ok(value);
            }
            let is_helper = call
                .helper_name()
                .is_some_and(|name| helpers::find(self, name).is_some());
            if !is_helper {
                // A missing value is empty, as Mockoon's `helperMissing` makes it.
                return Ok(self.path(&call.path));
            }
        }
        self.invoke(call, None)
    }

    fn block(&mut self, call: &Call, block: Block<'_>) -> Result<Value, Error> {
        if call.args.is_empty() && call.hash.is_empty() {
            let param = self.block_param(&call.path);
            let helper = call
                .helper_name()
                .and_then(|name| helpers::find(self, name));
            if param.is_some() || helper.is_none() {
                // Mockoon's `helperMissing` gives a lone name without a value an empty string,
                // which is enough for the block to render.
                let path = &call.path;
                let lone = path.parts.len() == 1 && !path.scoped && path.up == 0;
                let value = param.unwrap_or_else(|| match self.path(path) {
                    Value::Undefined | Value::Null if lone => Value::string(""),
                    value => value,
                });
                return helpers::block_helper_missing(self, value, block);
            }
        }
        self.invoke(call, Some(block))
    }

    /// Calls the Helper `call` names; a name that is none gives an empty string.
    fn invoke(&mut self, call: &Call, block: Option<Block<'_>>) -> Result<Value, Error> {
        self.step()?;
        let mut values = Vec::with_capacity(call.args.len());
        for arg in &call.args {
            values.push(self.value(arg)?);
        }
        let mut hash = Object::with_capacity(call.hash.len());
        for (key, value) in &call.hash {
            let value = self.value(value)?;
            hash.insert(Arc::clone(key), value);
        }
        let found = call
            .helper_name()
            .and_then(|name| Some((name, helpers::find(self, name)?)));
        let Some((name, helper)) = found else {
            return Ok(Value::string(""));
        };
        let looked_at = values.iter().map(Value::weight).sum();
        self.charge(looked_at)
            .map_err(|error| error.at(call.line))?;
        let args = Args {
            name,
            values,
            hash,
            block,
        };
        let result = helper(self, args).map_err(|error| error.at(call.line))?;
        self.charge(result.weight())
            .map_err(|error| error.at(call.line))?;
        Ok(result)
    }

    fn value(&mut self, expression: &Expression) -> Result<Value, Error> {
        match expression {
            Expression::Literal(value) => Ok(value.clone()),
            Expression::Path(path) => Ok(self.block_param(path).unwrap_or_else(|| self.path(path))),
            Expression::Call(call) => self.invoke(call, None),
        }
    }

    /// The value of a path that starts with a block parameter.
    fn block_param(&self, path: &Path) -> Option<Value> {
        if path.scoped || path.data || self.block_params.is_empty() {
            return None;
        }
        let (first, rest) = path.parts.split_first()?;
        let (_, value) = self
            .block_params
            .iter()
            .rfind(|(name, _)| **name == **first)?;
        Some(follow(value.clone(), rest))
    }

    fn path(&self, path: &Path) -> Value {
        if !path.data {
            let level = self.contexts.len().checked_sub(path.up + 1);
            let context = level.and_then(|level| self.contexts.get(level));
            return context.map_or(Value::Undefined, |context| {
                follow(context.clone(), &path.parts)
            });
        }
        let mut frame = self.frames.len().checked_sub(1);
        for _ in 0..path.up {
            frame = frame.and_then(|frame| self.frames.get(frame)?.parent);
        }
        let Some((first, rest)) = path.parts.split_first() else {
            return Value::Undefined;
        };
        let value = if &**first == "root" {
            self.contexts.first().cloned()
        } else {
            frame.and_then(|frame| self.frames.get(frame)?.vars.get(&**first).cloned())
        };
        follow(value.unwrap_or_default(), rest)
    }

    pub(super) fn context(&self) -> Value {
        self.contexts.last().cloned().unwrap_or(Value::Undefined)
    }

    pub(super) fn var(&self, name: &str) -> Value {
        let value = self.frames.last().and_then(|frame| frame.vars.get(name));
        value.cloned().unwrap_or(Value::Undefined)
    }

    pub(super) fn set_var(&mut self, name: &str, value: Value) {
        if let Some(frame) = self.frames.last_mut() {
            frame.vars.insert(name.into(), value);
        }
    }

    pub(super) fn remove_var(&mut self, name: &str) {
        if let Some(frame) = self.frames.last_mut() {
            frame.vars.shift_remove(name);
        }
    }

    /// Runs `body` with a copy of the `@` variables, which `each` and `repeat` make.
    /// `keeps_parent` is `repeat`, whose copy has no new `@../` level.
    pub(super) fn in_frame<T>(
        &mut self,
        keeps_parent: bool,
        body: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let current = self.frames.len().saturating_sub(1);
        let (vars, parent) = self
            .frames
            .last()
            .map_or_else(Default::default, |frame| (frame.vars.clone(), frame.parent));
        self.charge(vars.len())?;
        let parent = if keeps_parent { parent } else { Some(current) };
        self.frames.push(Frame { vars, parent });
        let result = body(self);
        self.frames.pop();
        result
    }

    /// Renders `nodes` with `context` as `this`.
    pub(super) fn run(
        &mut self,
        nodes: &[Node],
        context: Value,
        params: &[(&Arc<str>, Value)],
    ) -> Result<String, Error> {
        let entered = !same(&context, &self.context());
        if entered {
            self.contexts.push(context);
        }
        let outer = self.block_params.len();
        let params = params
            .iter()
            .map(|(name, value)| (Arc::clone(name), value.clone()));
        self.block_params.extend(params);
        let result = self.program(nodes);
        self.block_params.truncate(outer);
        if entered {
            self.contexts.pop();
        }
        result
    }
}

/// `value.a.b`, undefined where something is missing.
fn follow(value: Value, parts: &[Box<str>]) -> Value {
    parts.iter().fold(value, |value, part| value.get(part))
}
