//! `person.*` and `phone.*`.

use super::collection::{credit_card, replace_digits};
use super::input::{self, Input};
use super::{Fail, Generator, Output, Render, Value, string, text, words};

const SEXES: [&str; 2] = ["female", "male"];

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "person.firstName" => |render, input| {
            let sex = input::text(&input.get(0))?;
            string(by_sex(render, "person.first_name", sex.as_deref())?.to_owned())
        },
        "person.middleName" => |render, input| {
            let sex = input::text(&input.get(0))?;
            string(by_sex(render, "person.middle_name", sex.as_deref())?.to_owned())
        },
        "person.prefix" => |render, input| {
            let sex = input::text(&input.get(0))?;
            string(by_sex(render, "person.prefix", sex.as_deref())?.to_owned())
        },
        "person.lastName" => |render, _| string(last_name(render)?),
        "person.fullName" => full_name,
        "person.sexType" => |render, _| string(sex(render).to_owned()),
        "phone.number" => phone_number,
        "phone.imei" => |render, _| string(credit_card(render, "##-######-######-L", "#")?),
        _ => return None,
    })
}

fn sex(render: &mut Render<'_>) -> &'static str {
    SEXES[render.rng().below(SEXES.len())]
}

/// A name of the sex, or of either.
fn by_sex(render: &mut Render<'_>, list: &str, wanted: Option<&str>) -> Result<&'static str, Fail> {
    let sex = wanted.filter(|sex| matches!(*sex, "female" | "male"));
    let kind = sex.unwrap_or("generic");
    words::pick(render, &format!("{list}.{kind}"))
}

fn last_name(render: &mut Render<'_>) -> Result<String, Fail> {
    let pattern = words::pick(render, "person.last_name_pattern")?;
    text::expand(render, pattern)
}

fn full_name(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let sex = match input.text("sex")? {
        Some(sex) => sex,
        None => sex(render).to_owned(),
    };
    let sex = Some(sex.as_str());
    let first = match input.text("firstName")? {
        Some(first) => first,
        None => by_sex(render, "person.first_name", sex)?.to_owned(),
    };
    let last = match input.text("lastName")? {
        Some(last) => last,
        None => last_name(render)?,
    };
    let pattern = words::pick(render, "person.full_name_pattern")?;
    let name = pattern
        .replace("{{person.prefix}}", by_sex(render, "person.prefix", sex)?)
        .replace("{{person.suffix}}", words::pick(render, "person.suffix")?);
    // Last, so that nothing is filled into the names given.
    let name = name
        .split("{{person.firstName}}")
        .map(|part| part.replace("{{person.lastName}}", &last))
        .collect::<Vec<_>>()
        .join(&first);
    string(name)
}

fn phone_number(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let style = input.text("style")?;
    let list = format!("phone.format.{}", style.as_deref().unwrap_or("human"));
    if words::name(&list).is_none() {
        return Err(Fail::Template(super::Error::new(
            "No definitions for that style in this locale",
        )));
    }
    let format = words::pick(render, &list)?;
    let number = replace_digits(render, format, "#")?;
    Ok(Value::string(number))
}
