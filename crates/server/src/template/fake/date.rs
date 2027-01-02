//! `date.*`. A date is printed as JavaScript prints a `Date`, and is ISO 8601 in JSON.

use super::input::{self, Input};
use super::{Fail, Generator, Output, Render, Value, number, words};
use crate::date;
pub(super) use crate::date::utc;

pub(super) const DAY: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const YEAR: f64 = 365.0 * DAY;

pub(super) fn find(method: &str) -> Option<Generator> {
    Some(match method {
        "anytime" => |render, input| {
            let now = reference(input)?;
            one(render, now - YEAR, now + YEAR)
        },
        "past" => |render, input| {
            let span = span(input, "years", YEAR)?;
            let now = reference(input)?;
            one(render, now - span, now - 1000.0)
        },
        "future" => |render, input| {
            let span = span(input, "years", YEAR)?;
            let now = reference(input)?;
            one(render, now + 1000.0, now + span)
        },
        "recent" => |render, input| {
            let span = span(input, "days", DAY)?;
            let now = reference(input)?;
            one(render, now - span, now - 1000.0)
        },
        "soon" => |render, input| {
            let span = span(input, "days", DAY)?;
            let now = reference(input)?;
            one(render, now + 1000.0, now + span)
        },
        "between" => |render, input| {
            let (from, to) = limits(input)?;
            one(render, from, to)
        },
        "betweens" => betweens,
        "birthdate" => birthdate,
        "month" => |render, input| named(render, input, "date.month"),
        "weekday" => |render, input| named(render, input, "date.weekday"),
        _ => return None,
    })
}

/// `new Date(value)`, a `FakerError` if that is none.
fn time(value: &Value) -> Result<f64, Fail> {
    let time = match value {
        Value::String(text) | Value::Safe(text) => date::parse(text),
        value => date::clip(value.to_number()),
    };
    if time.is_nan() {
        return Err(Fail::Faker);
    }
    Ok(time)
}

/// The `refDate` option, or else now.
pub(super) fn reference(input: &Input<'_>) -> Result<f64, Fail> {
    match input.option("refDate") {
        Value::Undefined => Ok(date::now()),
        value => time(&value),
    }
}

/// The `years` or `days` option in milliseconds, 1 of them if not given.
fn span(input: &Input<'_>, key: &str, unit: f64) -> Result<f64, Fail> {
    let count = input.number(key, 1.0);
    if count.is_nan() || count <= 0.0 {
        return Err(Fail::Faker);
    }
    Ok(count * unit)
}

/// A random time from `from` to `to`, in milliseconds.
pub(super) fn random(render: &mut Render<'_>, from: f64, to: f64) -> Result<f64, Fail> {
    let time = date::clip(number::integer(render, (from, to), 1.0)?);
    if time.is_nan() {
        return Err(Fail::Faker);
    }
    Ok(time)
}

fn one(render: &mut Render<'_>, from: f64, to: f64) -> Output {
    random(render, from, to).map(Value::Date)
}

/// The required `from` and `to` options.
fn limits(input: &Input<'_>) -> Result<(f64, f64), Fail> {
    let (from, to) = (input.option("from"), input.option("to"));
    if matches!(from, Value::Undefined | Value::Null)
        || matches!(to, Value::Undefined | Value::Null)
    {
        return Err(Fail::Faker);
    }
    Ok((time(&from)?, time(&to)?))
}

fn betweens(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (from, to) = limits(input)?;
    let count = input::count(render, &input.option("count"), (3.0, 3.0))?;
    let mut times = (0..count)
        .map(|_| random(render, from, to))
        .collect::<Result<Vec<_>, _>>()?;
    times.sort_by(f64::total_cmp);
    let dates = times.into_iter().map(Value::Date).collect();
    Ok(Value::array(dates)?)
}

/// By age, or in a range of years.
fn birthdate(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let options = ["mode", "min", "max"].map(|key| input.option(key));
    let given = options
        .iter()
        .filter(|value| !matches!(value, Value::Undefined));
    if given.count() % 3 != 0 {
        return Err(Fail::Faker);
    }
    let (min, max) = input.bounds((18.0, 80.0));
    let by_year = input::text(&options[0])?.is_some_and(|mode| mode == "year");
    let now = reference(input)?;
    let (from, to) = if by_year {
        let second_of_january = date::with_utc_year(DAY, min);
        let thirtieth_of_december = date::with_utc_year(363.0 * DAY, max);
        (second_of_january, thirtieth_of_december)
    } else {
        let year = date::utc(now, "%Y").and_then(|year| year.parse::<f64>().ok());
        let year = year.ok_or(Fail::Faker)?;
        (
            date::with_utc_year(now, year - max - 1.0) + DAY,
            date::with_utc_year(now, year - min),
        )
    };
    one(render, from, to)
}

fn named(render: &mut Render<'_>, input: &Input<'_>, list: &str) -> Output {
    let width = if input.flag("abbreviated", false) {
        "abbr"
    } else {
        "wide"
    };
    let list = format!("{list}.{width}");
    let name = words::pick(render, &list)?;
    Ok(Value::string(name))
}
