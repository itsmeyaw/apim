//! `color.*`. Numbers come as an array, or as CSS or bits with `format`.

use super::input::Input;
use super::{Fail, Generator, Output, Render, Value, number, string};

const FUNCTIONS: [&str; 9] = [
    "rgb", "rgba", "hsl", "hsla", "hwb", "cmyk", "lab", "lch", "color",
];
const SPACES: [&str; 5] = ["sRGB", "display-p3", "rec2020", "a98-rgb", "prophoto-rgb"];

pub(super) fn find(method: &str) -> Option<Generator> {
    Some(match method {
        "cssSupportedFunction" => |render, _| one_of(render, &FUNCTIONS),
        "cssSupportedSpace" => |render, _| one_of(render, &SPACES),
        "rgb" => rgb,
        "cmyk" => |render, input| {
            let values = fractions(render, 4, 0.01)?;
            formatted(input, values, "decimal", "cmyk")
        },
        "hsl" => |render, input| {
            let alpha = input.flag("includeAlpha", false);
            let mut values = vec![degrees(render)?];
            values.extend(fractions(render, if alpha { 3 } else { 2 }, 0.01)?);
            formatted(input, values, "decimal", if alpha { "hsla" } else { "hsl" })
        },
        "hwb" => |render, input| {
            let mut values = vec![degrees(render)?];
            values.extend(fractions(render, 2, 0.01)?);
            formatted(input, values, "decimal", "hwb")
        },
        "lab" => |render, input| {
            let mut values = fractions(render, 1, 0.000_001)?;
            for _ in 0..2 {
                values.push(number::rounded(render, (-100.0, 100.0), 0.0001)?);
            }
            formatted(input, values, "decimal", "lab")
        },
        "lch" => |render, input| {
            let mut values = fractions(render, 1, 0.000_001)?;
            for _ in 0..2 {
                values.push(number::rounded(render, (0.0, 230.0), 0.1)?);
            }
            formatted(input, values, "decimal", "lch")
        },
        "colorByCSSColorSpace" => |render, input| {
            let values = fractions(render, 3, 0.0001)?;
            formatted(input, values, "decimal", "color")
        },
        _ => return None,
    })
}

fn one_of(render: &mut Render<'_>, items: &[&str]) -> Output {
    let index = render.rng().below(items.len());
    string(items.get(index).ok_or(Fail::Faker)?.to_string())
}

fn degrees(render: &mut Render<'_>) -> Result<f64, Fail> {
    number::integer(render, (0.0, 360.0), 1.0)
}

/// `count` numbers from 0 to 1.
fn fractions(render: &mut Render<'_>, count: usize, step: f64) -> Result<Vec<f64>, Fail> {
    (0..count)
        .map(|_| number::rounded(render, (0.0, 1.0), step))
        .collect()
}

fn rgb(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let format = input.text("format")?;
    let format = format.as_deref().unwrap_or("hex");
    let alpha = input.flag("includeAlpha", false);
    if format == "hex" {
        let mut digits = number::chars(render, number::HEX, if alpha { 8 } else { 6 });
        match input.text("casing")?.as_deref() {
            Some("upper") => digits.make_ascii_uppercase(),
            Some("mixed") => {}
            _ => digits.make_ascii_lowercase(),
        }
        let prefix = input.text("prefix")?;
        return string(prefix.unwrap_or_else(|| "#".to_owned()) + &digits);
    }
    let mut values = Vec::new();
    for _ in 0..3 {
        values.push(number::integer(render, (0.0, 255.0), 1.0)?);
    }
    if alpha {
        values.push(number::rounded(render, (0.0, 1.0), 0.01)?);
    }
    formatted(input, values, "hex", if alpha { "rgba" } else { "rgb" })
}

/// `format` is `decimal`, `css` or `binary`.
fn formatted(input: &Input<'_>, values: Vec<f64>, default: &str, function: &str) -> Output {
    let format = input.text("format")?;
    match format.as_deref().unwrap_or(default) {
        "decimal" => {
            let values = values.into_iter().map(Value::Number).collect();
            Ok(Value::array(values)?)
        }
        "css" => {
            let space = input.text("space")?;
            string(css(&values, function, space.as_deref().unwrap_or("sRGB")))
        }
        "binary" => string(binary(&values)),
        _ => Ok(Value::Undefined),
    }
}

fn css(values: &[f64], function: &str, space: &str) -> String {
    let value = |index: usize| values.get(index).copied().unwrap_or_default();
    let percent = |index| (value(index) * 100.0).round();
    let (a, b, c) = (value(0), value(1), value(2));
    match function {
        "rgb" => format!("rgb({a}, {b}, {c})"),
        "rgba" => format!("rgba({a}, {b}, {c}, {})", value(3)),
        "color" => format!("color({space} {a} {b} {c})"),
        "cmyk" => {
            let [cyan, magenta, yellow, key] = [0, 1, 2, 3].map(percent);
            format!("cmyk({cyan}%, {magenta}%, {yellow}%, {key}%)")
        }
        "hsl" => format!("hsl({a}deg {}% {}%)", percent(1), percent(2)),
        "hsla" => {
            let (saturation, lightness, alpha) = (percent(1), percent(2), percent(3));
            format!("hsl({a}deg {saturation}% {lightness}% / {alpha})")
        }
        "hwb" => format!("hwb({a} {}% {}%)", percent(1), percent(2)),
        _ => format!("{function}({}% {b} {c})", percent(0)),
    }
}

/// Each number in 8 bits, and one with a fraction as a 32 bit float.
fn binary(values: &[f64]) -> String {
    let bits = values.iter().map(|&value| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "colour values are small"
        )]
        if value.fract() == 0.0 {
            format!("{:08b}", value as i64 as u32)
        } else {
            let bytes = (value as f32).to_be_bytes();
            bytes.map(|byte| format!("{byte:08b}")).concat()
        }
    });
    bits.collect::<Vec<_>>().join(" ")
}
