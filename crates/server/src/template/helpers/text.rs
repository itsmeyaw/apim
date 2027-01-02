//! Helpers for strings. Positions and lengths count UTF-16 units, as JavaScript does.

use super::{Args, Helper};
use crate::template::render::Render;
use crate::template::value::{Value, push};
use crate::template::{Error, MAX_OUTPUT};

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "includes" => |_, args| includes(&args),
        "indexOf" => |_, args| index_of(&args),
        "substr" => |_, args| substr(&args),
        "replace" => |_, args| replace(&args, false),
        "replaceAll" => |_, args| replace(&args, true),
        "split" => |_, args| split(&args),
        "lowercase" => |_, args| change_case(&args, str::to_lowercase),
        "uppercase" => |_, args| change_case(&args, str::to_uppercase),
        "padStart" => |render, args| pad(render, &args, true),
        "padEnd" => |render, args| pad(render, &args, false),
        "concat" => |_, args| concat(&args),
        "newline" => |_, _| Ok(Value::string("\n")),
        "base64" => |render, args| encoded(render, &args, |text| encode(text, false)),
        "base64url" => |render, args| encoded(render, &args, |text| encode(text, true)),
        "base64Decode" | "base64urlDecode" => |render, args| encoded(render, &args, decode_text),
        _ => return None,
    })
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn from_units(units: &[u16]) -> Value {
    Value::string(String::from_utf16_lossy(units))
}

/// Where `find` first is in `text`, from `from` on.
fn position(text: &[u16], find: &[u16], from: usize) -> Option<usize> {
    let from = from.min(text.len());
    if find.is_empty() {
        return Some(from);
    }
    let found = text[from..]
        .windows(find.len())
        .position(|window| window == find);
    found.map(|index| index + from)
}

/// The argument as Mockoon's string Helpers read it: empty for an object, which the options
/// Handlebars passes in the place of a missing argument are.
fn operand(args: &Args<'_>, index: usize) -> Result<String, Error> {
    match args.values.get(index) {
        None => Ok(String::new()),
        Some(Value::Safe(text)) => Ok(text.to_string()),
        Some(value) if value.is_object_type() => Ok(String::new()),
        Some(value) => value.to_text(MAX_OUTPUT),
    }
}

/// An optional number argument.
fn number(args: &Args<'_>, index: usize) -> Option<f64> {
    let value = args.values.get(index)?;
    let absent = matches!(value, Value::Undefined)
        || (value.is_object_type() && !matches!(value, Value::Safe(_)));
    (!absent).then(|| value.to_number())
}

/// JavaScript's `ToIntegerOrInfinity`, clamped to `0..=length`; a negative one counts from the
/// end when `from_end`.
pub(super) fn bound(number: f64, length: usize, from_end: bool) -> usize {
    #[expect(clippy::cast_precision_loss, reason = "lengths are far below 2^53")]
    let length_number = length as f64;
    let number = if number.is_nan() { 0.0 } else { number.trunc() };
    let number = if number < 0.0 && from_end {
        number + length_number
    } else {
        number
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=length"
    )]
    let bound = number.clamp(0.0, length_number) as usize;
    bound
}

fn includes(args: &Args<'_>) -> Result<Value, Error> {
    let (data, find) = (operand(args, 0)?, operand(args, 1)?);
    Ok(Value::Bool(data.contains(&find)))
}

fn index_of(args: &Args<'_>) -> Result<Value, Error> {
    if matches!(args.values.first(), Some(Value::Undefined)) {
        return Err(Error::new("indexOf: the text is undefined"));
    }
    let data = units(&operand(args, 0)?);
    let find = units(&operand(args, 1)?);
    let from = number(args, 2).map_or(0, |from| bound(from, data.len(), false));
    let found = position(&data, &find, from);
    Ok(found.map_or(Value::Number(-1.0), Value::count))
}

fn substr(args: &Args<'_>) -> Result<Value, Error> {
    if matches!(args.values.first(), Some(Value::Undefined)) {
        return Err(Error::new("substr: the text is undefined"));
    }
    let data = units(&operand(args, 0)?);
    let start = number(args, 1).map_or(0, |from| bound(from, data.len(), true));
    let left = data.len() - start;
    let length = number(args, 2).map_or(left, |length| bound(length, left, false));
    Ok(from_units(&data[start..start + length]))
}

/// The special `$` patterns of JavaScript's replacement string.
fn expand(
    out: &mut String,
    replacement: &str,
    input: &str,
    start: usize,
    end: usize,
) -> Result<(), Error> {
    let mut rest = replacement;
    while let Some(dollar) = rest.find('$') {
        push(out, &rest[..dollar], MAX_OUTPUT)?;
        let after = &rest[dollar + 1..];
        let (text, length) = match after.as_bytes().first() {
            Some(b'$') => ("$", 1),
            Some(b'&') => (&input[start..end], 1),
            Some(b'`') => (&input[..start], 1),
            Some(b'\'') => (&input[end..], 1),
            _ => ("$", 0),
        };
        push(out, text, MAX_OUTPUT)?;
        rest = &after[length..];
    }
    push(out, rest, MAX_OUTPUT)
}

fn replace(args: &Args<'_>, all: bool) -> Result<Value, Error> {
    let (input, find, replacement) = (args.plain(0), args.plain(1), args.plain(2));
    let (Value::String(input), Value::String(find), Value::String(replacement)) =
        (input, find, replacement)
    else {
        return Ok(Value::string(""));
    };
    if find.is_empty() {
        return Ok(Value::String(input));
    }
    let limit = if all { usize::MAX } else { 1 };
    let mut out = String::new();
    let mut last = 0;
    for (start, found) in input.match_indices(&*find).take(limit) {
        push(&mut out, &input[last..start], MAX_OUTPUT)?;
        last = start + found.len();
        expand(&mut out, &replacement, &input, start, last)?;
    }
    push(&mut out, &input[last..], MAX_OUTPUT)?;
    Ok(Value::string(out))
}

fn split(args: &Args<'_>) -> Result<Value, Error> {
    let separator = match args.values.get(1) {
        Some(Value::String(separator)) if !separator.is_empty() => &**separator,
        _ => " ",
    };
    match args.plain(0) {
        Value::String(data) if !data.is_empty() => {
            Value::array(data.split(separator).map(Value::string).collect())
        }
        _ => Ok(Value::string("")),
    }
}

fn change_case(args: &Args<'_>, change: fn(&str) -> String) -> Result<Value, Error> {
    Ok(match args.get(0) {
        Value::Undefined | Value::Null => Value::string(""),
        value => Value::string(change(&value.to_text(MAX_OUTPUT)?)),
    })
}

fn pad(render: &mut Render<'_>, args: &Args<'_>, start: bool) -> Result<Value, Error> {
    if args.count() == 0 {
        return Ok(Value::string(""));
    }
    let value = args.text(0)?;
    let length = if args.count() >= 2 {
        args.get(1).to_number()
    } else {
        0.0
    };
    let fill = if args.count() == 3 {
        args.text(2)?
    } else {
        " ".to_owned()
    };
    let have = value.encode_utf16().count();
    let want = bound(length, MAX_OUTPUT + 1, false);
    if want <= have || fill.is_empty() {
        return Ok(Value::string(value));
    }
    if want > MAX_OUTPUT {
        return Err(Error::too_large());
    }
    Ok(render.making(want, |_| {
        let pad: Vec<u16> = fill.encode_utf16().cycle().take(want - have).collect();
        let pad = String::from_utf16_lossy(&pad);
        Value::string(if start { pad + &value } else { value + &pad })
    }))
}

fn concat(args: &Args<'_>) -> Result<Value, Error> {
    if !matches!(args.values.first(), Some(Value::Array(_))) {
        let mut out = String::new();
        for value in &args.values {
            value.write_text(&mut out, MAX_OUTPUT)?;
        }
        return Ok(Value::string(out));
    }
    let mut items = Vec::new();
    for value in &args.values {
        match value {
            Value::Array(array) => items.extend(array.items.iter().cloned()),
            value => items.push(value.clone()),
        }
        if items.len() > MAX_OUTPUT / 16 {
            return Err(Error::new("concat: the array is too long"));
        }
    }
    Value::array(items)
}

/// The argument, or else what the block renders, encoded or decoded.
fn encoded(
    render: &mut Render<'_>,
    args: &Args<'_>,
    change: fn(&str) -> String,
) -> Result<Value, Error> {
    let content = match args.values.first() {
        None => {
            let block = args.block()?;
            let context = render.context();
            render.run(block.program, context, &[])?
        }
        Some(Value::Undefined | Value::Null) => {
            let message = format!("{}: nothing to convert", args.name);
            return Err(Error::new(message));
        }
        Some(value) => value.to_text(MAX_OUTPUT)?,
    };
    Ok(Value::safe(change(&content)))
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn encode(text: &str, url: bool) -> String {
    let mut out = String::with_capacity(text.len() / 3 * 4 + 4);
    for chunk in text.as_bytes().chunks(3) {
        let mut group = [0; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let group = u32::from_be_bytes(group);
        for index in 0..=chunk.len() {
            let sextet = (group >> (18 - 6 * index)) & 63;
            // Six bits fit.
            let mut c = BASE64.get(sextet as usize).map_or('=', |&c| char::from(c));
            if url {
                c = match c {
                    '+' => '-',
                    '/' => '_',
                    c => c,
                };
            }
            out.push(c);
        }
    }
    if !url {
        let padding = (4 - out.len() % 4) % 4;
        out.extend(std::iter::repeat_n('=', padding));
    }
    out
}

/// As Node decodes: either alphabet, anything else skipped, `=` ends it.
pub(super) fn decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes().take_while(|&byte| byte != b'=') {
        let sextet = match byte {
            b'-' => Some(62),
            b'_' => Some(63),
            byte => BASE64.iter().position(|&c| c == byte),
        };
        let Some(sextet) = sextet.and_then(|sextet| u32::try_from(sextet).ok()) else {
            continue;
        };
        bits = (bits << 6) | sextet;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count).to_be_bytes()[3]);
            bits &= (1 << count) - 1;
        }
    }
    out
}

fn decode_text(text: &str) -> String {
    String::from_utf8_lossy(&decode(text)).into_owned()
}
