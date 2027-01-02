//! Rendering a parsed Template for one request.

use std::iter;
use std::sync::Arc;
use std::time::Instant;

use indexmap::IndexMap;

use super::fake::{Fail, Rng};
use super::helpers::{self, Args, Block};
use super::lexer::Path;
use super::parser::{Call, Expression, Node, Template};
use super::value::{Object, Value, push};
use super::{Error, MAX_OUTPUT, MAX_STEPS, MAX_WORK, Scope, Templates, WORKER_SIZE, WORKER_TIME};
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
    /// Since when it holds its worker. `None` while it is off the worker, and for a Template
    /// without a loop, which stays there.
    on_worker: Option<Instant>,
    /// The items and characters that the Faker method being run was asked for.
    asked: usize,
    /// How often it has moved off its worker, so that a loop sees when something in it had to.
    moves: usize,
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

/// Writes what a tag gives.
fn print(value: &Value, escaped: bool, out: &mut String) -> Result<(), Error> {
    match value {
        Value::Undefined | Value::Null => Ok(()),
        Value::Safe(text) => push(out, text, MAX_OUTPUT),
        Value::Number(_) | Value::Bool(_) => value.write_text(out, MAX_OUTPUT),
        value if escaped => escape(&value.to_text(MAX_OUTPUT)?, out),
        value => value.write_text(out, MAX_OUTPUT),
    }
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
            on_worker: None,
            asked: 0,
            moves: 0,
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

    pub(super) fn template(&mut self, template: &Template) -> Result<String, Error> {
        // Only a loop can make a Template take long.
        self.on_worker = template.loops.then(Instant::now);
        self.program(&template.nodes)
    }

    /// Runs `body` for each of `items`, on the worker for as long as that is short.
    pub(super) fn each<T>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        mut body: impl FnMut(&mut Self, T) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut iteration = |render: &mut Self, item| {
            render.step()?;
            body(render, item)
        };
        let moves = self.moves;
        let mut items = items.into_iter();
        while let Some(item) = items.next() {
            let long = self
                .on_worker
                .is_some_and(|since| since.elapsed() > WORKER_TIME);
            // A loop or a Helper in here that had to move will have to again.
            if long || self.moves != moves {
                let mut rest = iter::once(item).chain(items);
                return self.off_worker(|render| rest.try_for_each(|item| iteration(render, item)));
            }
            iteration(self, item)?;
        }
        Ok(())
    }

    /// Runs `work`, which looks through all of `value`, off the worker if that is long.
    pub(super) fn through<T>(&mut self, value: &Value, work: impl FnOnce(&mut Self) -> T) -> T {
        let large = self.is_large(|mut room| value.fits(&mut room));
        self.off_worker_if(large, work)
    }

    /// Runs `work`, which makes `size` bytes, off the worker if that is long.
    pub(super) fn making<T>(&mut self, size: usize, work: impl FnOnce(&mut Self) -> T) -> T {
        let large = self.is_large(|room| size <= room);
        self.off_worker_if(large, work)
    }

    /// `JSON.stringify(value)`.
    pub(super) fn json(&mut self, value: &Value) -> Result<Option<String>, Error> {
        self.through(value, |_| value.to_json(0, MAX_OUTPUT))
    }

    /// Runs a Faker method. It starts over off the worker if it is asked for too much, which only
    /// the method itself can tell.
    pub(super) fn faking<T>(
        &mut self,
        method: impl Fn(&mut Self) -> Result<T, Fail>,
    ) -> Result<T, Fail> {
        let (rng, steps, work) = (self.rng.clone(), self.steps, self.work);
        self.asked = 0;
        let result = method(self);
        if result.is_ok() || !self.is_large(|room| self.asked <= room) {
            return result;
        }
        // The same random values as without the first try.
        self.rng = rng.or_else(|| self.rng.as_ref().map(Rng::restarted));
        (self.steps, self.work) = (steps, work);
        self.off_worker(method)
    }

    /// Counts what a Faker method is asked for; an error stops one that goes on off the worker.
    pub(super) fn ask(&mut self, amount: usize) -> Result<(), Error> {
        self.asked = self.asked.saturating_add(amount);
        if self.is_large(|room| self.asked <= room) {
            return Err(Error::new("too much for the worker"));
        }
        Ok(())
    }

    /// Whether something is too long for the worker, as it does not fit into the room given.
    fn is_large(&self, fits: impl FnOnce(usize) -> bool) -> bool {
        self.on_worker.is_some() && !fits(WORKER_SIZE)
    }

    fn off_worker_if<T>(&mut self, long: bool, work: impl FnOnce(&mut Self) -> T) -> T {
        if long {
            self.off_worker(work)
        } else {
            work(self)
        }
    }

    fn off_worker<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.on_worker = None;
        let result = crate::off_worker(|| work(self));
        self.on_worker = Some(Instant::now());
        self.moves += 1;
        result
    }

    fn program(&mut self, nodes: &[Node]) -> Result<String, Error> {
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
                self.through(&value, |_| print(&value, *escaped, out))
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
                let large = self.is_large(|room| value.weight() <= room);
                return self.off_worker_if(large, |render| {
                    helpers::block_helper_missing(render, value, block)
                });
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
        let large = self.is_large(|room| args.fit(room));
        let result = self
            .off_worker_if(large, |render| helper(render, args))
            .map_err(|error| error.at(call.line))?;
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

#[cfg(test)]
mod tests {
    use mockaw_core::Environment;
    use serde_json::json;
    use tokio::sync::watch;

    use super::*;
    use crate::template::{Seeds, Settings};

    /// What `source` gives, and how often it moves off its worker. The Data Bucket `long` holds one
    /// long text and `short` a few words.
    fn rendered(source: &str) -> (String, usize) {
        let long = json!({
            "uuid": "1f0a6a0e-8f9b-4a53-9a55-0d8f7a6c1b2e", "id": "long", "name": "long",
            "value": json!([["a".repeat(2 * WORKER_SIZE)]]).to_string(),
        });
        let short = json!({
            "uuid": "3f0a6a0e-8f9b-4a53-9a55-0d8f7a6c1b2e", "id": "short", "name": "short",
            "value": r#"[{ "name": "Ada" }, { "name": "Grace" }]"#,
        });
        let environment = json!({
            "uuid": "2f0a6a0e-8f9b-4a53-9a55-0d8f7a6c1b2e", "lastMigration": 33, "name": "test",
            "port": 3000, "routes": [], "rootChildren": [], "data": [long, short],
        });
        let environment = Environment::parse(&environment.to_string()).expect("environment");
        let settings = Settings {
            env_vars_prefix: String::new(),
            public_base_url: None,
            port: 3000,
            globals: Arc::default(),
            seeds: Arc::new(Seeds::new(Some(1))),
            processed: Arc::new(watch::channel(()).0),
        };
        let templates = Templates::new(&environment.environment, settings, None);
        let mut render = Render::new(&templates, Scope::default());
        let template = Template::parse(source).expect("a Template");
        let text = render.template(&template).expect("renders");
        (text, render.moves)
    }

    /// How often one call in a loop that runs once moves.
    fn moves(call: &str) -> usize {
        rendered(&format!("{{{{#repeat 1}}}}{{{{{call}}}}}{{{{/repeat}}}}")).1
    }

    #[test]
    fn nested_short_loops_that_add_up_move_once_for_each_level() {
        let short = "{{#repeat 5}}{{uuid}}{{/repeat}}";
        let (_, moves) = rendered(&format!("{{{{#repeat 5000}}}}{short}{{{{/repeat}}}}"));

        assert!((1..=2).contains(&moves), "{moves}");
    }

    #[test]
    fn a_helper_moves_for_a_value_that_is_large_deep_inside() {
        for call in [
            "join (dataRaw 'long')",
            "data 'long'",
            "dataRaw 'long' '$..*'",
            "filter (dataRaw 'long') 1",
        ] {
            assert!(moves(call) > 0, "{call}");
        }
    }

    #[test]
    fn a_helper_moves_when_it_is_asked_for_much() {
        for call in [
            "padStart 'x' 9000",
            "padEnd 'x' '9000'",
            "faker 'string.alpha' 9000",
            "faker 'string.alpha' '9000'",
            "faker 'string.alpha' length=9000",
            "faker 'string.alpha' length=(object min=9000 max=9001)",
            "faker 'lorem.words' (object min=9000 max=9001)",
            "faker 'internet.password' length=2000",
            "faker 'system.fileName' extensionCount=1000",
            "faker 'lorem.paragraphs' 1000",
            "faker 'helpers.fromRegExp' '[a-z]{9000}'",
            "faker 'helpers.fake' (concat 'a {' '{string.alpha(9000)}' '}')",
            "faker 'helpers.uniqueArray' (split (padEnd '' 2000 'a ')) 1",
            "faker 'helpers.uniqueArray' (padEnd '' 1000 'ab') 1",
        ] {
            let source = format!("{{{{#repeat 1}}}}{{{{len ({call})}}}}{{{{/repeat}}}}");
            let (length, moves) = rendered(&source);
            let length: usize = length.trim().parse().expect("a length");

            // `len` moves too if what it gets is large.
            assert!(moves > usize::from(length > WORKER_SIZE), "{call}");
        }
    }

    #[test]
    fn a_helper_that_does_little_stays() {
        for call in [
            "int 1 100000",
            "faker 'number.int' 100000",
            "faker 'number.int' min=1 max=100000",
            "faker 'finance.amount' min=1 max=100000",
            "faker 'string.alpha' 10",
            "len (padStart '7' 8)",
            "len (filter (dataRaw 'short') (object name='Ada'))",
        ] {
            // On a busy machine the worker can stand still for so long that the loop moves.
            assert!((0..20).any(|_| moves(call) == 0), "{call}");
        }
    }

    #[test]
    fn a_faker_method_that_moves_gives_the_same_values() {
        for before in ["", "{{uuid}}"] {
            let call = format!("{before}{{{{faker 'lorem.paragraphs' 1000}}}}{{{{uuid}}}}");

            let (on, _) = rendered(&call);
            let (off, moves) = rendered(&format!(
                "{{{{#repeat 1 comma=false}}}}{call}{{{{/repeat}}}}"
            ));

            assert!(moves > 0);
            assert!(on == off, "other values after {before:?}");
        }
    }

    #[test]
    fn a_template_without_a_loop_does_not_move() {
        for call in [
            "data 'long'",
            "padStart 'x' 9000",
            "faker 'string.alpha' 9000",
        ] {
            let source = format!("{{{{#if 1}}}}{{{{len ({call})}}}}{{{{/if}}}}");
            assert_eq!(rendered(&source).1, 0, "{call}");
        }
    }
}
