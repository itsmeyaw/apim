//! `image.*`.

use super::input::{self, Input};
use super::{Fail, Generator, Output, Render, Value, number, string, text};
use crate::template::helpers::base64;

pub(super) fn find(method: &str) -> Option<Generator> {
    Some(match method {
        "avatar" => |render, _| {
            if render.rng().chance(0.5) {
                portrait(render, &Input(&[]))
            } else {
                github_avatar(render)
            }
        },
        "avatarGitHub" => |render, _| github_avatar(render),
        "personPortrait" => portrait,
        "avatarLegacy" => |render, _| {
            let number = number::integer(render, (0.0, 1249.0), 1.0)?;
            string(format!(
                "https://cloudflare-ipfs.com/ipfs/Qmd3W5DuhgHirLHGVixi6V76LhCkZUz6pnFt5AJBiyvHye/avatar/{number}.jpg"
            ))
        },
        "url" => |render, input| {
            if render.rng().chance(0.5) {
                lorem_flickr(render, input)
            } else {
                let (width, height) = size(render, input, 3999.0)?;
                picsum(render, &width, &height, false, 0.0)
            }
        },
        "urlLoremFlickr" => lorem_flickr,
        "urlPicsumPhotos" => |render, input| {
            let (width, height) = size(render, input, 3999.0)?;
            let grayscale = match input.option("grayscale") {
                Value::Undefined => render.rng().chance(0.5),
                value => value.truthy(),
            };
            let blur = match input.option("blur") {
                Value::Undefined => number::integer(render, (0.0, 10.0), 1.0)?,
                value => value.to_number(),
            };
            picsum(render, &width, &height, grayscale, blur)
        },
        "urlPlaceholder" => placeholder,
        "dataUri" => data_uri,
        _ => return None,
    })
}

fn one_of(render: &mut Render<'_>, items: &[&str]) -> Result<String, Fail> {
    let index = render.rng().below(items.len());
    Ok(items.get(index).ok_or(Fail::Faker)?.to_string())
}

fn github_avatar(render: &mut Render<'_>) -> Output {
    let number = number::integer(render, (0.0, 100_000_000.0), 1.0)?;
    string(format!("https://avatars.githubusercontent.com/u/{number}"))
}

fn portrait(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let sex = match input.text("sex")? {
        Some(sex) => sex,
        None if render.rng().chance(0.5) => "female".to_owned(),
        None => "male".to_owned(),
    };
    let size = input.text("size")?.unwrap_or_else(|| "512".to_owned());
    let number = number::integer(render, (0.0, 99.0), 1.0)?;
    let base = "https://cdn.jsdelivr.net/gh/faker-js/assets-person-portrait";
    string(format!("{base}/{sex}/{size}/{number}.jpg"))
}

/// The `width` or `height` option, or a random one up to `max`.
fn side(render: &mut Render<'_>, input: &Input<'_>, key: &str, max: f64) -> Result<String, Fail> {
    match input.text(key)? {
        Some(side) => Ok(side),
        None => Ok(number::integer(render, (1.0, max), 1.0)?.to_string()),
    }
}

fn size(render: &mut Render<'_>, input: &Input<'_>, max: f64) -> Result<(String, String), Fail> {
    let width = side(render, input, "width", max)?;
    Ok((width, side(render, input, "height", max)?))
}

fn lorem_flickr(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (width, height) = size(render, input, 3999.0)?;
    let category = match input.text("category")? {
        Some(category) => format!("/{category}"),
        None => String::new(),
    };
    let lock = number::integer(render, (0.0, 9_007_199_254_740_991.0), 1.0)?;
    string(format!(
        "https://loremflickr.com/{width}/{height}{category}?lock={lock}"
    ))
}

fn picsum(
    render: &mut Render<'_>,
    width: &str,
    height: &str,
    grayscale: bool,
    blur: f64,
) -> Output {
    let length = number::integer(render, (5.0, 10.0), 1.0)?;
    let length = input::bounded(render, length)?;
    let letters = [number::DIGITS, number::LOWER, number::UPPER].concat();
    let seed = number::chars(render, &letters, length);
    let mut query = Vec::new();
    if grayscale {
        query.push("grayscale".to_owned());
    }
    if (1.0..=10.0).contains(&blur) {
        query.push(format!("blur={blur}"));
    }
    let mark = if query.is_empty() { "" } else { "?" };
    let query = query.join("&");
    string(format!(
        "https://picsum.photos/seed/{seed}/{width}/{height}{mark}{query}"
    ))
}

/// Percent encoding as `encodeURIComponent` does it.
fn uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let hex = |half: u8| char::from_digit(half.into(), 16).map(|digit| digit.to_ascii_uppercase());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.extend([hex(byte >> 4), hex(byte & 15)].into_iter().flatten());
        }
    }
    out
}

fn placeholder(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (width, height) = size(render, input, 3500.0)?;
    let color = |render: &mut Render<'_>, key| {
        let random = || number::chars(render, number::HEX, 6).to_ascii_lowercase();
        Ok::<_, Fail>(input.text(key)?.unwrap_or_else(random))
    };
    let background = color(render, "backgroundColor")?;
    let foreground = color(render, "textColor")?;
    let format = match input.text("format")? {
        Some(format) => format,
        None => one_of(render, &["gif", "jpeg", "jpg", "png", "webp"])?,
    };
    let text = if let Some(text) = input.text("text")? {
        text
    } else {
        let words = "{{lorem.word}} {{lorem.word}} {{lorem.word}}";
        text::expand(render, words)?
    };
    let text = uri_component(&text);
    string(format!(
        "https://via.placeholder.com/{width}x{height}/{background}/{foreground}.{format}?text={text}"
    ))
}

fn data_uri(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (width, height) = size(render, input, 3999.0)?;
    let color = match input.text("color")? {
        Some(color) => color,
        None => format!(
            "#{}",
            number::chars(render, number::HEX, 6).to_ascii_lowercase()
        ),
    };
    let kind = match input.text("type")? {
        Some(kind) => kind,
        None => one_of(render, &["svg-uri", "svg-base64"])?,
    };
    let half = |side: &str| Value::string(side).to_number() / 2.0;
    let (x, y) = (half(&width), half(&height));
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" baseProfile="full" width="{width}" height="{height}"><rect width="100%" height="100%" fill="{color}"/><text x="{x}" y="{y}" font-size="20" alignment-baseline="middle" text-anchor="middle" fill="white">{width}x{height}</text></svg>"#
    );
    string(if kind == "svg-uri" {
        format!("data:image/svg+xml;charset=UTF-8,{}", uri_component(&svg))
    } else {
        format!("data:image/svg+xml;base64,{}", base64(&svg, false))
    })
}
