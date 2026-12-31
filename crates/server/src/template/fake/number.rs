//! `number.*`, `datatype.boolean` and `string.*`.

use std::cmp::Ordering;

use super::input::{self, Input};
use super::{Error, Fail, Generator, MAX_OUTPUT, Output, Render, Value, date, string};
use crate::template::helpers::uuid;
use crate::template::value::push;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
pub(super) const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub(super) const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub(super) const DIGITS: &str = "0123456789";
pub(super) const HEX: &str = "0123456789abcdefABCDEF";
const SYMBOLS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "datatype.boolean" => |render, input| {
            let probability = input::number_or(&input.value_or_option("probability"), 0.5);
            Ok(Value::Bool(render.rng().chance(probability)))
        },
        "number.int" => int,
        "number.float" => float,
        "number.binary" => |render, input| radix(render, input, 1.0, 2),
        "number.octal" => |render, input| radix(render, input, 7.0, 8),
        "number.hex" => |render, input| radix(render, input, 15.0, 16),
        "number.bigInt" => big_int,
        "number.romanNumeral" => roman_numeral,
        "string.fromCharacters" => from_characters,
        "string.alpha" => |render, input| of_classes(render, input, &[LOWER, UPPER]),
        "string.alphanumeric" => |render, input| of_classes(render, input, &[DIGITS, LOWER, UPPER]),
        "string.binary" => |render, input| prefixed(render, input, "0b", "01"),
        "string.octal" => |render, input| prefixed(render, input, "0o", "01234567"),
        "string.hexadecimal" => hexadecimal,
        "string.numeric" => numeric,
        "string.sample" => sample,
        "string.uuid" => |render, _| string(uuid(render)),
        "string.ulid" => ulid,
        "string.nanoid" => nanoid,
        "string.symbol" => |render, input| {
            let length = input::count(render, &input.get(0), (1.0, 1.0))?;
            string(chars(render, SYMBOLS, length))
        },
        _ => return None,
    })
}

/// faker.js's `number.int`: a multiple of `step` from `min` to `max`.
pub(super) fn integer(
    render: &mut Render<'_>,
    (min, max): (f64, f64),
    step: f64,
) -> Result<f64, Fail> {
    if step.fract() != 0.0 || step <= 0.0 {
        return Err(Fail::Faker);
    }
    let (low, high) = ((min / step).ceil(), (max / step).floor());
    #[expect(clippy::float_cmp, reason = "both are whole")]
    if low == high {
        return Ok(low * step);
    }
    // Also refuses NaN.
    if low.partial_cmp(&high) != Some(Ordering::Less) {
        return Err(Fail::Faker);
    }
    let value = (render.rng().f64() * (high - low + 1.0) + low).floor();
    Ok(value.min(high) * step)
}

/// faker.js's `number.float` with `fractionDigits` or `multipleOf`.
pub(super) fn rounded(render: &mut Render<'_>, bounds: (f64, f64), step: f64) -> Result<f64, Fail> {
    if step <= 0.0 {
        return Err(Fail::Faker);
    }
    let inverse = 1.0 / step;
    // `1 / 0.0001` is not quite 10000.
    let factor = if (inverse - inverse.round()).abs() < 1e-6 {
        inverse.round()
    } else {
        inverse
    };
    let whole = integer(render, (bounds.0 * factor, bounds.1 * factor), 1.0)?;
    Ok(whole / factor)
}

/// A number with `digits` decimals.
pub(super) fn decimal(
    render: &mut Render<'_>,
    bounds: (f64, f64),
    digits: f64,
) -> Result<f64, Fail> {
    if digits.fract() != 0.0 || !(0.0..=300.0).contains(&digits) {
        return Err(Fail::Faker);
    }
    #[expect(clippy::cast_possible_truncation, reason = "0 to 300")]
    let step = 1.0 / 10f64.powi(digits as i32);
    rounded(render, bounds, step)
}

/// `{min, max}`, or a number that is the `max`.
fn range(input: &Input<'_>, max: f64) -> (f64, f64) {
    match input.0.first() {
        Some(Value::Number(given)) => (0.0, *given),
        _ => input.bounds((0.0, max)),
    }
}

fn int(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let bounds = range(input, MAX_SAFE_INTEGER);
    let step = input.number("multipleOf", 1.0);
    integer(render, bounds, step).map(Value::Number)
}

fn float(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (min, max) = range(input, 1.0);
    if max < min {
        return Err(Fail::Faker);
    }
    let digits = input.option("fractionDigits");
    let step = input.option("multipleOf");
    let value = match (&digits, &step) {
        (Value::Undefined, Value::Undefined) => render.rng().f64() * (max - min) + min,
        (digits, Value::Undefined) => decimal(render, (min, max), digits.to_number())?,
        (Value::Undefined, step) => rounded(render, (min, max), step.to_number())?,
        _ => return Err(Fail::Faker),
    };
    Ok(Value::Number(value))
}

/// `number.binary` and the like: an integer written in base `radix`.
fn radix(render: &mut Render<'_>, input: &Input<'_>, max: f64, radix: u32) -> Output {
    let bounds = range(input, max);
    let value = integer(render, bounds, 1.0)?;
    #[expect(clippy::cast_possible_truncation, reason = "saturates")]
    let mut rest = value as i64;
    let sign = if rest < 0 { "-" } else { "" };
    let mut digits = Vec::new();
    loop {
        let digit = (rest % i64::from(radix)).unsigned_abs();
        let digit = u32::try_from(digit).ok();
        digits.extend(digit.and_then(|digit| char::from_digit(digit, radix)));
        rest /= i64::from(radix);
        if rest == 0 {
            break;
        }
    }
    let digits: String = digits.into_iter().rev().collect();
    string(format!("{sign}{digits}"))
}

/// The integer a `bigInt` option names.
fn big(value: &Value, default: i128) -> Result<i128, Fail> {
    let not_one = || Fail::Template(Error::new("cannot convert the value to a BigInt"));
    match value {
        Value::Undefined => Ok(default),
        Value::Bool(value) => Ok(i128::from(*value)),
        Value::Number(number) if number.fract() == 0.0 => {
            #[expect(clippy::cast_possible_truncation, reason = "saturates")]
            let whole = *number as i128;
            Ok(whole)
        }
        value => {
            let text = value.to_text(64)?;
            text.trim().parse().map_err(|_not_an_integer| not_one())
        }
    }
}

/// A bigint becomes a number where that keeps every digit, else text.
fn big_int(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let min = big(&input.option("min"), 0)?;
    let max = big(
        &input.value_or_option("max"),
        min.saturating_add(999_999_999_999_999),
    )?;
    let step = big(&input.option("multipleOf"), 1)?;
    if max < min || step <= 0 {
        return Err(Fail::Faker);
    }
    let low = min.div_euclid(step) + i128::from(min.rem_euclid(step) != 0);
    let high = max.div_euclid(step);
    let span = high.checked_sub(low).filter(|span| *span >= 0);
    let span = span.ok_or(Fail::Faker)?.cast_unsigned().saturating_add(1);
    let random = u128::from(render.rng().next()) << 64 | u128::from(render.rng().next());
    let value = low.wrapping_add((random % span).cast_signed()) * step;
    if value.unsigned_abs() <= 1 << 53 {
        #[expect(clippy::cast_precision_loss, reason = "exact up to 2^53")]
        let number = value as f64;
        return Ok(Value::Number(number));
    }
    string(value.to_string())
}

fn roman_numeral(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (min, max) = match input.0.first() {
        Some(Value::Number(max)) => (1.0, *max),
        _ => input.bounds((1.0, 3999.0)),
    };
    if min < 1.0 || max > 3999.0 {
        return Err(Fail::Faker);
    }
    let mut number = integer(render, (min, max), 1.0)?;
    let numerals = [
        ("M", 1000.0),
        ("CM", 900.0),
        ("D", 500.0),
        ("CD", 400.0),
        ("C", 100.0),
        ("XC", 90.0),
        ("L", 50.0),
        ("XL", 40.0),
        ("X", 10.0),
        ("IX", 9.0),
        ("V", 5.0),
        ("IV", 4.0),
        ("I", 1.0),
    ];
    let mut roman = String::new();
    for (numeral, value) in numerals {
        while number >= value {
            roman.push_str(numeral);
            number -= value;
        }
    }
    string(roman)
}

/// `length` random characters of `set`, which is not empty.
pub(super) fn chars(render: &mut Render<'_>, set: &str, length: usize) -> String {
    let set: Vec<char> = set.chars().collect();
    let rng = render.rng();
    (0..length)
        .filter_map(|_| set.get(rng.below(set.len())).copied())
        .collect()
}

fn from_characters(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let set: Vec<String> = match input.get(0) {
        Value::Array(items) => {
            let texts = items.items.iter().map(|item| item.to_text(MAX_OUTPUT));
            texts.collect::<Result<_, _>>()?
        }
        Value::Undefined => return Err(Fail::Template(Error::new("characters are missing"))),
        value => {
            let text = value.to_text(MAX_OUTPUT)?;
            text.chars().map(String::from).collect()
        }
    };
    let length = input::count(render, &input.get(1), (1.0, 1.0))?;
    if length > 0 && set.is_empty() {
        return Err(Fail::Faker);
    }
    let mut out = String::new();
    for _ in 0..length {
        let item = set.get(render.rng().below(set.len()));
        let item = item.map_or("", String::as_str);
        push(&mut out, item, MAX_OUTPUT)?;
    }
    string(out)
}

/// The `length` of `N|{length, ...}`, 1 if there is none.
fn length(render: &mut Render<'_>, input: &Input<'_>) -> Result<usize, Fail> {
    input::count(render, &input.value_or_option("length"), (1.0, 1.0))
}

/// The characters of `set` that the `exclude` option does not name.
fn allowed(input: &Input<'_>, set: &str) -> Result<String, Fail> {
    let excluded = match input.option("exclude") {
        Value::Array(items) => {
            let texts = items.items.iter().map(|item| item.to_text(MAX_OUTPUT));
            texts.collect::<Result<Vec<_>, _>>()?.concat()
        }
        value => input::text(&value)?.unwrap_or_default(),
    };
    Ok(set.chars().filter(|c| !excluded.contains(*c)).collect())
}

/// `string.alpha` and `string.alphanumeric`; `classes` end with the lower and upper case letters.
fn of_classes(render: &mut Render<'_>, input: &Input<'_>, classes: &[&str]) -> Output {
    let casing = input.text("casing")?;
    let set: String = classes
        .iter()
        .filter(|&&class| match casing.as_deref() {
            Some("upper") => class != LOWER,
            Some("lower") => class != UPPER,
            _ => true,
        })
        .copied()
        .collect();
    let set = allowed(input, &set)?;
    let length = length(render, input)?;
    if length > 0 && set.is_empty() {
        return Err(Fail::Faker);
    }
    string(chars(render, &set, length))
}

fn prefixed(render: &mut Render<'_>, input: &Input<'_>, prefix: &str, set: &str) -> Output {
    let prefix = input.text("prefix")?.unwrap_or_else(|| prefix.to_owned());
    let length = length(render, input)?;
    string(prefix + &chars(render, set, length))
}

fn hexadecimal(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let prefix = input.text("prefix")?.unwrap_or_else(|| "0x".to_owned());
    let length = length(render, input)?;
    let mut digits = chars(render, HEX, length);
    match input.text("casing")?.as_deref() {
        Some("upper") => digits.make_ascii_uppercase(),
        Some("lower") => digits.make_ascii_lowercase(),
        _ => {}
    }
    string(prefix + &digits)
}

/// `length` digits.
pub(super) fn digits(render: &mut Render<'_>, length: usize) -> String {
    chars(render, DIGITS, length)
}

/// `length` digits that do not start with 0.
pub(super) fn whole_digits(render: &mut Render<'_>, length: usize) -> String {
    let first = chars(render, &DIGITS[1..], length.min(1));
    first + &digits(render, length.saturating_sub(1))
}

fn numeric(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let set = allowed(input, DIGITS)?;
    let length = length(render, input)?;
    let leading_zeros = input.flag("allowLeadingZeros", true);
    if length == 0 {
        return string(String::new());
    }
    if set.is_empty() || (!leading_zeros && set == "0") {
        return Err(Fail::Faker);
    }
    let mut out = String::new();
    if !leading_zeros && set.contains('0') {
        out = chars(render, &set.replace('0', ""), 1);
    }
    out += &chars(render, &set, length - out.len());
    string(out)
}

fn sample(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let length = input::count(render, &input.get(0), (10.0, 10.0))?;
    let printable: String = ('!'..='}').collect();
    string(chars(render, &printable, length))
}

/// Ten characters of the time and 16 random ones, in Crockford's base 32.
fn ulid(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    const BASE32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let time = date::reference(input)?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`as` saturates"
    )]
    let time = time as u64;
    let time: String = (0..10)
        .rev()
        .map(|place| {
            let digit = ((time >> (5 * place)) & 31) as usize;
            char::from(BASE32[digit])
        })
        .collect();
    let set = String::from_utf8_lossy(BASE32);
    string(time + &chars(render, &set, 16))
}

fn nanoid(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let length = input::count(render, &input.get(0), (21.0, 21.0))?;
    let letters = [DIGITS, LOWER, UPPER].concat();
    let mut out = String::new();
    while out.len() < length {
        // 62 letters and digits weigh 62, the two marks 2.
        let set = if render.rng().below(64) < 62 {
            &letters
        } else {
            "_-"
        };
        out += &chars(render, set, 1);
    }
    string(out)
}
