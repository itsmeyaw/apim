//! `location.*` that is more than a pick from a list.

use super::collection::replace_symbols;
use super::input::{self, Input};
use super::{Fail, Generator, Output, Render, Value, number, string, text, words};

pub(super) fn find(method: &str) -> Option<Generator> {
    Some(match method {
        "zipCode" => zip_code,
        "buildingNumber" => |render, _| {
            let format = words::pick(render, "location.building_number")?;
            string(numbered(render, format))
        },
        "secondaryAddress" => |render, _| {
            let format = words::pick(render, "location.secondary_address")?;
            let address = text::expand(render, format)?;
            string(numbered(render, &address))
        },
        "streetAddress" => street_address,
        "countryCode" => country_code,
        "state" => |render, input| {
            let list = if input.flag("abbreviated", false) {
                "location.state_abbr"
            } else {
                "location.state"
            };
            string(words::pick(render, list)?.to_owned())
        },
        "direction" => |render, input| direction(render, input, &["cardinal", "ordinal"]),
        "cardinalDirection" => |render, input| direction(render, input, &["cardinal"]),
        "ordinalDirection" => |render, input| direction(render, input, &["ordinal"]),
        "latitude" => |render, input| coordinate(render, input, 90.0),
        "longitude" => |render, input| coordinate(render, input, 180.0),
        "nearbyGPSCoordinate" => nearby,
        _ => return None,
    })
}

/// Each run of `#` is a number of that many digits.
fn numbered(render: &mut Render<'_>, format: &str) -> String {
    let mut out = String::new();
    let mut rest = format;
    while let Some(start) = rest.find('#') {
        let after = rest[start..].trim_start_matches('#');
        let digits = rest.len() - start - after.len();
        out.push_str(&rest[..start]);
        out.push_str(&number::whole_digits(render, digits));
        rest = after;
    }
    out.push_str(rest);
    out
}

fn zip_code(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    // English has no patterns by state.
    if !matches!(input.option("state"), Value::Undefined) {
        return Err(Fail::Faker);
    }
    let format = match input.value_or_option("format") {
        Value::Array(formats) => {
            let index = render.rng().below(formats.items.len());
            formats.items.get(index).cloned().ok_or(Fail::Faker)?
        }
        format => format,
    };
    let format = match input::text(&format)? {
        Some(format) => format,
        None => words::pick(render, "location.zip_format")?.to_owned(),
    };
    string(replace_symbols(render, &format)?)
}

fn street_address(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let list = if input.value_or_option("useFullAddress").truthy() {
        "location.street_address.full"
    } else {
        "location.street_address.normal"
    };
    let format = words::pick(render, list)?;
    string(text::expand(render, format)?)
}

fn country_code(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let variant = input::text(&input.value_or_option("variant"))?;
    let column = match variant.as_deref().unwrap_or("alpha-2") {
        "alpha-2" => 0,
        "alpha-3" => 1,
        "numeric" => 2,
        _ => return Ok(Value::Undefined),
    };
    let codes = words::pick(render, "location.country_code")?;
    let code = codes.split(' ').nth(column).ok_or(Fail::Faker)?;
    string(code.to_owned())
}

fn direction(render: &mut Render<'_>, input: &Input<'_>, kinds: &[&str]) -> Output {
    let width = if input.flag("abbreviated", false) {
        "_abbr"
    } else {
        ""
    };
    let lists = kinds
        .iter()
        .map(|kind| format!("location.direction.{kind}{width}"));
    let names: Vec<&str> = lists
        .flat_map(|list| words::entries(&list))
        .copied()
        .collect();
    let index = render.rng().below(names.len());
    string(names.get(index).ok_or(Fail::Faker)?.to_string())
}

/// A latitude or longitude with 4 decimals.
fn coordinate(render: &mut Render<'_>, input: &Input<'_>, limit: f64) -> Output {
    let bounds = input.bounds((-limit, limit));
    let digits = input.number("precision", 4.0);
    number::decimal(render, bounds, digits).map(Value::Number)
}

/// A point within `radius` of `origin`, in miles unless `isMetric`.
fn nearby(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let origin = input.option("origin");
    if matches!(origin, Value::Undefined | Value::Null) {
        let latitude = number::decimal(render, (-90.0, 90.0), 4.0)?;
        let longitude = number::decimal(render, (-180.0, 180.0), 4.0)?;
        return pair(latitude, longitude);
    }
    let radius = input.number("radius", 10.0);
    let radius = if input.flag("isMetric", false) {
        radius
    } else {
        radius * 1.60934
    };
    let angle = number::decimal(render, (0.0, std::f64::consts::TAU), 5.0)?;
    let distance = number::decimal(render, (0.0, radius), 3.0)? * 0.995;
    let degrees = distance / (40_000.0 / 360.0);
    let mut latitude = (origin.get("0").to_number() + angle.sin() * degrees) % 180.0;
    let mut longitude = origin.get("1").to_number() + angle.cos() * degrees;
    if !(-90.0..=90.0).contains(&latitude) {
        latitude = latitude.signum() * 180.0 - latitude;
        longitude += 180.0;
    }
    longitude = (longitude % 360.0 + 540.0) % 360.0 - 180.0;
    // Fewer digits than the platforms' `sin` and `cos` can differ in.
    let rounded = |degrees: f64| (degrees * 1e8).round() / 1e8;
    pair(rounded(latitude), rounded(longitude))
}

fn pair(first: f64, second: f64) -> Output {
    let pair = vec![Value::Number(first), Value::Number(second)];
    Ok(Value::array(pair)?)
}
