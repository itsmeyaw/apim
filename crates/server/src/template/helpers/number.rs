//! Arithmetic and comparisons, with JavaScript's conversions.

use super::text::bound;
use super::{Args, Helper};
use crate::template::Error;
use crate::template::value::{Value, number_text};

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "add" => |_, args| Ok(fold(&args, |a, b| Some(a + b))),
        "subtract" => |_, args| Ok(fold(&args, |a, b| Some(a - b))),
        "multiply" => |_, args| Ok(fold(&args, |a, b| Some(a * b))),
        "divide" => |_, args| Ok(fold(&args, |a, b| (b != 0.0).then_some(a / b))),
        "modulo" => |_, args| Ok(modulo(&args)),
        "ceil" => |_, args| Ok(of_first(&args, f64::ceil)),
        "floor" => |_, args| Ok(of_first(&args, f64::floor)),
        "round" => |_, args| Ok(of_first(&args, round)),
        "toFixed" => |_, args| to_fixed(&args),
        "parseInt" => |_, args| parse_int(&args),
        "gt" => |_, args| Ok(compare(&args, |a, b| a > b)),
        "gte" => |_, args| Ok(compare(&args, |a, b| a >= b)),
        "lt" => |_, args| Ok(compare(&args, |a, b| a < b)),
        "lte" => |_, args| Ok(compare(&args, |a, b| a <= b)),
        "eq" => |_, args| Ok(eq(&args)),
        _ => return None,
    })
}

/// Applies `operation` from left to right, skipping what is not a number.
fn fold(args: &Args<'_>, operation: fn(f64, f64) -> Option<f64>) -> Value {
    let Some((first, rest)) = args.values.split_first() else {
        return Value::string("");
    };
    let result = rest.iter().fold(first.to_number(), |sum, value| {
        let number = value.to_number();
        if number.is_nan() {
            sum
        } else {
            operation(sum, number).unwrap_or(sum)
        }
    });
    Value::Number(result)
}

fn modulo(args: &Args<'_>) -> Value {
    let divisor = args.get(1).to_number();
    if args.count() < 2 || divisor == 0.0 {
        return Value::string("");
    }
    Value::Number(args.get(0).to_number() % divisor)
}

fn of_first(args: &Args<'_>, operation: fn(f64) -> f64) -> Value {
    match args.values.first() {
        Some(value) => Value::Number(operation(value.to_number())),
        None => Value::string(""),
    }
}

/// `Math.round`: halves go up.
fn round(number: f64) -> f64 {
    let below = number.floor();
    if number - below >= 0.5 {
        below + 1.0
    } else {
        below
    }
}

fn to_fixed(args: &Args<'_>) -> Result<Value, Error> {
    let or_zero = |number: f64| if number.is_nan() { 0.0 } else { number };
    let number = or_zero(args.values.first().map_or(0.0, Value::to_number));
    let digits = or_zero(args.values.get(1).map_or(0.0, Value::to_number)).trunc();
    if !(0.0..=100.0).contains(&digits) {
        return Err(Error::new(
            "toFixed() digits argument must be between 0 and 100",
        ));
    }
    Ok(Value::string(fixed(number, bound(digits, 100, false))))
}

/// JavaScript's `toFixed`, which takes an exact half away from zero.
fn fixed(number: f64, digits: usize) -> String {
    if number.abs() >= 1e21 || !number.is_finite() {
        return number_text(number);
    }
    let size = number.abs();
    // A double has at most 1074 decimals, so this is its exact value.
    let exact = format!("{size:.1100}");
    let point = exact.find('.').unwrap_or(exact.len());
    let (kept, dropped) = exact.split_at((point + digits + 1).min(exact.len()));
    let half = dropped.strip_prefix('5');
    let tie = half.is_some_and(|rest| rest.bytes().all(|digit| digit == b'0'));
    let text = if tie {
        increment(kept.trim_end_matches('.'))
    } else {
        format!("{size:.digits$}")
    };
    let sign = if number < 0.0 { "-" } else { "" };
    format!("{sign}{text}")
}

/// Adds one to the last digit of a decimal number.
fn increment(decimal: &str) -> String {
    let mut digits: Vec<char> = decimal.chars().collect();
    for digit in digits.iter_mut().rev() {
        match *digit {
            '.' => {}
            '9' => *digit = '0',
            _ => {
                *digit = char::from(u8::try_from(*digit).map_or(b'0', |d| d + 1));
                return digits.into_iter().collect();
            }
        }
    }
    std::iter::once('1').chain(digits).collect()
}

/// JavaScript's `Number.parseInt(text, 10)`.
pub(super) fn integer(text: &str) -> f64 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    digits
        .parse::<f64>()
        .map_or(f64::NAN, |number| sign * number)
}

fn parse_int(args: &Args<'_>) -> Result<Value, Error> {
    let number = match args.values.first() {
        Some(_) => integer(&args.text(0)?),
        None => f64::NAN,
    };
    Ok(if number.is_nan() {
        Value::string("")
    } else {
        Value::Number(number)
    })
}

/// A missing side is not a number, which compares as false.
fn compare(args: &Args<'_>, holds: fn(f64, f64) -> bool) -> Value {
    let side = |index| args.values.get(index).map_or(f64::NAN, Value::to_number);
    Value::Bool(holds(side(0), side(1)))
}

fn eq(args: &Args<'_>) -> Value {
    let equal = args.count() >= 2 && args.plain(0).strict_equals(&args.plain(1));
    Value::Bool(equal)
}
