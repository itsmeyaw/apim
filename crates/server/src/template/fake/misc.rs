//! `airline.*`, `vehicle.*` and `database.mongodbObjectId`.

use super::input::{self, Input};
use super::{Fail, Generator, Output, Render, number, string, words};

const AIRCRAFT: [&str; 3] = ["narrowbody", "regional", "widebody"];
/// Without the letters and digits that look alike, `0O1IL`.
const LOCATOR: &str = "ABCDEFGHJKMNPQRSTUVWXYZ";

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "airline.aircraftType" => |render, _| {
            let index = render.rng().below(AIRCRAFT.len());
            string(AIRCRAFT[index].to_owned())
        },
        "airline.recordLocator" => record_locator,
        "airline.seat" => seat,
        "airline.flightNumber" => flight_number,
        "database.mongodbObjectId" => {
            |render, _| string(number::chars(render, &number::HEX[..16], 24))
        }
        "vehicle.vehicle" => |render, _| {
            let maker = words::pick(render, "vehicle.manufacturer")?;
            let model = words::pick(render, "vehicle.model")?;
            string(format!("{maker} {model}"))
        },
        "vehicle.color" => |render, _| string(words::pick(render, "color.human")?.to_owned()),
        "vehicle.vin" => |render, _| {
            // No O, I or Q.
            let letters = "ABCDEFGHJKLMNPRSTUVWXYZ";
            let any = format!("{}{letters}", number::DIGITS);
            let mut vin = number::chars(render, &any, 10);
            vin += &number::chars(render, letters, 1);
            vin += &number::chars(render, &any, 1);
            string(vin + &number::digits(render, 5))
        },
        "vehicle.vrm" => |render, _| {
            let mut plate = number::chars(render, number::UPPER, 2);
            plate += &number::digits(render, 2);
            string(plate + &number::chars(render, number::UPPER, 3))
        },
        _ => return None,
    })
}

fn record_locator(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let mut set = if input.flag("allowVisuallySimilarCharacters", false) {
        number::UPPER.to_owned()
    } else {
        LOCATOR.to_owned()
    };
    if input.flag("allowNumerics", false) {
        set += if input.flag("allowVisuallySimilarCharacters", false) {
            number::DIGITS
        } else {
            "23456789"
        };
    }
    string(number::chars(render, &set, 6))
}

fn seat(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let kind = input.text("aircraftType")?;
    let (rows, letters) = match kind.as_deref().unwrap_or("narrowbody") {
        "regional" => (20.0, "ABCD"),
        "narrowbody" => (35.0, "ABCDEF"),
        "widebody" => (60.0, "ABCDEFGHJK"),
        // JavaScript fails on the missing row count.
        _ => return Err(Fail::Faker),
    };
    let row = number::integer(render, (1.0, rows), 1.0)?;
    let letter = number::chars(render, letters, 1);
    string(format!("{row}{letter}"))
}

fn flight_number(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let length = input::count(render, &input.option("length"), (1.0, 4.0))?;
    let digits = number::whole_digits(render, length);
    if input.flag("addLeadingZeros", false) {
        return string(format!("{digits:0>4}"));
    }
    string(digits)
}
