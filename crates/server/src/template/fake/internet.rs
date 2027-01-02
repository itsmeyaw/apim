//! `internet.*`.

use super::collection::{slugify, unaccented};
use super::input::{self, Input};
use super::{
    Error, Fail, Generator, MAX_OUTPUT, Output, Render, Value, date, number, string, text, words,
};
use crate::template::helpers::{base64, uuid};

const STATUS_TYPES: [&str; 5] = [
    "informational",
    "success",
    "redirection",
    "clientError",
    "serverError",
];
const EMOJI_TYPES: [&str; 10] = [
    "smiley", "body", "person", "nature", "food", "travel", "activity", "object", "symbol", "flag",
];

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "internet.email" => |render, input| {
            let provider = match input.text("provider")? {
                Some(provider) => provider,
                None => words::pick(render, "internet.free_email")?.to_owned(),
            };
            email(render, input, &provider)
        },
        "internet.exampleEmail" => |render, input| {
            let provider = words::pick(render, "internet.example_email")?;
            email(render, input, provider)
        },
        "internet.userName" | "internet.username" => {
            |render, input| string(username(render, input)?)
        }
        "internet.displayName" => display_name,
        "internet.protocol" => |render, _| one_of(render, &["http", "https"]),
        "internet.httpMethod" => {
            |render, _| one_of(render, &["GET", "POST", "PUT", "DELETE", "PATCH"])
        }
        "internet.httpStatusCode" => status_code,
        "internet.url" => url,
        "internet.domainName" => |render, _| string(domain_name(render)?),
        "internet.domainWord" => |render, _| string(domain_word(render)?),
        "internet.ip" => |render, _| {
            if render.rng().chance(0.5) {
                string(ipv4(render, 0, 0))
            } else {
                string(ipv6(render))
            }
        },
        "internet.ipv4" => ipv4_in,
        "internet.ipv6" => |render, _| string(ipv6(render)),
        "internet.port" => {
            |render, _| number::integer(render, (0.0, 65535.0), 1.0).map(Value::Number)
        }
        "internet.color" => web_color,
        "internet.mac" => mac,
        "internet.password" => password,
        "internet.emoji" => emoji,
        "internet.jwt" => jwt,
        _ => return None,
    })
}

fn one_of(render: &mut Render<'_>, items: &[&str]) -> Output {
    let index = render.rng().below(items.len());
    string(items.get(index).ok_or(Fail::Faker)?.to_string())
}

/// The option `key`, or a random name of the list.
fn name_part(
    render: &mut Render<'_>,
    input: &Input<'_>,
    key: &str,
    list: &str,
) -> Result<String, Fail> {
    match input.text(key)? {
        Some(name) => Ok(name),
        None => Ok(words::pick(render, list)?.to_owned()),
    }
}

fn names(render: &mut Render<'_>, input: &Input<'_>) -> Result<(String, String), Fail> {
    let first = name_part(render, input, "firstName", "person.first_name.generic")?;
    let last = name_part(render, input, "lastName", "person.last_name.generic")?;
    Ok((first, last))
}

/// `first.last`, with or without a number, in plain ASCII.
fn username(render: &mut Render<'_>, input: &Input<'_>) -> Result<String, Fail> {
    let had_last = !matches!(input.option("lastName"), Value::Undefined);
    let (first, last) = names(render, input)?;
    let separator = if render.rng().chance(0.5) { '.' } else { '_' };
    let number = number::integer(render, (0.0, 99.0), 1.0)?;
    let name = match render.rng().below(if had_last { 2 } else { 3 }) {
        0 => format!("{first}{separator}{last}{number}"),
        1 => format!("{first}{separator}{last}"),
        _ => format!("{first}{number}"),
    };
    render.charge(name.len())?;
    let mut out = String::new();
    for c in name.chars().map(unaccented) {
        match c {
            // With the marks that accents decompose into.
            '\'' | ' ' | '\u{300}'..='\u{36f}' => {}
            c if c.is_ascii() => out.push(c),
            // Other letters become their number in base 36.
            c => out += &base36(u32::from(c)),
        }
    }
    Ok(out)
}

fn base36(mut number: u32) -> String {
    let mut digits = Vec::new();
    while number > 0 {
        digits.extend(char::from_digit(number % 36, 36));
        number /= 36;
    }
    digits.into_iter().rev().collect()
}

fn email(render: &mut Render<'_>, input: &Input<'_>, provider: &str) -> Output {
    let name = username(render, input)?;
    let allowed = |c: &char| c.is_ascii_alphanumeric() || "._+-".contains(*c);
    let mut local: String = name.chars().filter(allowed).take(50).collect();
    if input.flag("allowSpecialCharacters", false) {
        let marks = ['.', '_', '-'];
        let specials: Vec<char> = ".!#$%&'*+-/=?^_`{|}~".chars().collect();
        let mark = marks[render.rng().below(marks.len())];
        let special = specials.get(render.rng().below(specials.len()));
        if let Some(&special) = special {
            local = local.replacen(mark, &special.to_string(), 1);
        }
    }
    while local.contains("..") {
        local = local.replace("..", ".");
    }
    let local = local.strip_prefix('.').unwrap_or(&local);
    let local = local.strip_suffix('.').unwrap_or(local);
    string(format!("{local}@{provider}"))
}

fn display_name(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (first, last) = names(render, input)?;
    let separator = if render.rng().chance(0.5) { '.' } else { '_' };
    let number = number::integer(render, (0.0, 99.0), 1.0)?;
    let name = match render.rng().below(3) {
        0 => format!("{first}{number}"),
        1 => format!("{first}{separator}{last}"),
        _ => format!("{first}{separator}{last}{number}"),
    };
    string(name.replace(['\'', ' '], ""))
}

fn status_code(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let kind = chosen_type(render, input, &STATUS_TYPES)?;
    let code = words::pick(render, &format!("internet.http_status_code.{kind}"))?;
    let code = code.parse().map_err(|_damaged_list| Fail::Faker)?;
    Ok(Value::Number(code))
}

/// One of the `types` option, or else of all.
fn chosen_type(render: &mut Render<'_>, input: &Input<'_>, all: &[&str]) -> Result<String, Fail> {
    if let Value::Array(types) = input.option("types") {
        let index = render.rng().below(types.items.len());
        let kind = types.items.get(index).ok_or(Fail::Faker)?;
        return Ok(kind.to_text(MAX_OUTPUT)?);
    }
    let kind = all.get(render.rng().below(all.len()));
    Ok(kind.ok_or(Fail::Faker)?.to_string())
}

fn emoji(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let kind = chosen_type(render, input, &EMOJI_TYPES)?;
    let emoji = words::pick(render, &format!("internet.emoji.{kind}"))?;
    string(emoji.to_owned())
}

/// A word usable in a domain, or else random letters.
fn domain_part(render: &mut Render<'_>, list: &str) -> Result<String, Fail> {
    let usable = |slug: &str| {
        slug.len() > 1
            && slug.starts_with(|c: char| c.is_ascii_alphabetic())
            && slug.ends_with(|c: char| c.is_ascii_alphabetic())
            && slug.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    };
    for list in [list, "lorem.word"] {
        let slug = slugify(words::pick(render, list)?);
        if usable(&slug) {
            return Ok(slug);
        }
    }
    let length = number::integer(render, (4.0, 8.0), 1.0)?;
    let length = input::bounded(render, length)?;
    Ok(number::chars(render, number::LOWER, length))
}

fn domain_word(render: &mut Render<'_>) -> Result<String, Fail> {
    let first = domain_part(render, "word.adjective")?;
    let second = domain_part(render, "word.noun")?;
    Ok(format!("{first}-{second}").to_lowercase())
}

fn domain_name(render: &mut Render<'_>) -> Result<String, Fail> {
    let word = domain_word(render)?;
    let suffix = words::pick(render, "internet.domainSuffix")?;
    Ok(format!("{word}.{suffix}"))
}

fn url(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let slash = match input.option("appendSlash") {
        Value::Undefined => render.rng().chance(0.5),
        slash => slash.truthy(),
    };
    let protocol = input.text("protocol")?;
    let protocol = protocol.as_deref().unwrap_or("https");
    let domain = domain_name(render)?;
    let slash = if slash { "/" } else { "" };
    string(format!("{protocol}://{domain}{slash}"))
}

/// An address whose bits under `mask` are those of `network`.
fn ipv4(render: &mut Render<'_>, network: u32, kept: u32) -> String {
    let [a, b, c, d, ..] = render.rng().next().to_be_bytes();
    let host = u32::from_be_bytes([a, b, c, d]);
    let mask = u32::MAX.checked_shr(kept).unwrap_or(0);
    let [a, b, c, d] = (network & !mask | host & mask).to_be_bytes();
    format!("{a}.{b}.{c}.{d}")
}

/// `a.b.c.d/n`
fn cidr(block: &str) -> Option<(u32, u32)> {
    let (address, bits) = block.split_once('/')?;
    let address: std::net::Ipv4Addr = address.parse().ok()?;
    Some((address.to_bits(), bits.parse().ok()?))
}

fn ipv4_in(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let given = input.text("cidrBlock")?;
    let block = match &given {
        Some(block) => block.as_str(),
        None => named_block(input.text("network")?.as_deref().unwrap_or("any"))?,
    };
    let (network, kept) = cidr(block).ok_or(Fail::Faker)?;
    string(ipv4(render, network, kept))
}

fn named_block(network: &str) -> Result<&'static str, Fail> {
    Ok(match network {
        "any" => "0.0.0.0/0",
        "loopback" => "127.0.0.0/8",
        "private-a" => "10.0.0.0/8",
        "private-b" => "172.16.0.0/12",
        "private-c" => "192.168.0.0/16",
        "test-net-1" => "192.0.2.0/24",
        "test-net-2" => "198.51.100.0/24",
        "test-net-3" => "203.0.113.0/24",
        "link-local" => "169.254.0.0/16",
        "multicast" => "224.0.0.0/4",
        _ => return Err(Fail::Faker),
    })
}

fn ipv6(render: &mut Render<'_>) -> String {
    let group = |_| number::chars(render, &number::HEX[..16], 4);
    (0..8).map(group).collect::<Vec<_>>().join(":")
}

fn web_color(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let mut color = Vec::new();
    for key in ["redBase", "greenBase", "blueBase"] {
        let base = input.number(key, 0.0);
        let value = number::integer(render, (0.0, 256.0), 1.0)?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "`as` saturates"
        )]
        let value = f64::midpoint(value, base).floor() as u32;
        color.push(format!("{value:02x}"));
    }
    string(format!("#{}", color.concat()))
}

fn mac(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let separator = input::text(&input.value_or_option("separator"))?;
    let given = separator
        .as_deref()
        .filter(|given| matches!(*given, "-" | ""));
    let separator = given.unwrap_or(":");
    let pairs: Vec<String> = (0..6)
        .map(|_| number::chars(render, &number::HEX[..16], 2))
        .collect();
    string(pairs.join(separator))
}

fn password(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    if !matches!(input.option("pattern"), Value::Undefined) {
        return Err(Fail::Template(Error::new(
            "the password pattern must be a regular expression, which a Template cannot give",
        )));
    }
    let length = input::bounded(render, input.number("length", 15.0))?;
    // The characters to choose from are made again for each one.
    render.ask(length * 7)?;
    let memorable = input.flag("memorable", false);
    let mut password = input.text("prefix")?.unwrap_or_default();
    let vowel = |c: char| "aeiouAEIOU".contains(c);
    let consonant = |c: char| c.is_ascii_alphabetic() && !vowel(c);
    let mut size = password.chars().count();
    while size < length {
        render.step()?;
        let after_consonant = password.chars().next_back().is_some_and(consonant);
        let set: String = ('!'..='~')
            .map(|c| if memorable { c.to_ascii_lowercase() } else { c })
            .filter(|&c| match (memorable, after_consonant) {
                (false, _) => c.is_ascii_alphanumeric() || c == '_',
                (true, true) => vowel(c),
                (true, false) => consonant(c),
            })
            .collect();
        password += &number::chars(render, &set, 1);
        size += 1;
    }
    string(password)
}

/// The `header` or `payload` given, as JSON.
fn json(value: &Value) -> Result<String, Fail> {
    Ok(value.to_json(0, MAX_OUTPUT)?.unwrap_or_default())
}

fn jwt(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let now = date::reference(input)?;
    let header = match input.option("header") {
        Value::Undefined => {
            let algorithm = words::pick(render, "internet.jwtAlgorithm")?;
            format!(r#"{{"alg":"{algorithm}","typ":"JWT"}}"#)
        }
        header => json(&header)?,
    };
    let payload = match input.option("payload") {
        Value::Undefined => claims(render, now)?,
        payload => json(&payload)?,
    };
    let letters = [number::DIGITS, number::LOWER, number::UPPER].concat();
    let signature = number::chars(render, &letters, 64);
    let header = base64(&header, true);
    let payload = base64(&payload, true);
    string(format!("{header}.{payload}.{signature}"))
}

fn claims(render: &mut Render<'_>, now: f64) -> Result<String, Fail> {
    let year = 365.0 * date::DAY;
    let seconds = |time: f64| (time / 1000.0).round();
    let issued = date::random(render, now - date::DAY, now - 1000.0)?;
    let expires = date::random(render, issued + 1000.0, issued + date::DAY)?;
    let not_before = date::random(render, now - year, now + year)?;
    let company = words::pick(render, "company.name")?;
    let company = text::expand(render, company)?;
    let [subject, audience, id] = [(); 3].map(|()| uuid(render));
    let claims = serde_json::json!({
        "iat": seconds(issued),
        "exp": seconds(expires),
        "nbf": seconds(not_before),
        "iss": company,
        "sub": subject,
        "aud": audience,
        "jti": id,
    });
    // As `JSON.stringify` writes a whole number.
    Ok(claims.to_string().replace(".0,", ","))
}
