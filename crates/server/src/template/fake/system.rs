//! `system.*` that is more than a pick from a list.

use super::input::{self, Input};
use super::{Error, Fail, Generator, Output, Render, Value, number, string, text, words};
use crate::template::MAX_OUTPUT;
use crate::template::value::push;

const COMMON_MIME_TYPES: [&str; 9] = [
    "application/pdf",
    "audio/mpeg",
    "audio/wav",
    "image/png",
    "image/jpeg",
    "image/gif",
    "video/mp4",
    "video/mpeg",
    "text/html",
];
const SCHEMAS: [(&str, char); 4] = [("index", 'o'), ("slot", 's'), ("mac", 'x'), ("pci", 'p')];

pub(super) fn find(method: &str) -> Option<Generator> {
    Some(match method {
        "mimeType" => |render, _| {
            let line = words::pick(render, "system.mime_type")?;
            string(line.split(' ').next().unwrap_or(line).to_owned())
        },
        "commonFileType" => |render, _| {
            let types = ["video", "audio", "image", "text", "application"];
            let index = render.rng().below(types.len());
            string(types[index].to_owned())
        },
        "commonFileExt" => |render, _| string(common_extension(render)?.to_owned()),
        "fileType" => |render, _| {
            let types = words::entries("system.mime_type").iter();
            let mut types: Vec<&str> = types
                .filter_map(|line| line.split_once('/'))
                .map(|(kind, _)| kind)
                .collect();
            types.dedup();
            let index = render.rng().below(types.len());
            string(types.get(index).ok_or(Fail::Faker)?.to_string())
        },
        "fileExt" => |render, input| match input::text(&input.get(0))? {
            Some(mime_type) => string(extension_of(render, &mime_type)?.to_owned()),
            None => string(extension(render)?.to_owned()),
        },
        "fileName" => file_name,
        "commonFileName" => |render, input| {
            let name = base_name(render)?;
            let extension = match input::text(&input.get(0))?.filter(|given| !given.is_empty()) {
                Some(extension) => extension,
                None => common_extension(render)?.to_owned(),
            };
            string(format!("{name}.{extension}"))
        },
        "filePath" => |render, _| {
            let folder = words::pick(render, "system.directoryPath")?;
            let name = base_name(render)?;
            let extension = extension(render)?;
            string(format!("{folder}/{name}.{extension}"))
        },
        "semver" => |render, _| {
            let mut part = |max| number::integer(render, (0.0, max), 1.0);
            let (major, minor, patch) = (part(9.0)?, part(20.0)?, part(20.0)?);
            string(format!("{major}.{minor}.{patch}"))
        },
        "networkInterface" => network_interface,
        "cron" => cron,
        _ => return None,
    })
}

fn extensions() -> impl Iterator<Item = &'static str> {
    let lines = words::entries("system.mime_type").iter();
    lines.flat_map(|line| line.split(' ').skip(1))
}

fn extension(render: &mut Render<'_>) -> Result<&'static str, Fail> {
    render.charge(words::entries("system.mime_type").len())?;
    let all: Vec<&str> = extensions().collect();
    let index = render.rng().below(all.len());
    all.get(index).copied().ok_or(Fail::Faker)
}

fn extension_of(render: &mut Render<'_>, mime_type: &str) -> Result<&'static str, Fail> {
    let mut lines = words::entries("system.mime_type").iter();
    let line = lines.find(|line| line.split(' ').next() == Some(mime_type));
    // JavaScript fails on the missing type.
    let line = line.ok_or_else(|| Fail::Template(Error::new("unknown MIME type")))?;
    let all: Vec<&str> = line.split(' ').skip(1).collect();
    let index = render.rng().below(all.len());
    all.get(index).copied().ok_or(Fail::Faker)
}

fn common_extension(render: &mut Render<'_>) -> Result<&'static str, Fail> {
    let index = render.rng().below(COMMON_MIME_TYPES.len());
    extension_of(render, COMMON_MIME_TYPES[index])
}

/// One to three words, joined with `_`.
fn base_name(render: &mut Render<'_>) -> Result<String, Fail> {
    let words = text::expand(render, "{{word.words}}")?.to_lowercase();
    let name = words.chars();
    let name = name.map(|c| if c.is_ascii_alphanumeric() { c } else { '_' });
    Ok(name.collect())
}

fn file_name(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let count = input::count(render, &input.option("extensionCount"), (1.0, 1.0))?;
    // All extensions are listed again for each one.
    render.ask(count * 28)?;
    let mut name = base_name(render)?;
    for _ in 0..count {
        push(&mut name, ".", MAX_OUTPUT)?;
        push(&mut name, extension(render)?, MAX_OUTPUT)?;
    }
    string(name)
}

fn digit(render: &mut Render<'_>) -> String {
    number::digits(render, 1)
}

/// `f1` or `d1`, half the time.
fn maybe(render: &mut Render<'_>, letter: char) -> String {
    if render.rng().chance(0.5) {
        format!("{letter}{}", digit(render))
    } else {
        String::new()
    }
}

/// Such as `enp2s0f1`.
fn network_interface(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let kind = match input.text("interfaceType")? {
        Some(kind) => kind,
        None => ["en", "wl", "ww"][render.rng().below(3)].to_owned(),
    };
    let schema = match input.text("interfaceSchema")? {
        Some(name) => {
            let found = SCHEMAS.iter().find(|(schema, _)| *schema == name);
            *found.ok_or(Fail::Faker)?
        }
        None => SCHEMAS[render.rng().below(SCHEMAS.len())],
    };
    let mut prefix = String::new();
    let suffix = match schema.0 {
        "index" => digit(render),
        "slot" => digit(render) + &maybe(render, 'f') + &maybe(render, 'd'),
        "mac" => number::chars(render, &number::HEX[..16], 12),
        _ => {
            prefix = maybe(render, 'P');
            let slot = format!("{}s{}", digit(render), digit(render));
            slot + &maybe(render, 'f') + &maybe(render, 'd')
        }
    };
    string(format!("{prefix}{kind}{}{suffix}", schema.1))
}

/// A number from `min` to `max`, or one of `others`.
fn field(render: &mut Render<'_>, (min, max): (f64, f64), others: &[&str]) -> Result<String, Fail> {
    let number = number::integer(render, (min, max), 1.0)?.to_string();
    let index = render.rng().below(others.len() + 1);
    Ok(others.get(index).map_or(number, |&other| other.to_owned()))
}

fn cron(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let days = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    let day = days[render.rng().below(days.len())];
    let mut fields = vec![
        field(render, (0.0, 59.0), &["*"])?,
        field(render, (0.0, 23.0), &["*"])?,
        field(render, (1.0, 31.0), &["*", "?"])?,
        field(render, (1.0, 12.0), &["*"])?,
        field(render, (0.0, 6.0), &[day, "*", "?"])?,
    ];
    let year = field(render, (1970.0, 2099.0), &["*"])?;
    if input.flag("includeYear", false) {
        fields.push(year);
    }
    if input.flag("includeNonStandard", false) && render.rng().chance(0.5) {
        let words = [
            "@annually",
            "@daily",
            "@hourly",
            "@monthly",
            "@reboot",
            "@weekly",
            "@yearly",
        ];
        let index = render.rng().below(words.len());
        return Ok(Value::string(words[index]));
    }
    string(fields.join(" "))
}
