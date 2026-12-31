//! Helpers for dates, formatted with date-fns' tokens in the system's time zone.

use super::number::integer;
use super::{Args, Helper};
use crate::date::{self, Shift};
use crate::template::Error;
use crate::template::render::Render;
use crate::template::value::Value;

const DEFAULT_FORMAT: &str = "yyyy-MM-dd'T'HH:mm:ss.SSSxxx";

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "now" => |_, args| format(date::now(), args.values.first(), DEFAULT_FORMAT),
        "date" => |render, args| date_between(render, &args),
        "time" => |render, args| time_between(render, &args),
        "dateFormat" => |_, args| date_format(&args),
        "isValidDate" => |_, args| Ok(Value::Bool(is_valid(&args))),
        "dateTimeShift" => |_, args| date_time_shift(&args),
        _ => return None,
    })
}

/// `new Date(value)`.
fn time_of(value: &Value) -> f64 {
    match value {
        Value::String(text) | Value::Safe(text) => date::parse(text),
        value => date::clip(value.to_number()),
    }
}

/// Formats with `pattern` if it is a string, else with `default`.
fn format(time: f64, pattern: Option<&Value>, default: &str) -> Result<Value, Error> {
    let pattern = match pattern {
        Some(Value::String(pattern)) if !pattern.is_empty() => pattern,
        _ => default,
    };
    date::format(time, pattern)
        .map(Value::string)
        .map_err(Error::new)
}

/// A random time from `from` to `to`.
fn random_time(render: &mut Render<'_>, from: f64, to: f64) -> Result<f64, Error> {
    if from.is_nan() || to.is_nan() {
        return Err(Error::new("invalid date"));
    }
    if to < from {
        return Err(Error::new("Max should be greater than min"));
    }
    Ok((from + render.rng().f64() * (to - from)).floor())
}

fn date_between(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (Value::String(from), Value::String(to)) = (args.plain(0), args.plain(1)) else {
        return Ok(Value::string(""));
    };
    let time = random_time(render, date::parse(&from), date::parse(&to))?;
    match args.values.as_slice() {
        [_, _, Value::String(pattern)] => date::format(time, pattern)
            .map(Value::string)
            .map_err(Error::new),
        _ => Ok(Value::string(date::to_js_string(time))),
    }
}

fn time_between(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (from, to, pattern) = match args.values.as_slice() {
        [Value::String(from), Value::String(to), rest @ ..] => {
            let pattern = match rest {
                [pattern] => Some(pattern),
                _ => None,
            };
            (&**from, &**to, pattern)
        }
        _ => ("00:00:00", "23:59:00", None),
    };
    let on_the_first_day = |time: &str| date::parse(&format!("1970-01-01T{time}"));
    let time = random_time(render, on_the_first_day(from), on_the_first_day(to))?;
    format(time, pattern, "HH:mm")
}

fn date_format(args: &Args<'_>) -> Result<Value, Error> {
    let date = args.plain(0);
    match args.plain(1) {
        Value::String(pattern) if matches!(date, Value::String(_) | Value::Date(_)) => {
            date::format(time_of(&date), &pattern)
                .map(Value::string)
                .map_err(Error::new)
        }
        _ => Ok(Value::string("")),
    }
}

fn is_valid(args: &Args<'_>) -> bool {
    args.count() > 0 && !time_of(&args.plain(0)).is_nan()
}

fn date_time_shift(args: &Args<'_>) -> Result<Value, Error> {
    let time = match args.hash.get("date") {
        None | Some(Value::Undefined) => date::now(),
        Some(value) => time_of(value),
    };
    let amount = |name: &str| {
        let number = match args.hash.get(name) {
            Some(value) => value.to_text(64).map_or(f64::NAN, |text| integer(&text)),
            None => f64::NAN,
        };
        if number.is_nan() { 0.0 } else { number }
    };
    let shift = Shift {
        years: amount("years"),
        months: amount("months"),
        days: amount("days"),
        hours: amount("hours"),
        minutes: amount("minutes"),
        seconds: amount("seconds"),
    };
    let time = date::shift(time, &shift);
    let pattern = args.hash.get("format").cloned().map(Value::unsafed);
    format(time, pattern.as_ref(), DEFAULT_FORMAT)
}
