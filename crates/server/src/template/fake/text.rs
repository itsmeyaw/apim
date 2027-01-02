//! Text made of words: patterns, `lorem`, `word`, and what `food`, `company`, `git` and `hacker`
//! put together.

use super::input::{self, Input};
use super::{
    Error, Fail, Generator, MAX_OUTPUT, Method, Output, Render, Value, date, lookup, number,
    object, string, words,
};
use crate::template::value::push;

/// The word lists of `word`, in the order `word.sample` knows them.
const CLASSES: [&str; 7] = [
    "word.adjective",
    "word.adverb",
    "word.conjunction",
    "word.interjection",
    "word.noun",
    "word.preposition",
    "word.verb",
];

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "company.catchPhrase" => |render, _| {
            pattern(
                render,
                "{{company.catchPhraseAdjective}} {{company.catchPhraseDescriptor}} {{company.catchPhraseNoun}}",
            )
        },
        "company.buzzPhrase" => |render, _| {
            pattern(
                render,
                "{{company.buzzVerb}} {{company.buzzAdjective}} {{company.buzzNoun}}",
            )
        },
        "food.dish" => dish,
        "git.branch" => branch,
        "git.commitDate" => |render, input| string(commit_date(render, input)?),
        "git.commitEntry" => commit_entry,
        "git.commitMessage" => |render, _| {
            pattern(
                render,
                "{{hacker.verb}} {{hacker.adjective}} {{hacker.noun}}",
            )
        },
        "git.commitSha" => |render, input| {
            let length = input::number_or(&input.option("length"), 40.0);
            string(sha(render, length)?)
        },
        "lorem.word" => |render, input| word(render, "lorem.word", input),
        "lorem.words" => |render, input| string(lorem_words(render, &input.get(0))?),
        "lorem.sentence" => |render, input| string(sentence(render, &input.get(0))?),
        "lorem.slug" => slug,
        "lorem.sentences" => |render, input| {
            let separator = input::text(&input.get(1))?;
            let separator = separator.as_deref().unwrap_or(" ");
            string(sentences(render, &input.get(0), (2.0, 6.0), separator)?)
        },
        "lorem.paragraph" => |render, input| string(paragraph(render, &input.get(0))?),
        "lorem.paragraphs" => paragraphs,
        "lorem.lines" => {
            |render, input| string(sentences(render, &input.get(0), (1.0, 5.0), "\n")?)
        }
        "lorem.text" => lorem_text,
        "word.adjective" => |render, input| word(render, "word.adjective", input),
        "word.adverb" => |render, input| word(render, "word.adverb", input),
        "word.conjunction" => |render, input| word(render, "word.conjunction", input),
        "word.interjection" => |render, input| word(render, "word.interjection", input),
        "word.noun" => |render, input| word(render, "word.noun", input),
        "word.preposition" => |render, input| word(render, "word.preposition", input),
        "word.verb" => |render, input| word(render, "word.verb", input),
        "word.sample" => |render, input| string(word_sample(render, input)?),
        "word.words" => word_words,
        _ => return None,
    })
}

/// A random entry of a list: a record is an object, and a pattern is filled in.
pub(super) fn picked(render: &mut Render<'_>, list: &str) -> Output {
    let entry = words::pick(render, list)?;
    if entry.starts_with("{\"") {
        let record = serde_json::from_str::<serde_json::Value>(entry);
        return record.map(Value::from).map_err(|_damaged_list| Fail::Faker);
    }
    string(expand(render, entry)?)
}

fn pattern(render: &mut Render<'_>, text: &str) -> Output {
    string(expand(render, text)?)
}

/// `helpers.fake`: fills each `{{module.method(arguments)}}` of `text`.
pub(super) fn expand(render: &mut Render<'_>, text: &str) -> Result<String, Fail> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((start, end)) = placeholder(rest) {
        render.step()?;
        push(&mut out, &rest[..start], MAX_OUTPUT)?;
        let value = token(render, &rest[start + 2..end])?;
        push(&mut out, &value, MAX_OUTPUT)?;
        rest = &rest[end + 2..];
    }
    push(&mut out, rest, MAX_OUTPUT)?;
    Ok(out)
}

/// Where the next `{{x` and its `}}` are.
fn placeholder(text: &str) -> Option<(usize, usize)> {
    let mut starts = text.match_indices("{{").map(|(start, _)| start);
    let start = starts.find(|start| {
        let first = text.as_bytes().get(start + 2);
        first.is_some_and(u8::is_ascii_lowercase)
    })?;
    let end = start + text[start..].find("}}")?;
    Some((start, end))
}

/// What a placeholder names: a method, with arguments if it has parentheses, or else a list.
fn token(render: &mut Render<'_>, expression: &str) -> Result<String, Fail> {
    let (name, arguments) = match expression.split_once('(') {
        Some((name, arguments)) => (name, arguments.strip_suffix(')')),
        None => (expression, None),
    };
    let values = arguments.map_or_else(Vec::new, parameters);
    let value = match lookup(name) {
        Some(Method::Code(generator)) => generator(render, &Input(&values))?,
        Some(Method::List(list)) => picked(render, list)?,
        None => picked(render, words::name(name).ok_or(Fail::Faker)?)?,
    };
    Ok(value.to_text(MAX_OUTPUT)?)
}

/// The arguments between the parentheses: JSON, or else one string without quotes.
fn parameters(text: &str) -> Vec<Value> {
    match serde_json::from_str::<Vec<serde_json::Value>>(&format!("[{text}]")) {
        Ok(values) => values.into_iter().map(Value::from).collect(),
        Err(_not_json) => vec![Value::string(text)],
    }
}

/// faker.js's `filterWordListByLength`.
fn word(render: &mut Render<'_>, list: &str, input: &Input<'_>) -> Output {
    let length = input.value_or_option("length");
    let strategy = input.text("strategy")?;
    let strategy = strategy.as_deref().unwrap_or("any-length");
    let wanted = match &length {
        Value::Undefined => None,
        range @ Value::Object(_) => {
            Some((range.get("min").to_number(), range.get("max").to_number()))
        }
        exact => Some((exact.to_number(), exact.to_number())),
    };
    if wanted.is_none() && !matches!(strategy, "shortest" | "longest") {
        return picked(render, list);
    }
    render.charge(words::entries(list).len())?;
    let sized: Vec<(f64, &str)> = words::entries(list)
        .iter()
        .map(|&word| (Value::count(word.chars().count()).to_number(), word))
        .collect();
    let mut found: Vec<&str> = match wanted {
        Some((min, max)) => between(&sized, min, max),
        None => Vec::new(),
    };
    if found.is_empty() {
        found = fallback(&sized, wanted, strategy)?;
    }
    let index = render.rng().below(found.len());
    let word = found.get(index).ok_or(Fail::Faker)?;
    string((*word).to_owned())
}

fn between<'a>(words: &[(f64, &'a str)], min: f64, max: f64) -> Vec<&'a str> {
    let within = words
        .iter()
        .filter(|(length, _)| (min..=max).contains(length));
    within.map(|&(_, word)| word).collect()
}

/// What to pick from when no word has the wanted length.
fn fallback<'a>(
    words: &[(f64, &'a str)],
    wanted: Option<(f64, f64)>,
    strategy: &str,
) -> Result<Vec<&'a str>, Fail> {
    let lengths = words.iter().map(|&(length, _)| length);
    let shortest = lengths.clone().fold(f64::INFINITY, f64::min);
    let longest = lengths.fold(0.0, f64::max);
    Ok(match (strategy, wanted) {
        ("shortest", _) => between(words, shortest, shortest),
        ("longest", _) => between(words, longest, longest),
        ("closest", Some((min, max))) => {
            let offset = (min - shortest).min(longest - max);
            let mut found = between(words, min - offset, min - offset);
            found.extend(between(words, max + offset, max + offset));
            found
        }
        ("any-length", _) => words.iter().map(|&(_, word)| word).collect(),
        _ => return Err(Fail::Faker),
    })
}

/// `count` of what `one` makes, joined.
fn repeated(
    count: usize,
    separator: &str,
    mut one: impl FnMut() -> Result<String, Fail>,
) -> Result<String, Fail> {
    let mut out = String::new();
    for index in 0..count {
        if index > 0 {
            push(&mut out, separator, MAX_OUTPUT)?;
        }
        push(&mut out, &one()?, MAX_OUTPUT)?;
    }
    Ok(out)
}

fn lorem_words(render: &mut Render<'_>, count: &Value) -> Result<String, Fail> {
    let count = input::count(render, count, (3.0, 3.0))?;
    repeated(count, " ", || {
        words::pick(render, "lorem.word").map(str::to_owned)
    })
}

fn sentence(render: &mut Render<'_>, count: &Value) -> Result<String, Fail> {
    let count = match count {
        Value::Undefined => {
            let count = number::integer(render, (3.0, 10.0), 1.0)?;
            Value::Number(count)
        }
        given => given.clone(),
    };
    let words = lorem_words(render, &count)?;
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    Ok(first.into_iter().chain(letters).chain(['.']).collect())
}

fn slug(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let words = lorem_words(render, &input.get(0))?;
    string(super::collection::slugify(&words))
}

fn sentences(
    render: &mut Render<'_>,
    count: &Value,
    default: (f64, f64),
    separator: &str,
) -> Result<String, Fail> {
    let count = input::count(render, count, default)?;
    repeated(count, separator, || sentence(render, &Value::Undefined))
}

fn paragraph(render: &mut Render<'_>, count: &Value) -> Result<String, Fail> {
    sentences(render, count, (3.0, 3.0), " ")
}

fn paragraphs(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let separator = input::text(&input.get(1))?;
    let separator = separator.as_deref().unwrap_or("\n");
    let count = input::count(render, &input.get(0), (3.0, 3.0))?;
    let text = repeated(count, separator, || paragraph(render, &Value::Undefined))?;
    string(text)
}

fn lorem_text(render: &mut Render<'_>, _: &Input<'_>) -> Output {
    let none = Value::Undefined;
    string(match render.rng().below(5) {
        0 => sentence(render, &none)?,
        1 => sentences(render, &none, (2.0, 6.0), " ")?,
        2 => paragraph(render, &none)?,
        3 => {
            let count = input::count(render, &none, (3.0, 3.0))?;
            repeated(count, "\n", || paragraph(render, &none))?
        }
        _ => sentences(render, &none, (1.0, 5.0), "\n")?,
    })
}

/// A word of any class that has one of the wanted length.
fn word_sample(render: &mut Render<'_>, input: &Input<'_>) -> Result<String, Fail> {
    let mut classes = CLASSES;
    render.rng().shuffle(&mut classes);
    for class in classes {
        match word(render, class, input) {
            Ok(value) => return Ok(value.to_text(MAX_OUTPUT)?),
            Err(Fail::Faker) => {}
            Err(fault) => return Err(fault),
        }
    }
    Err(Fail::Faker)
}

fn word_words(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let count = input.value_or_option("count");
    let count = input::count(render, &count, (1.0, 3.0))?;
    let text = repeated(count, " ", || word_sample(render, &Input(&[])))?;
    string(text)
}

/// Half the time from a pattern, each word starting with a capital.
fn dish(render: &mut Render<'_>, _: &Input<'_>) -> Output {
    let list = if render.rng().chance(0.5) {
        "food.dish_pattern"
    } else {
        "food.dish"
    };
    let name = picked(render, list)?.to_text(MAX_OUTPUT)?;
    let capitalized = name.split(' ').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(char::to_uppercase);
        first.into_iter().flatten().chain(letters).collect()
    });
    string(capitalized.collect::<Vec<String>>().join(" "))
}

fn branch(render: &mut Render<'_>, _: &Input<'_>) -> Output {
    let noun = words::pick(render, "hacker.noun")?.replacen(' ', "-", 1);
    let verb = words::pick(render, "hacker.verb")?.replacen(' ', "-", 1);
    string(format!("{noun}-{verb}"))
}

fn sha(render: &mut Render<'_>, length: f64) -> Result<String, Fail> {
    let length = input::bounded(render, length)?;
    Ok(number::chars(render, &number::HEX[..16], length))
}

/// `Sun Dec 31 23:59:59 2026 +0100`, in a day before the reference date.
fn commit_date(render: &mut Render<'_>, input: &Input<'_>) -> Result<String, Fail> {
    let now = date::reference(input)?;
    let time = date::random(render, now - date::DAY, now - 1000.0)?;
    let zone = number::integer(render, (-11.0, 12.0), 1.0)?;
    let sign = if zone < 0.0 { '-' } else { '+' };
    let shown = date::utc(time, "%a %b %-d %H:%M:%S %Y").ok_or(Fail::Faker)?;
    Ok(format!("{shown} {sign}{:02}00", zone.abs()))
}

fn commit_entry(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let merge = match input.option("merge") {
        Value::Undefined => render.rng().chance(0.2),
        merge => merge.truthy(),
    };
    let end = match input.text("eol")?.as_deref() {
        Some("LF") => "\n",
        _ => "\r\n",
    };
    let mut lines = vec![format!("commit {}", sha(render, 40.0)?)];
    if merge {
        let (first, second) = (sha(render, 7.0)?, sha(render, 7.0)?);
        lines.push(format!("Merge: {first} {second}"));
    }
    let first = Value::string(words::pick(render, "person.first_name.female")?);
    let last = Value::string(words::pick(render, "person.last_name.generic")?);
    let named = object([("firstName", first), ("lastName", last)]);
    let named = [named];
    let full = method(render, "person.fullName", &named)?;
    let user = method(render, "internet.username", &named)?;
    let email = method(render, "internet.email", &named)?;
    let author = if render.rng().chance(0.5) { full } else { user };
    let author = author.replace(['<', '>', '\n'], "");
    let author = author.trim_matches(['.', ',', ':', ';', '"', '\\', '\'']);
    lines.push(format!("Author: {author} <{email}>"));
    lines.push(format!("Date: {}", commit_date(render, input)?));
    let message = expand(
        render,
        "{{hacker.verb}} {{hacker.adjective}} {{hacker.noun}}",
    )?;
    lines.extend([
        String::new(),
        format!("{}{message}", "\u{a0}".repeat(4)),
        String::new(),
    ]);
    string(lines.join(end))
}

/// The text another method gives.
fn method(render: &mut Render<'_>, name: &str, values: &[Value]) -> Result<String, Fail> {
    match lookup(name) {
        Some(Method::Code(generator)) => {
            Ok(generator(render, &Input(values))?.to_text(MAX_OUTPUT)?)
        }
        _ => Err(Fail::Template(Error::new(format!("{name} is missing")))),
    }
}
