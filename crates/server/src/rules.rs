//! Which of a Route's Responses answers a request: its response mode and Rules.
//!
//! Ported from Mockoon's `response-rules-interpreter.ts`, MIT licence, see
//! `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mockaw_core::{
    LogicalOperator, ResponseMode, Route, RouteResponse, Rule, RuleOperator, RuleTarget,
};

use crate::json_path;
use crate::json_schema;
use crate::regexp::{Expression, GAVE_UP, Searches, compile};
use crate::request::dedup_slashes;
use crate::request_data::RequestData;
use crate::template::value::Value;
use crate::template::{Scope, Templates, object_path};

/// The longest text a value is compared as.
const MAX_TEXT: usize = 256 * 1024 * 1024;

/// Why a Route cannot choose.
#[derive(Debug)]
pub(crate) enum Problem {
    /// Mockoon answers 500.
    Failed(String),
    /// A Rule could not be checked. It is reported and not fulfilled, inverted or not.
    Unknown(&'static str),
}

/// What Rules look at.
pub(crate) struct Looked<'a> {
    pub(crate) templates: &'a Templates,
    pub(crate) request: &'a RequestData,
    /// Told of each Rule that could not be checked.
    pub(crate) report: &'a dyn Fn(&str),
}

/// How many requests each Route has answered. Kept over changes of the Environment.
#[derive(Default)]
pub(crate) struct Counters(Mutex<HashMap<String, Arc<AtomicU64>>>);

impl Counters {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<AtomicU64>>> {
        // Nothing here can leave the map half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn of(&self, route: &str) -> Arc<AtomicU64> {
        Arc::clone(self.lock().entry(route.to_owned()).or_default())
    }

    /// Every Route made from now on starts again.
    pub(crate) fn clear(&self) {
        self.lock().clear();
    }
}

/// The choosing state of one Route.
pub(crate) struct Selector {
    /// The expression of each Rule of each Response that is the same for every request.
    regexes: Vec<Vec<Option<Expression>>>,
    /// Requests this Route has answered.
    answered: Arc<AtomicU64>,
}

fn flags(operator: RuleOperator) -> Option<&'static str> {
    match operator {
        RuleOperator::Regex => Some(""),
        RuleOperator::RegexCaseInsensitive => Some("i"),
        _ => None,
    }
}

/// An expression that is not a Template, compiled once. An invalid one fails at each request.
fn precompiled(rule: &Rule) -> Option<Expression> {
    let flags = flags(rule.operator).filter(|_| !rule.value.contains("{{"))?;
    compile(&rule.value, flags).ok()
}

impl Selector {
    pub(crate) fn new(route: &Route, answered: Arc<AtomicU64>) -> Self {
        let regexes = route
            .responses
            .iter()
            .map(|response| response.rules.iter().map(precompiled).collect())
            .collect();
        Self { regexes, answered }
    }

    /// The index of the Response for this request. `None` when a `FALLBACK` Route has none, so
    /// that the request goes on. `route` is the one given to [`Selector::new`].
    pub(crate) fn choose(
        &self,
        route: &Route,
        looked: &Looked<'_>,
    ) -> Result<Option<usize>, String> {
        if route.response_mode != Some(ResponseMode::Fallback) {
            let number = self.answered.fetch_add(1, Ordering::Relaxed) + 1;
            return self.select(route, looked, number);
        }
        // Only a request that is answered takes a number.
        let numbered = route
            .responses
            .iter()
            .flat_map(|response| &response.rules)
            .any(|rule| rule.target == RuleTarget::RequestNumber);
        loop {
            let before = self.answered.load(Ordering::Relaxed);
            let Some(chosen) = self.select(route, looked, before + 1)? else {
                return Ok(None);
            };
            if !numbered {
                self.answered.fetch_add(1, Ordering::Relaxed);
                return Ok(Some(chosen));
            }
            let taken = self.answered.compare_exchange(
                before,
                before + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
            // Another request took the number: its Rules are checked again with the next.
            if taken.is_ok() {
                return Ok(Some(chosen));
            }
        }
    }

    /// [`Selector::choose`] for a caller that counts the requests itself. A number is taken by
    /// each request that gets a Response.
    pub(crate) fn select(
        &self,
        route: &Route,
        looked: &Looked<'_>,
        number: u64,
    ) -> Result<Option<usize>, String> {
        let responses = &route.responses;
        let default = responses.iter().position(|r| r.is_default).unwrap_or(0);
        // `Routes::new` leaves out Routes without Responses.
        let count = responses.len().max(1);
        Ok(Some(match route.response_mode {
            Some(ResponseMode::Random) => looked.templates.random_below(count),
            Some(ResponseMode::Sequential) => {
                let turn = (number - 1) % u64::try_from(count).unwrap_or(u64::MAX);
                usize::try_from(turn).unwrap_or(default)
            }
            Some(ResponseMode::DisableRules) => default,
            mode @ (Some(ResponseMode::Fallback) | None) => {
                for (index, (response, regexes)) in responses.iter().zip(&self.regexes).enumerate()
                {
                    if !response.rules.is_empty() && passes(response, regexes, looked, number)? {
                        return Ok(Some(index));
                    }
                }
                if mode.is_some() {
                    return Ok(None);
                }
                default
            }
        }))
    }
}

/// Whether the Rules of a Response are fulfilled: all of them, or any.
fn passes(
    response: &RouteResponse,
    regexes: &[Option<Expression>],
    looked: &Looked<'_>,
    number: u64,
) -> Result<bool, String> {
    let all = response.rules_operator == LogicalOperator::And;
    for (rule, regex) in response.rules.iter().zip(regexes) {
        let fulfilled = match check(rule, regex.as_ref(), looked, number) {
            Ok(holds) => holds != rule.invert,
            Err(Problem::Unknown(why)) => {
                (looked.report)(why);
                false
            }
            Err(Problem::Failed(message)) => return Err(message),
        };
        if fulfilled != all {
            return Ok(fulfilled);
        }
    }
    Ok(all)
}

/// Mockoon's `templateParse`: the text as it is when its Template fails.
fn parsed<'a>(looked: &Looked<'_>, text: &'a str) -> Cow<'a, str> {
    let scope = Scope {
        request: Some(looked.request),
        response: false,
    };
    let rendered = looked.templates.render(text, scope).text;
    rendered.unwrap_or(Cow::Borrowed(text))
}

/// Whether the Rule holds, before it is inverted.
fn check(
    rule: &Rule,
    regex: Option<&Expression>,
    looked: &Looked<'_>,
    number: u64,
) -> Result<bool, Problem> {
    let modifier = parsed(looked, &rule.modifier);
    if rule.target == RuleTarget::Cookie && modifier.is_empty() {
        return Ok(false);
    }
    let target = target(rule, &modifier, looked, number)?;
    Ok(match rule.operator {
        RuleOperator::Null => match &target {
            Value::Undefined | Value::Null => true,
            value => value.as_str() == Some(""),
        },
        RuleOperator::EmptyArray => {
            matches!(&target, Value::Array(array) if array.items.is_empty())
        }
        _ if matches!(target, Value::Undefined) => false,
        _ => {
            let target = match target {
                Value::Null => Value::string(""),
                target => target,
            };
            compare(rule, regex, &target, looked)?
        }
    })
}

fn text(value: &Value) -> Result<Cow<'_, str>, Problem> {
    match value.as_str() {
        Some(text) => Ok(Cow::Borrowed(text)),
        None => value
            .to_text(MAX_TEXT)
            .map(Cow::Owned)
            .map_err(|_too_large| Problem::Unknown("the value is too large to compare")),
    }
}

/// Whether `test` holds for one of the items of an array.
fn any_text(items: &[Value], mut test: impl FnMut(&str) -> bool) -> Result<bool, Problem> {
    for item in items {
        if test(&text(item)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The operators that need a value.
fn compare(
    rule: &Rule,
    regex: Option<&Expression>,
    target: &Value,
    looked: &Looked<'_>,
) -> Result<bool, Problem> {
    let value = parsed(looked, &rule.value);
    let equals = |one: &str| one == value;
    if rule.operator == RuleOperator::ValidJsonSchema {
        return valid(rule, target, looked);
    }
    if rule.operator == RuleOperator::ArrayIncludes && !rule.modifier.is_empty() {
        return match target {
            Value::Array(array) => any_text(&array.items, equals),
            _ => Ok(false),
        };
    }
    let Some(flags) = flags(rule.operator) else {
        return match target {
            Value::Array(array) => any_text(&array.items, equals),
            target => Ok(equals(&text(target)?)),
        };
    };
    let made;
    let regex = if let Some(regex) = regex {
        regex
    } else {
        made = compile(&value, flags).map_err(Problem::Failed)?;
        &made
    };
    let mut searches = Searches::default();
    let mut test = |one: &str| searches.test(regex, one);
    let found = match target {
        Value::Array(array) => any_text(&array.items, test)?,
        target => test(&text(target)?),
    };
    if !found && searches.gave_up() {
        return Err(Problem::Unknown(GAVE_UP));
    }
    Ok(found)
}

/// The value of a Data Bucket, or part of it, is the schema.
fn valid(rule: &Rule, target: &Value, looked: &Looked<'_>) -> Result<bool, Problem> {
    let buckets = looked.templates.bucket_values(&rule.value, looked.request);
    let schema = object_path(&buckets, &rule.value);
    if !schema.truthy() {
        return Ok(false);
    }
    let mut searches = Searches::default();
    json_schema::valid(&schema, target, &mut searches)
        .ok_or(Problem::Unknown("checking the JSON Schema takes too long"))
}

/// The body as parsed by its Content-Type, or else as text.
fn body(request: &RequestData) -> Value {
    match request.body() {
        Value::Undefined => Value::String(request.text()),
        parsed => parsed.clone(),
    }
}

/// What the Rule looks at.
fn target(rule: &Rule, modifier: &str, looked: &Looked<'_>, number: u64) -> Result<Value, Problem> {
    let request = looked.request;
    let named = |data: Value| lookup(data, modifier);
    Ok(match rule.target {
        RuleTarget::RequestNumber => Value::count(usize::try_from(number).unwrap_or(usize::MAX)),
        RuleTarget::Cookie => request.cookies().get(modifier),
        // Mockoon also compares with the pattern its own catch-all route has.
        RuleTarget::Path => {
            let uri = &request.head.uri;
            let mut url = dedup_slashes(uri.path()).into_owned();
            if let Some(query) = uri.query() {
                url = format!("{url}?{query}");
            }
            let pattern = request.socket_path().unwrap_or("/{*splat}");
            Value::shallow_array(vec![Value::string(url), Value::string(pattern)])
        }
        RuleTarget::Method => Value::string(request.method().to_ascii_lowercase()),
        RuleTarget::Header if modifier.is_empty() => Value::string(""),
        RuleTarget::Header => request.header_value(modifier),
        RuleTarget::Templating => Value::string(modifier),
        // A WebSocket message is compared as it is, whatever the operator.
        RuleTarget::Body if modifier.is_empty() && request.is_message() => {
            Value::String(request.text())
        }
        RuleTarget::Body if modifier.is_empty() => match rule.operator {
            RuleOperator::Equals | RuleOperator::Regex | RuleOperator::RegexCaseInsensitive => {
                Value::String(request.text())
            }
            _ => body(request),
        },
        RuleTarget::Query if modifier.is_empty() => request.query().clone(),
        // Only the whole body and query can be looked at without a name.
        RuleTarget::Params | RuleTarget::GlobalVar | RuleTarget::DataBucket
            if modifier.is_empty() =>
        {
            Value::Undefined
        }
        RuleTarget::Body => named(body(request))?,
        RuleTarget::Query => named(request.query().clone())?,
        RuleTarget::Params => named(request.params().clone())?,
        RuleTarget::GlobalVar => named(looked.templates.globals.all())?,
        RuleTarget::DataBucket => named(looked.templates.bucket_values(modifier, request))?,
    })
}

/// Mockoon's `getValueFromPath`: a `JSONPath` or a dotted path into an object; anything else is
/// taken as it is.
fn lookup(data: Value, path: &str) -> Result<Value, Problem> {
    if !data.is_object_type() {
        return Ok(data);
    }
    if !path.starts_with('$') {
        return Ok(object_path(&data, path));
    }
    json_path::query(&data, path, &mut 0)
        .map(Option::unwrap_or_default)
        .map_err(|_given_up| Problem::Unknown("the JSONPath takes too long"))
}
