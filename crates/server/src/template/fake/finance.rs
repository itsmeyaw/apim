//! `finance.*` and `commerce.*`.

use super::collection::credit_card;
use super::input::{self, Input};
use super::{Error, Fail, Generator, Output, Render, Value, number, string, text, words};

/// ISBN's registration groups: the highest number each length of the registrant goes to.
const ISBN_RULES: [&[(u32, usize)]; 2] = [
    &[
        (1_999_999, 2),
        (2_279_999, 3),
        (2_289_999, 4),
        (3_689_999, 3),
        (3_699_999, 4),
        (6_389_999, 3),
        (6_397_999, 4),
        (6_399_999, 7),
        (6_449_999, 3),
        (6_459_999, 7),
        (6_479_999, 3),
        (6_489_999, 7),
        (6_549_999, 3),
        (6_559_999, 4),
        (6_999_999, 3),
        (8_499_999, 4),
        (8_999_999, 5),
        (9_499_999, 6),
        (9_999_999, 7),
    ],
    &[
        (99_999, 3),
        (299_999, 2),
        (349_999, 3),
        (399_999, 4),
        (499_999, 3),
        (699_999, 2),
        (999_999, 4),
        (3_979_999, 3),
        (5_499_999, 4),
        (6_499_999, 5),
        (6_799_999, 4),
        (6_859_999, 5),
        (7_139_999, 4),
        (7_169_999, 3),
        (7_319_999, 4),
        (7_399_999, 7),
        (7_749_999, 5),
        (7_753_999, 7),
        (7_763_999, 5),
        (7_764_999, 7),
        (7_769_999, 5),
        (7_782_999, 7),
        (7_899_999, 5),
        (7_999_999, 4),
        (8_004_999, 5),
        (8_049_999, 5),
        (8_379_999, 5),
        (8_384_999, 7),
        (8_671_999, 5),
        (8_675_999, 4),
        (8_697_999, 5),
        (9_159_999, 6),
        (9_165_059, 7),
        (9_168_699, 6),
        (9_169_079, 7),
        (9_195_999, 6),
        (9_196_549, 7),
        (9_729_999, 6),
        (9_877_999, 4),
        (9_911_499, 6),
        (9_911_999, 7),
        (9_989_899, 6),
        (9_999_999, 7),
    ],
];
/// Base 58, which leaves out `0OIl`.
const BASE58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// Bech32's lower case letters and digits, as faker.js cuts them.
const BECH32: &str = "023456789acdefghjklmnpqrstuvwxyz";

pub(super) fn find(name: &str) -> Option<Generator> {
    Some(match name {
        "commerce.productName" => |render, _| {
            let pattern =
                "{{commerce.productAdjective}} {{commerce.productMaterial}} {{commerce.product}}";
            string(text::expand(render, pattern)?)
        },
        "commerce.price" => price,
        "commerce.isbn" => isbn,
        "finance.accountNumber" => |render, input| {
            let length = length(render, input, 8.0)?;
            string(number::digits(render, length))
        },
        "finance.accountName" => |render, _| {
            let kind = words::pick(render, "finance.account_type")?;
            string(format!("{kind} Account"))
        },
        "finance.routingNumber" => routing_number,
        "finance.maskedNumber" => masked_number,
        "finance.amount" => amount,
        "finance.currencyCode" => |render, _| currency(render, "code"),
        "finance.currencyName" => |render, _| currency(render, "name"),
        "finance.currencySymbol" => |render, _| loop {
            render.step()?;
            let symbol = currency(render, "symbol")?;
            if symbol.truthy() {
                return Ok(symbol);
            }
        },
        "finance.currencyNumericCode" => |render, _| currency(render, "numericCode"),
        "finance.bitcoinAddress" => bitcoin_address,
        "finance.litecoinAddress" => |render, _| {
            let first = number::chars(render, "LM3", 1);
            let length = number::integer(render, (26.0, 33.0), 1.0)?;
            let rest = input::bounded(render, length - 1.0)?;
            string(first + &number::chars(render, BASE58, rest))
        },
        "finance.creditCardNumber" => credit_card_number,
        "finance.creditCardCVV" => |render, _| string(number::digits(render, 3)),
        "finance.pin" => |render, input| {
            let length = length(render, input, 4.0)?;
            if length < 1 {
                return Err(Fail::Faker);
            }
            string(number::digits(render, length))
        },
        "finance.ethereumAddress" => |render, _| {
            let digits = number::chars(render, &number::HEX[..16], 40);
            string(format!("0x{digits}"))
        },
        "finance.iban" => iban,
        "finance.bic" => bic,
        _ => return None,
    })
}

/// The `length` of `N|{length}`.
fn length(render: &mut Render<'_>, input: &Input<'_>, default: f64) -> Result<usize, Fail> {
    let length = input::number_or(&input.value_or_option("length"), default);
    input::bounded(render, length)
}

/// JavaScript's `toFixed`.
fn fixed(value: f64, digits: f64) -> Result<String, Fail> {
    if !(0.0..=100.0).contains(&digits) {
        return Err(Fail::Template(Error::new(
            "toFixed() digits argument must be between 0 and 100",
        )));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 to 100"
    )]
    let digits = digits as usize;
    Ok(format!("{value:.digits$}"))
}

fn price(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let (min, max) = input.bounds((1.0, 1000.0));
    let decimals = input.number("dec", 2.0);
    let symbol = input.text("symbol")?.unwrap_or_default();
    if min < 0.0 || max < 0.0 {
        return string(format!("{symbol}0"));
    }
    #[expect(clippy::float_cmp, reason = "as `===`")]
    if min == max {
        return string(symbol + &fixed(min, decimals)?);
    }
    let mut price = number::decimal(render, (min, max), decimals)?;
    if decimals > 0.0 {
        // Most prices end in 9, 5 or 0.
        let last = match render.rng().below(10) {
            0..5 => 9.0,
            5..8 => 5.0,
            8 => 0.0,
            _ => number::integer(render, (0.0, 9.0), 1.0)?,
        };
        #[expect(clippy::cast_possible_truncation, reason = "`decimal` checked them")]
        let scale = 10f64.powi(decimals as i32);
        let changed = price - ((price * scale) % 10.0) / scale + last / scale;
        if (min..=max).contains(&changed) {
            price = changed;
        }
    }
    string(symbol + &fixed(price, decimals)?)
}

fn isbn(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let variant = input::number_or(&input.value_or_option("variant"), 13.0);
    let separator = input.text("separator")?;
    let separator = separator.as_deref().unwrap_or("-");
    let group = render.rng().below(ISBN_RULES.len());
    let element = number::digits(render, 8);
    let value: u32 = element[..7].parse().map_err(|_not_digits| Fail::Faker)?;
    let rules = ISBN_RULES.get(group).copied().unwrap_or_default();
    let registrant = rules.iter().find(|&&(highest, _)| value <= highest);
    let &(_, length) = registrant.ok_or(Fail::Faker)?;
    let (registrant, publication) = element.split_at(length);
    let group = group.to_string();
    let mut parts = vec!["978", &group, registrant, publication];
    #[expect(clippy::float_cmp, reason = "as `===`")]
    let short = variant == 10.0;
    if short {
        parts.remove(0);
    }
    let digits = parts.concat();
    let digits = digits.chars().filter_map(|c| c.to_digit(10));
    let weighted = digits.enumerate().map(|(index, digit)| {
        let weight = match (short, index % 2) {
            (true, _) => u32::try_from(index + 1).unwrap_or(1),
            (false, 1) => 3,
            (false, _) => 1,
        };
        weight * digit
    });
    let check = if short {
        weighted.take(9).sum::<u32>() % 11
    } else {
        (10 - weighted.take(12).sum::<u32>() % 10) % 10
    };
    let check = match check {
        10 => "X".to_owned(),
        check => check.to_string(),
    };
    parts.push(&check);
    string(parts.join(separator))
}

fn routing_number(render: &mut Render<'_>, _: &Input<'_>) -> Output {
    let number = number::digits(render, 8);
    let weights = [3, 7, 1].into_iter().cycle();
    let digits = number.chars().filter_map(|c| c.to_digit(10));
    let sum: u32 = digits
        .zip(weights)
        .map(|(digit, weight)| digit * weight)
        .sum();
    string(format!("{number}{}", (10 - sum % 10) % 10))
}

fn masked_number(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let length = length(render, input, 4.0)?;
    let mut masked = number::digits(render, length);
    if input.flag("ellipsis", true) {
        masked = format!("...{masked}");
    }
    if input.flag("parens", true) {
        masked = format!("({masked})");
    }
    string(masked)
}

fn amount(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let bounds = input.bounds((0.0, 1000.0));
    let decimals = input.number("dec", 2.0);
    let value = number::decimal(render, bounds, decimals)?;
    let mut shown = fixed(value, decimals)?;
    if input.flag("autoFormat", false) {
        shown = grouped(&shown);
    }
    let symbol = input.text("symbol")?.unwrap_or_default();
    string(symbol + &shown)
}

/// `1234567.50` as `1,234,567.50`, which is how English writes it.
fn grouped(number: &str) -> String {
    let (sign, number) = match number.strip_prefix('-') {
        Some(number) => ("-", number),
        None => ("", number),
    };
    let point = number.find('.').unwrap_or(number.len());
    let (whole, fraction) = number.split_at(point);
    let mut out = String::from(sign);
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out + fraction
}

/// One property of a random currency.
fn currency(render: &mut Render<'_>, key: &str) -> Output {
    Ok(text::picked(render, "finance.currency")?.get(key))
}

fn bitcoin_address(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    const TYPES: [&str; 4] = ["legacy", "segwit", "bech32", "taproot"];
    let kind = match input.text("type")? {
        Some(kind) => kind,
        None => TYPES[render.rng().below(TYPES.len())].to_owned(),
    };
    let testnet = input.text("network")?.as_deref() == Some("testnet");
    let (prefixes, lengths, set) = match kind.as_str() {
        "legacy" => (["1", "m"], (26.0, 34.0), BASE58),
        "segwit" => (["3", "2"], (26.0, 34.0), BASE58),
        "bech32" => (["bc1", "tb1"], (42.0, 42.0), BECH32),
        "taproot" => (["bc1p", "tb1p"], (62.0, 62.0), BECH32),
        _ => return Err(Fail::Faker),
    };
    let prefix = prefixes[usize::from(testnet)];
    let length = number::integer(render, lengths, 1.0)?;
    let length = input::bounded(render, length)?;
    let rest = number::chars(render, set, length - prefix.len());
    string(format!("{prefix}{rest}"))
}

fn credit_card_number(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let issuer = input::text(&input.value_or_option("issuer"))?.unwrap_or_default();
    let list = format!("finance.credit_card.{}", issuer.to_lowercase());
    let format = if words::name(&list).is_some() {
        words::pick(render, &list)?.to_owned()
    } else if issuer.contains('#') {
        issuer
    } else {
        let issuer = words::pick(render, "finance.creditCardIssuer")?;
        words::pick(render, &format!("finance.credit_card.{issuer}"))?.to_owned()
    };
    string(credit_card(render, &format.replace('/', ""), "#")?)
}

/// The BBAN of a country's format: `n` digits, `a` letters and `c` either.
fn bban(render: &mut Render<'_>, groups: &str) -> Result<String, Fail> {
    let mut out = String::new();
    for group in groups.split(' ') {
        let (kind, count) = group.split_at(1.min(group.len()));
        let count: usize = count.parse().map_err(|_damaged_list| Fail::Faker)?;
        for _ in 0..count {
            let letter = match kind {
                "a" => true,
                "c" => !render.rng().chance(0.8),
                _ => false,
            };
            let set = if letter {
                number::UPPER
            } else {
                number::DIGITS
            };
            out += &number::chars(render, set, 1);
        }
    }
    Ok(out)
}

/// ISO 13616's check: the letters as numbers from 10, taken modulo 97.
fn mod97(text: &str) -> u32 {
    text.chars()
        .filter_map(|c| c.to_digit(36))
        .fold(0, |rest, value| {
            let shift = if value > 9 { 100 } else { 10 };
            (rest * shift + value) % 97
        })
}

fn iban(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let wanted = input.text("countryCode")?.filter(|code| !code.is_empty());
    let format = match &wanted {
        Some(country) => words::entries("iban.format_list")
            .iter()
            .copied()
            .find(|format| format.split(' ').next() == Some(country)),
        None => Some(words::pick(render, "iban.format_list")?),
    };
    let (country, groups) = format
        .and_then(|format| format.split_once(' '))
        .ok_or(Fail::Faker)?;
    let bban = bban(render, groups)?;
    let check = 98 - mod97(&format!("{bban}{country}00"));
    let iban = format!("{country}{check:02}{bban}");
    if !input.flag("formatted", false) {
        return string(iban);
    }
    let letters: Vec<char> = iban.chars().collect();
    let groups: Vec<String> = letters
        .chunks(4)
        .map(|group| group.iter().collect())
        .collect();
    string(groups.join(" "))
}

fn bic(render: &mut Render<'_>, input: &Input<'_>) -> Output {
    let branch = match input.option("includeBranchCode") {
        Value::Undefined => render.rng().chance(0.5),
        branch => branch.truthy(),
    };
    let alphanumeric = [number::DIGITS, number::UPPER].concat();
    let mut bic = number::chars(render, number::UPPER, 4);
    bic += words::pick(render, "iban.iso_3166")?;
    bic += &number::chars(render, &alphanumeric, 2);
    if branch {
        bic += &if render.rng().chance(0.5) {
            number::chars(render, &alphanumeric, 3)
        } else {
            "XXX".to_owned()
        };
    }
    string(bic)
}
