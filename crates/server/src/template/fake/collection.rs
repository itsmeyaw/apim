//! `helpers.*`: picking from the caller's data, and filling in the caller's text.

use super::input::{self, Input};
use super::{Error, Fail, Generator, MAX_OUTPUT, Output, Render, Value, number, string, text};
use crate::template::value::push;

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "helpers.arrayElement" => |render, input| element(render, &list(&input.get(0))?),
        "helpers.arrayElements" => array_elements,
        "helpers.shuffle" => |render, input| {
            let mut items = list(&input.get(0))?;
            render.rng().shuffle(&mut items);
            Ok(Value::array(items)?)
        },
        "helpers.uniqueArray" => unique_array,
        "helpers.weightedArrayElement" => weighted,
        "helpers.objectKey" => |render, input| element(render, &keys(&input.get(0))),
        "helpers.objectValue" => |render, input| {
            let data = input.get(0);
            let key = element(render, &keys(&data))?;
            Ok(data.get(&key.to_text(MAX_OUTPUT)?))
        },
        "helpers.objectEntry" => |render, input| {
            let data = input.get(0);
            let key = element(render, &keys(&data))?;
            let value = data.get(&key.to_text(MAX_OUTPUT)?);
            Ok(Value::array(vec![key, value])?)
        },
        "helpers.enumValue" => |render, input| {
            let data = input.get(0);
            let mut names = keys(&data);
            names.retain(|key| key.to_number().is_nan());
            let key = element(render, &names)?;
            Ok(data.get(&key.to_text(MAX_OUTPUT)?))
        },
        "helpers.rangeToNumber" => |render, input| match input.get(0) {
            range @ Value::Object(_) => {
                let bounds = (range.get("min").to_number(), range.get("max").to_number());
                number::integer(render, bounds, 1.0).map(Value::Number)
            }
            Value::Undefined => Err(missing("a number or a range")),
            value => Ok(value),
        },
        // They call a function, which a Template cannot give.
        "helpers.maybe" | "helpers.multiple" => |_, _| string(String::new()),
        "helpers.fake" => fake,
        "helpers.mustache" => mustache,
        "helpers.slugify" => |_, input| string(slugify(&own_text(&input.get(0))?)),
        "helpers.replaceSymbols" => |render, input| {
            let pattern = own_text(&input.get(0))?;
            string(replace_symbols(render, &pattern)?)
        },
        "helpers.replaceCreditCardSymbols" => |render, input| {
            let pattern = input::text(&input.get(0))?;
            let pattern = pattern.as_deref().unwrap_or("6453-####-####-####-###L");
            let symbol = input::text(&input.get(1))?;
            let symbol = symbol.as_deref().unwrap_or("#");
            string(credit_card(render, pattern, symbol)?)
        },
        "helpers.fromRegExp" => |render, input| {
            let pattern = own_text(&input.get(0))?;
            string(from_reg_exp(render, &pattern)?)
        },
        _ => return None,
    })
}

fn missing(what: &str) -> Fail {
    Fail::Template(Error::new(format!("faker needs {what}")))
}

/// The elements of an array, or the characters of a string.
fn list(value: &Value) -> Result<Vec<Value>, Fail> {
    match value {
        Value::Array(array) => Ok(array.items.clone()),
        Value::String(text) | Value::Safe(text) => {
            let letters = text.chars().map(|c| Value::string(c.to_string()));
            Ok(letters.collect())
        }
        _ => Err(missing("an array")),
    }
}

fn element(render: &mut Render<'_>, items: &[Value]) -> Output {
    let index = render.rng().below(items.len());
    items.get(index).cloned().ok_or(Fail::Faker)
}

fn keys(data: &Value) -> Vec<Value> {
    let entries = data.entries().into_iter();
    entries.map(|(key, _)| Value::String(key)).collect()
}

fn array_elements(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let mut items = list(&input.get(0))?;
    let all = Value::count(items.len()).to_number();
    let count = input::count(render, &input.get(1), (all.min(1.0), all))?;
    render.rng().shuffle(&mut items);
    items.truncate(count);
    Ok(Value::array(items)?)
}

fn unique_array(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let items = input.get(0);
    let count = match &items {
        Value::String(text) | Value::Safe(text) => text.chars().count(),
        items => items.weight(),
    };
    // Each is compared with all before it, which is quick.
    render.ask(count.saturating_pow(2) / 64)?;
    let mut unique: Vec<Value> = Vec::new();
    for item in list(&items)? {
        render.charge(unique.len())?;
        if !unique.iter().any(|other| other.strict_equals(&item)) {
            unique.push(item);
        }
    }
    render.rng().shuffle(&mut unique);
    let count = input.get(1).to_number();
    unique.truncate(input::bounded(render, count)?);
    Ok(Value::array(unique)?)
}

fn weighted(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let items = list(&input.get(0))?;
    let weights: Vec<f64> = items
        .iter()
        .map(|item| item.get("weight").to_number())
        .collect();
    if items.is_empty() || !weights.iter().all(|&weight| weight > 0.0) {
        return Err(Fail::Faker);
    }
    let random = render.rng().f64() * weights.iter().sum::<f64>();
    let mut current = 0.0;
    let chosen = weights.iter().position(|weight| {
        current += weight;
        random < current
    });
    let item = chosen.and_then(|index| items.get(index)).or(items.last());
    item.map(|item| item.get("value")).ok_or(Fail::Faker)
}

/// The first argument as text; nothing is empty.
fn own_text(value: &Value) -> Result<String, Fail> {
    Ok(input::text(value)?.unwrap_or_default())
}

fn fake(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let pattern = match input.get(0) {
        patterns @ Value::Array(_) => element(render, &list(&patterns)?)?,
        pattern => pattern,
    };
    let pattern = input::text(&pattern)?.ok_or_else(|| missing("a pattern"))?;
    string(text::expand(render, &pattern)?)
}

fn mustache(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let Some(mut text) = input::text(&input.get(0))? else {
        return string(String::new());
    };
    for (key, value) in input.get(1).entries() {
        let token = format!("{{{{{key}}}}}");
        let value = value.to_text(MAX_OUTPUT)?;
        // What it grows to is made only if it fits.
        let grown = text.matches(&token).count().saturating_mul(value.len());
        if grown.saturating_add(text.len()) > MAX_OUTPUT {
            return Err(Fail::Template(Error::new("faker makes too much text")));
        }
        render.charge(text.len() + grown)?;
        text = text.replace(&token, &value);
    }
    string(text)
}

/// Accented Latin letters without their accents, as normalizing and dropping the marks does.
pub(super) fn unaccented(c: char) -> char {
    const PLAIN: &str = "AAAAAAÆCEEEEIIIIÐNOOOOO×ØUUUUYÞßaaaaaaæceeeeiiiiðnooooo÷øuuuuyþy";
    let index = u32::from(c).checked_sub(0xC0);
    let index = index.and_then(|index| usize::try_from(index).ok());
    index
        .and_then(|index| PLAIN.chars().nth(index))
        .unwrap_or(c)
}

pub(super) fn slugify(text: &str) -> String {
    let word = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    let dashed = text
        .chars()
        .map(|c| if c == ' ' { '-' } else { unaccented(c) });
    dashed.filter(word).collect()
}

/// `#` is a digit, `?` an upper case letter and `*` either.
pub(super) fn replace_symbols(render: &mut Render<'_>, pattern: &str) -> Result<String, Fail> {
    render.charge(pattern.len())?;
    let mut out = String::with_capacity(pattern.len());
    for symbol in pattern.chars() {
        let set = match symbol {
            '#' => number::DIGITS,
            '?' => number::UPPER,
            '*' => {
                let letter = render.rng().chance(0.5);
                if letter {
                    number::UPPER
                } else {
                    number::DIGITS
                }
            }
            other => {
                out.push(other);
                continue;
            }
        };
        out += &number::chars(render, set, 1);
    }
    Ok(out)
}

/// Each `symbol` is a digit and each `!` one from 2.
pub(super) fn replace_digits(
    render: &mut Render<'_>,
    pattern: &str,
    symbol: &str,
) -> Result<String, Fail> {
    render.charge(pattern.len())?;
    let symbol = symbol.chars().next();
    let mut out = String::with_capacity(pattern.len());
    for c in pattern.chars() {
        if Some(c) == symbol {
            out += &number::digits(render, 1);
        } else if c == '!' {
            out += &number::chars(render, &number::DIGITS[2..], 1);
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Fills `[a-b]`, `x{n}` and `x{n,m}`, then the digits, then `L` with their Luhn check digit.
pub(super) fn credit_card(
    render: &mut Render<'_>,
    pattern: &str,
    symbol: &str,
) -> Result<String, Fail> {
    let pattern = from_reg_exp_of(render, pattern, Syntax::CreditCard)?;
    let number = replace_digits(render, &pattern, symbol)?;
    let check = luhn_check(&number);
    Ok(number.replacen('L', &check.to_string(), 1))
}

fn luhn_check(number: &str) -> u32 {
    let digits = number.chars().filter_map(|c| c.to_digit(10));
    let doubled = digits.rev().enumerate().map(|(index, digit)| {
        let digit = if index % 2 == 0 { digit * 2 } else { digit };
        if digit > 9 { digit - 9 } else { digit }
    });
    (10 - doubled.sum::<u32>() % 10) % 10
}

#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    /// faker.js's `fromRegExp`.
    RegExp,
    /// Its older one for card numbers, where `[5-10]` is a number in a range.
    CreditCard,
}

fn from_reg_exp(render: &mut Render<'_>, pattern: &str) -> Result<String, Fail> {
    from_reg_exp_of(render, pattern, Syntax::RegExp)
}

/// What one part of a pattern stands for.
enum Atom {
    Literal(char),
    Any,
    Class(Vec<char>),
    Range(f64, f64),
}

/// The classes and quantifiers faker.js knows; everything else is itself.
fn from_reg_exp_of(render: &mut Render<'_>, pattern: &str, syntax: Syntax) -> Result<String, Fail> {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        render.step()?;
        // Looking for the closing bracket reads on to the end at worst.
        if matches!(first, '[' | '{') {
            render.charge(rest.len())?;
        }
        let (atom, after) = atom(first, rest, syntax)?;
        let repeatable = match &atom {
            Atom::Literal(c) => c.is_ascii_alphanumeric(),
            _ => true,
        };
        let (count, after) = quantifier(render, after, repeatable, syntax)?;
        rest = after;
        let count = count.unwrap_or(1);
        match atom {
            Atom::Literal(c) => push_times(&mut out, c, count)?,
            Atom::Any if count == 1 => out.push('.'),
            Atom::Any => {
                let set = [number::DIGITS, number::LOWER, number::UPPER].concat();
                out += &number::chars(render, &set, count);
            }
            Atom::Class(set) => {
                if set.is_empty() && count > 0 {
                    return Err(Fail::Faker);
                }
                let set: String = set.into_iter().collect();
                out += &number::chars(render, &set, count);
            }
            Atom::Range(min, max) => {
                for _ in 0..count {
                    let value = number::integer(render, (min, max), 1.0)?;
                    push(&mut out, &value.to_string(), MAX_OUTPUT)?;
                }
            }
        }
    }
    Ok(out)
}

fn push_times(out: &mut String, c: char, count: usize) -> Result<(), Error> {
    let mut letter = [0; 4];
    let letter: &str = c.encode_utf8(&mut letter);
    (0..count).try_for_each(|_| push(out, letter, MAX_OUTPUT))
}

fn atom(first: char, rest: &str, syntax: Syntax) -> Result<(Atom, &str), Fail> {
    let after = &rest[first.len_utf8()..];
    let class = after.split_once(']').filter(|_| first == '[');
    Ok(match (class, syntax) {
        (Some((inside, after)), Syntax::RegExp) => (Atom::Class(class_of(inside)?), after),
        (Some((inside, after)), Syntax::CreditCard) => {
            let range = inside.split_once('-').and_then(|(low, high)| {
                let (low, high) = (low.parse::<f64>().ok()?, high.parse::<f64>().ok()?);
                Some(Atom::Range(low.min(high), low.max(high)))
            });
            match range {
                Some(range) => (range, after),
                None => (Atom::Literal(first), &rest[1..]),
            }
        }
        (None, Syntax::RegExp) if first == '.' => (Atom::Any, after),
        (None, _) => (Atom::Literal(first), after),
    })
}

/// The characters of `[...]`: ranges and single ones, negated with a leading `^`.
fn class_of(inside: &str) -> Result<Vec<char>, Fail> {
    let (negated, inside) = match inside.strip_prefix('^') {
        Some(rest) => (true, rest),
        None => (false, inside),
    };
    let letters: Vec<char> = inside.chars().collect();
    let mut set = Vec::new();
    let mut index = 0;
    while let Some(&first) = letters.get(index) {
        if let (Some('-'), Some(&last)) = (letters.get(index + 1), letters.get(index + 2)) {
            if first > last || u32::from(last) - u32::from(first) > 1024 {
                return Err(Fail::Faker);
            }
            set.extend(first..=last);
            index += 3;
        } else {
            set.push(first);
            index += 1;
        }
        if set.len() > 4096 {
            return Err(Fail::Faker);
        }
    }
    if !negated {
        return Ok(set);
    }
    let letters = ('0'..='9').chain('A'..='Z').chain('a'..='z');
    Ok(letters.filter(|c| !set.contains(c)).collect())
}

/// The times `{n}`, `{n,m}`, `?`, `*` or `+` ask for, if `text` starts with one.
fn quantifier<'a>(
    render: &mut Render<'_>,
    text: &'a str,
    repeatable: bool,
    syntax: Syntax,
) -> Result<(Option<usize>, &'a str), Fail> {
    let braces = text.strip_prefix('{').and_then(|inside| {
        let (inside, after) = inside.split_once('}')?;
        let (low, high) = inside.split_once(',').unwrap_or((inside, inside));
        Some(((low.parse().ok()?, high.parse().ok()?), after))
    });
    if let Some(((low, high), after)) = braces {
        let wanted = number::integer(render, (low, high), 1.0)?;
        return Ok((Some(input::bounded(render, wanted)?), after));
    }
    let symbol = text.chars().next().filter(|c| matches!(c, '?' | '*' | '+'));
    let Some(symbol) = symbol.filter(|_| repeatable && syntax == Syntax::RegExp) else {
        return Ok((None, text));
    };
    let times = if symbol == '?' {
        f64::from(u8::from(render.rng().chance(0.5)))
    } else {
        let mut limit = 1.0;
        while limit < 1024.0 && render.rng().chance(0.5) {
            limit *= 2.0;
        }
        let least = f64::from(u8::from(symbol == '+'));
        number::integer(render, (least, limit), 1.0)?
    };
    Ok((Some(input::bounded(render, times)?), &text[1..]))
}
