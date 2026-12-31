//! Helpers whose result is random. Those that need word lists, and `faker`, come with the fake
//! data ticket: add them here, in place of [`LATER`].

use super::{Args, Helper};
use crate::template::render::Render;
use crate::template::value::Value;
use crate::template::{Error, MAX_OUTPUT};

/// Mockoon's fake data Helpers that are not written yet.
const LATER: [&str; 17] = [
    "faker",
    "city",
    "color",
    "company",
    "country",
    "countryCode",
    "domain",
    "email",
    "firstName",
    "lastName",
    "lorem",
    "phone",
    "postcode",
    "street",
    "title",
    "tld",
    "zipcode",
];

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "boolean" => |render, _| Ok(Value::Bool(render.rng.bool())),
        "int" => |render, args| int(render, &args),
        "float" => |render, args| float(render, &args),
        "lat" => |render, _| Ok(decimal(render, -90.0, 90.0, 1e4)),
        "long" => |render, _| Ok(decimal(render, -180.0, 180.0, 1e4)),
        "guid" | "uuid" => |render, _| Ok(Value::string(uuid(render))),
        "objectId" => |render, _| Ok(Value::string(hex(render, 24))),
        "hexColor" => |render, _| Ok(Value::string(format!("#{}", hex(render, 6)))),
        "ipv4" => |render, _| Ok(Value::string(ipv4(render))),
        "ipv6" => |render, _| Ok(Value::string(ipv6(render))),
        "oneOf" => |render, args| one_of(render, &args),
        "someOf" => |render, args| some_of(render, &args),
        name if LATER.contains(&name) => |_, args| {
            let message = format!("the `{}` helper is not supported yet", args.name);
            Err(Error::new(message))
        },
        _ => return None,
    })
}

/// The bounds `int` and `float` take, which must be numbers to count.
fn bounds(args: &Args<'_>, default: (f64, f64)) -> Result<(f64, f64), Error> {
    let bound = |index, default| match args.values.get(index) {
        Some(Value::Number(number)) => *number,
        _ => default,
    };
    let (min, max) = (bound(0, default.0), bound(1, default.1));
    if min <= max {
        Ok((min, max))
    } else {
        Err(Error::new("Max should be greater than min"))
    }
}

/// A random integer from `min` to `max`, both included.
fn between(render: &mut Render<'_>, min: f64, max: f64) -> f64 {
    let (min, max) = (min.ceil(), max.floor());
    (min + render.rng.f64() * (max - min + 1.0))
        .floor()
        .min(max)
}

/// A random number with as many decimals as `scale` has zeros.
fn decimal(render: &mut Render<'_>, min: f64, max: f64, scale: f64) -> Value {
    Value::Number(between(render, min * scale, max * scale) / scale)
}

fn int(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    let (min, max) = bounds(args, (0.0, MAX_SAFE_INTEGER))?;
    Ok(Value::Number(between(render, min, max)))
}

fn float(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (min, max) = bounds(args, (0.0, 1.0))?;
    Ok(decimal(render, min, max, 1e10))
}

fn hex(render: &mut Render<'_>, length: usize) -> String {
    let digit = |_| char::from_digit(render.rng.u32(0..16), 16);
    (0..length).filter_map(digit).collect()
}

fn uuid(render: &mut Render<'_>) -> String {
    let mut bits = render.rng.u128(..);
    // Version 4, variant 1.
    bits = (bits & !(0xf << 76)) | (0x4 << 76);
    bits = (bits & !(0x3 << 62)) | (0x2 << 62);
    let digits = format!("{bits:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..]
    )
}

fn ipv4(render: &mut Render<'_>) -> String {
    let [a, b, c, d] = render.rng.u32(..).to_be_bytes();
    format!("{a}.{b}.{c}.{d}")
}

fn ipv6(render: &mut Render<'_>) -> String {
    let group = |_| format!("{:04x}", render.rng.u16(..));
    (0..8).map(group).collect::<Vec<_>>().join(":")
}

/// A position in a list of `length` items.
fn pick(render: &mut Render<'_>, length: usize) -> usize {
    render.rng.usize(..length.max(1))
}

fn one_of(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (items, stringify) = match args.values.as_slice() {
        [] => return Ok(Value::string("")),
        [Value::Array(array), rest @ ..] => (
            array.items.as_slice(),
            rest.first().is_some_and(Value::truthy),
        ),
        values => (values, false),
    };
    let index = pick(render, items.len());
    let item = items.get(index).cloned().unwrap_or_default();
    if !stringify {
        return Ok(item);
    }
    let json = item.to_json(0, MAX_OUTPUT)?;
    Ok(Value::safe(json.unwrap_or_else(|| "undefined".to_owned())))
}

/// `someOf array min max [stringify]`.
fn some_of(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let Value::Array(array) = args.get(0) else {
        return Err(Error::new("someOf requires an array"));
    };
    let mut items = array.items.clone();
    render.rng.shuffle(&mut items);
    let (min, max) = (args.get(1).to_number(), args.get(2).to_number());
    let count = between(render, min.min(max), min.max(max));
    let count = super::text::bound(count, items.len(), false);
    items.truncate(count);
    let items = Value::array(items)?;
    if matches!(args.values.get(3), Some(Value::Bool(true))) {
        let json = items.to_json(0, MAX_OUTPUT)?;
        return Ok(Value::string(json.unwrap_or_default()));
    }
    Ok(items)
}
