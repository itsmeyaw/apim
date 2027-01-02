//! Reading a method's arguments as JavaScript would.

use super::{Error, Fail, MAX_OUTPUT, Render, Value};

/// Items one call may be asked for.
const MAX_ITEMS: f64 = 1e6;

/// The arguments of one method.
pub(super) struct Input<'a>(pub(super) &'a [Value]);

impl Input<'_> {
    pub(super) fn get(&self, index: usize) -> Value {
        self.0.get(index).cloned().unwrap_or_default()
    }

    /// The property `key` of an options object given first.
    pub(super) fn option(&self, key: &str) -> Value {
        match self.0.first() {
            Some(options @ Value::Object(_)) => options.get(key),
            _ => Value::Undefined,
        }
    }

    /// The first argument, or its property `key` if it is an options object: `N|{key: N}`.
    pub(super) fn value_or_option(&self, key: &str) -> Value {
        match self.0.first() {
            Some(Value::Object(_)) => self.option(key),
            _ => self.get(0),
        }
    }

    pub(super) fn number(&self, key: &str, default: f64) -> f64 {
        number_or(&self.option(key), default)
    }

    pub(super) fn flag(&self, key: &str, default: bool) -> bool {
        match self.option(key) {
            Value::Undefined => default,
            value => value.truthy(),
        }
    }

    pub(super) fn text(&self, key: &str) -> Result<Option<String>, Fail> {
        text(&self.option(key))
    }

    /// The options object given first, whose `min` and `max` bound a number.
    pub(super) fn bounds(&self, default: (f64, f64)) -> (f64, f64) {
        (self.number("min", default.0), self.number("max", default.1))
    }
}

pub(super) fn number_or(value: &Value, default: f64) -> f64 {
    match value {
        Value::Undefined => default,
        value => value.to_number(),
    }
}

/// The value as `String(value)`, if there is one.
pub(super) fn text(value: &Value) -> Result<Option<String>, Fail> {
    match value {
        Value::Undefined => Ok(None),
        value => Ok(Some(value.to_text(MAX_OUTPUT)?)),
    }
}

/// `count` items, which the Template is charged for; too many is a fault.
pub(super) fn bounded(render: &mut Render<'_>, count: f64) -> Result<usize, Fail> {
    if count > MAX_ITEMS {
        return Err(Fail::Template(Error::new(
            "faker is asked for more than 1000000 items",
        )));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "at most MAX_ITEMS, and a negative or NaN count is 0"
    )]
    let count = count.max(0.0).ceil() as usize;
    render.charge(count.saturating_mul(8))?;
    render.ask(count)?;
    Ok(count)
}

/// A count given as a number or as `{min, max}`, else between the defaults.
pub(super) fn count(
    render: &mut Render<'_>,
    value: &Value,
    default: (f64, f64),
) -> Result<usize, Fail> {
    let wanted = match value {
        Value::Undefined => super::number::integer(render, default, 1.0)?,
        range @ Value::Object(_) => {
            let low = number_or(&range.get("min"), 0.0);
            let high = number_or(&range.get("max"), low);
            super::number::integer(render, (low, high), 1.0)?
        }
        value => value.to_number(),
    };
    bounded(render, wanted)
}
