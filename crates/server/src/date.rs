//! JavaScript dates, and date-fns' `format` in its default English locale.
//!
//! Times are milliseconds since 1970, NaN for an invalid date. Local time is the system's.

use jiff::civil::{Date, DateTime};
use jiff::fmt::{rfc2822, strtime};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan as _};

/// What JavaScript's `Date` can hold.
const MAX_TIME: f64 = 8.64e15;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub(crate) fn now() -> f64 {
    millis(Timestamp::now().as_millisecond())
}

fn millis(time: i64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a date is far below 2^53")]
    let time = time as f64;
    time
}

pub(crate) fn clip(time: f64) -> f64 {
    if time.abs() <= MAX_TIME {
        time.trunc()
    } else {
        f64::NAN
    }
}

const EPOCH: DateTime = DateTime::constant(1970, 1, 1, 0, 0, 0, 0);

/// A time as the local calendar and clock show it.
struct Local {
    at: DateTime,
    /// Seconds east of UTC.
    offset: i32,
    millis: i64,
}

/// Seconds east of UTC of the system's zone. `jiff` ends it two days short of the year 9999's
/// end, where the last offset holds, as `9999-12-31` is a common date in mocks.
fn offset_at(millis: i64) -> Option<i32> {
    let last = Timestamp::MAX.as_millisecond();
    let instant = Timestamp::from_millisecond(millis.min(last)).ok()?;
    Some(TimeZone::system().to_offset(instant).seconds())
}

/// `None` also for a year beyond -9999 to 9999, which `jiff` does not hold.
fn local(time: f64) -> Option<Local> {
    if time.is_nan() || time.abs() > MAX_TIME {
        return None;
    }
    #[expect(clippy::cast_possible_truncation, reason = "within MAX_TIME")]
    let millis = time as i64;
    let offset = offset_at(millis)?;
    let shown = SignedDuration::from_millis(millis + i64::from(offset) * 1000);
    let at = EPOCH.checked_add(shown).ok()?;
    Some(Local { at, offset, millis })
}

/// Milliseconds from 1970 to `at`, both read in the same zone.
fn since_epoch(at: DateTime) -> i64 {
    // Ten thousand years fit many times over.
    i64::try_from(at.duration_since(EPOCH).as_millis()).unwrap_or(i64::MAX)
}

/// The time a local clock shows `at`: the first of two, and one the clock skips is read later.
fn from_local(at: DateTime) -> f64 {
    match TimeZone::system().to_zoned_datetime(at) {
        Ok(found) => millis(found.timestamp().as_millisecond()),
        Err(_beyond_the_zone) => {
            let shown = since_epoch(at);
            let offset = offset_at(shown);
            offset.map_or(f64::NAN, |offset| millis(shown - i64::from(offset) * 1000))
        }
    }
}

/// `new Date(text)`: ISO 8601, and the common forms V8 also reads.
pub(crate) fn parse(text: &str) -> f64 {
    iso(text)
        .or_else(|| legacy(text.trim()))
        .map_or(f64::NAN, clip)
}

struct Digits<'a>(&'a str);

impl Digits<'_> {
    fn number(&mut self, length: usize) -> Option<u32> {
        let (digits, rest) = self.0.split_at_checked(length)?;
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        self.0 = rest;
        digits.parse().ok()
    }

    fn eat(&mut self, marks: &[char]) -> Option<char> {
        let mark = self.0.chars().next().filter(|c| marks.contains(c))?;
        self.0 = &self.0[mark.len_utf8()..];
        Some(mark)
    }

    /// `:mm` after an hour, then `:ss` and a fraction if there are any. Milliseconds into the day.
    fn time_of_day(&mut self) -> Option<i64> {
        let hour = self.number(2)?;
        self.eat(&[':'])?;
        let minute = self.number(2)?;
        let mut second = 0;
        let mut milli = 0;
        if self.eat(&[':']).is_some() {
            second = self.number(2)?;
            if self.eat(&['.']).is_some() {
                let length = self.0.find(|c: char| !c.is_ascii_digit());
                let length = length.unwrap_or(self.0.len());
                let fraction = self.0.get(..length.min(3))?;
                milli = format!("{fraction:0<3}").parse().ok()?;
                self.0 = &self.0[length..];
            }
        }
        let valid = hour < 24 && minute < 60 && second < 60;
        let midnight = hour == 24 && minute == 0 && second == 0 && milli == 0;
        (valid || midnight)
            .then(|| i64::from((hour * 60 + minute) * 60 + second) * 1000 + i64::from(milli))
    }

    /// `Z` or `±HH:mm`, in milliseconds east of UTC.
    fn offset(&mut self) -> Option<i64> {
        if self.eat(&['Z', 'z']).is_some() {
            return Some(0);
        }
        let sign = if self.eat(&['+', '-'])? == '-' { -1 } else { 1 };
        let hours = self.number(2)?;
        self.eat(&[':']);
        let minutes = self.number(2)?;
        Some(sign * i64::from(hours * 60 + minutes) * 60_000)
    }
}

/// Midnight of a day; a day past the end of its month runs into the next, as V8 allows.
fn day(year: i32, month: u32, day: u32) -> Option<DateTime> {
    if !(1..=31).contains(&day) {
        return None;
    }
    let first = Date::new(year.try_into().ok()?, month.try_into().ok()?, 1).ok()?;
    let date = first.checked_add(i64::from(day - 1).days()).ok()?;
    Some(date.at(0, 0, 0, 0))
}

fn iso(text: &str) -> Option<f64> {
    let mut rest = Digits(text);
    let year = match rest.eat(&['+', '-']) {
        Some(sign) => {
            let year = i32::try_from(rest.number(6)?).ok()?;
            if sign == '-' { -year } else { year }
        }
        None => i32::try_from(rest.number(4)?).ok()?,
    };
    let (mut month, mut day_of_month) = (1, 1);
    if rest.eat(&['-']).is_some() {
        month = rest.number(2)?;
        if rest.eat(&['-']).is_some() {
            day_of_month = rest.number(2)?;
        }
    }
    let date = day(year, month, day_of_month)?;
    let (time, offset) = if rest.eat(&['T', 't', ' ']).is_some() {
        (rest.time_of_day()?, rest.offset())
    } else {
        // A date without a time is in UTC.
        (0, Some(rest.offset().unwrap_or(0)))
    };
    if !rest.0.is_empty() {
        return None;
    }
    let time = SignedDuration::from_millis(time);
    let at = date.checked_add(time).ok()?;
    Some(match offset {
        Some(offset) => millis(since_epoch(at) - offset),
        None => from_local(at),
    })
}

fn legacy(text: &str) -> Option<f64> {
    let instant = |time: Timestamp| millis(time.as_millisecond());
    // What `Date.prototype.toString` writes, without the zone's name.
    let written = text.split(" (").next().unwrap_or(text);
    let with_zone = strtime::parse("%a %b %d %Y %H:%M:%S GMT%z", written);
    if let Ok(found) = with_zone.and_then(|found| found.to_timestamp()) {
        return Some(instant(found));
    }
    if let Ok(found) = rfc2822::parse(text) {
        return Some(instant(found.timestamp()));
    }
    let with_time = [
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%m/%d/%Y %H:%M:%S",
        "%B %d, %Y %H:%M:%S",
        "%b %d, %Y %H:%M:%S",
        "%B %d %Y %H:%M:%S",
        "%b %d %Y %H:%M:%S",
        "%d %B %Y %H:%M:%S",
        "%d %b %Y %H:%M:%S",
    ];
    let without = [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%m/%d/%Y",
        "%B %d, %Y",
        "%b %d, %Y",
        "%d %B %Y",
        "%d %b %Y",
        "%B %d %Y",
        "%b %d %Y",
    ];
    let parsed = |format: &&str| strtime::parse(format, text).ok();
    with_time
        .iter()
        .find_map(|format| parsed(format)?.to_datetime().ok())
        .or_else(|| {
            let date = without
                .iter()
                .find_map(|format| parsed(format)?.to_date().ok())?;
            Some(date.at(0, 0, 0, 0))
        })
        .map(from_local)
}

/// `strftime` of the time in UTC; `None` for an invalid date.
pub(crate) fn utc(time: f64, format: &str) -> Option<String> {
    let time = clip(time);
    #[expect(clippy::cast_possible_truncation, reason = "within MAX_TIME")]
    let instant = Timestamp::from_millisecond((!time.is_nan()).then_some(time as i64)?);
    Some(instant.ok()?.strftime(format).to_string())
}

/// `setUTCFullYear`: the same day and time of `year`, where 29 February may become 1 March.
pub(crate) fn with_utc_year(time: f64, year: f64) -> f64 {
    let moved = || {
        let shown = SignedDuration::try_from_secs_f64(clip(time) / 1000.0).ok()?;
        let at = EPOCH.checked_add(shown).ok()?;
        #[expect(clippy::cast_possible_truncation, reason = "`as` saturates")]
        let year = i16::try_from(year as i64).ok()?;
        let first = Date::new(year, at.month(), 1).ok()?.to_datetime(at.time());
        let day = SignedDuration::from_secs(i64::from(at.day() - 1) * 24 * 60 * 60);
        Some(millis(since_epoch(first.checked_add(day).ok()?)))
    };
    moved().map_or(f64::NAN, clip)
}

pub(crate) fn to_js_string(time: f64) -> String {
    format(time, "EEE MMM dd yyyy HH:mm:ss 'GMT'xx").unwrap_or_else(|_| "Invalid Date".to_owned())
}

/// What to add to a local date, one part after another, as JavaScript's `setDate` and the like.
pub(crate) struct Shift {
    pub(crate) years: f64,
    pub(crate) months: f64,
    pub(crate) days: f64,
    pub(crate) hours: f64,
    pub(crate) minutes: f64,
    pub(crate) seconds: f64,
}

pub(crate) fn shift(time: f64, shift: &Shift) -> f64 {
    let Some(start) = local(time) else {
        return f64::NAN;
    };
    shifted(start.at, shift).map_or(f64::NAN, |at| clip(from_local(at)))
}

fn shifted(start: DateTime, shift: &Shift) -> Option<DateTime> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "saturates, then is checked"
    )]
    let whole = |number: f64| number as i64;
    let days = |at: DateTime, days: i64| {
        let days = SignedDuration::from_secs(days.checked_mul(24 * 60 * 60)?);
        at.checked_add(days).ok()
    };
    let at = days(start, whole(shift.days))?;
    // A day past the end of the new month runs into the next.
    let months = whole(shift.months)
        .checked_add(whole(shift.years).checked_mul(12)?)?
        .checked_add(i64::from(at.year()) * 12 + i64::from(at.month() - 1))?;
    let year = i16::try_from(months.div_euclid(12)).ok()?;
    let month = i8::try_from(months.rem_euclid(12)).ok()?;
    let first = Date::new(year, month + 1, 1).ok()?.to_datetime(at.time());
    let mut at = days(first, i64::from(at.day() - 1))?;
    for (number, seconds) in [(shift.hours, 3600), (shift.minutes, 60), (shift.seconds, 1)] {
        let added = SignedDuration::from_secs(whole(number).checked_mul(seconds)?);
        at = at.checked_add(added).ok()?;
    }
    Some(at)
}

/// `format(date, pattern)` of date-fns, which refuses letters that mean nothing.
pub(crate) fn format(time: f64, pattern: &str) -> Result<String, String> {
    let date = local(time).ok_or("Invalid time value")?;
    let mut out = String::new();
    write_pattern(&mut out, &date, pattern)?;
    Ok(out)
}

fn write_pattern(out: &mut String, date: &Local, pattern: &str) -> Result<(), String> {
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        if out.len() > 64 * 1024 {
            return Err("the date format is too long".to_owned());
        }
        if first == '\'' {
            rest = quoted(out, rest);
            continue;
        }
        let run = rest.len() - rest.trim_start_matches(first).len();
        if !first.is_ascii_alphabetic() {
            out.push_str(&rest[..run]);
            rest = &rest[run..];
            continue;
        }
        // `do`, `Mo` and the like are one token.
        if run == 1 && "yYQqMLwIdDecihHKkms".contains(first) && rest[1..].starts_with('o') {
            let value = number_of(date, first);
            out.push_str(&ordinal(value));
            rest = &rest[2..];
            continue;
        }
        if matches!(first, 'P' | 'p') {
            let times = rest[run..].len() - rest[run..].trim_start_matches('p').len();
            let times = if first == 'P' { times } else { 0 };
            write_pattern(out, date, &long_format(first, run, times))?;
            rest = &rest[run + times..];
            continue;
        }
        token(out, date, first, run)?;
        rest = &rest[run..];
    }
    Ok(())
}

/// Writes the text between quotes, where `''` is one quote, and returns what follows.
fn quoted<'a>(out: &mut String, pattern: &'a str) -> &'a str {
    let mut rest = &pattern[1..];
    if let Some(after) = rest.strip_prefix('\'') {
        out.push('\'');
        return after;
    }
    while let Some(quote) = rest.find('\'') {
        out.push_str(&rest[..quote]);
        rest = &rest[quote + 1..];
        let Some(after) = rest.strip_prefix('\'') else {
            return rest;
        };
        out.push('\'');
        rest = after;
    }
    out.push_str(rest);
    ""
}

/// The locale's `P` (date) and `p` (time) formats.
fn long_format(first: char, run: usize, times: usize) -> String {
    let width = |run: usize| run.min(4) - 1;
    let date = [
        "MM/dd/yyyy",
        "MMM d, yyyy",
        "MMMM do, yyyy",
        "EEEE, MMMM do, yyyy",
    ];
    let time = ["h:mm a", "h:mm:ss a", "h:mm:ss a z", "h:mm:ss a zzzz"];
    let pick = |formats: [&'static str; 4], run| formats.get(width(run)).copied().unwrap_or("");
    if first == 'p' {
        return pick(time, run).to_owned();
    }
    if times == 0 {
        return pick(date, run).to_owned();
    }
    let joint = if run.max(times) >= 3 { " 'at' " } else { ", " };
    format!("{}{joint}{}", pick(date, run), pick(time, times))
}

fn ordinal(number: i64) -> String {
    let suffix = match (number.rem_euclid(100), number.rem_euclid(10)) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// The local week's year and number: weeks start on Sunday, and week 1 holds 1 January.
fn local_week(date: Date) -> (i32, u32) {
    let sunday_of = |date: Date| {
        let back = i64::from(date.weekday().to_sunday_zero_offset());
        date.checked_sub(back.days()).unwrap_or(date)
    };
    let first_week = |year| Date::new(year, 1, 1).ok().map(sunday_of);
    let start = sunday_of(date);
    let next = date.year() + 1;
    let year = if first_week(next).is_some_and(|first| start >= first) {
        next
    } else {
        date.year()
    };
    let days = first_week(year).and_then(|first| first.until(start).ok());
    let weeks = days.map_or(0, |days| days.get_days() / 7);
    (
        year.into(),
        u32::try_from(weeks).map_or(1, |weeks| weeks + 1),
    )
}

/// The number a token stands for.
fn number_of(date: &Local, token: char) -> i64 {
    let day = date.at.date();
    let era_year = |year: i32| i64::from(if year > 0 { year } else { 1 - year });
    let number = match token {
        'y' => return era_year(date.at.year().into()),
        'Y' => return era_year(local_week(day).0),
        'R' => return day.iso_week_date().year().into(),
        'u' => return date.at.year().into(),
        'Q' | 'q' => (date.at.month() - 1) / 3 + 1,
        'M' | 'L' => date.at.month(),
        'w' => return local_week(day).1.into(),
        'I' => day.iso_week_date().week(),
        'd' => date.at.day(),
        'D' => return date.at.day_of_year().into(),
        'i' => date.at.weekday().to_monday_one_offset(),
        'e' | 'c' => date.at.weekday().to_sunday_one_offset(),
        'h' => (date.at.hour() + 11) % 12 + 1,
        'H' => date.at.hour(),
        'K' => date.at.hour() % 12,
        'k' => match date.at.hour() {
            0 => 24,
            hour => hour,
        },
        'm' => date.at.minute(),
        's' => date.at.second(),
        _ => 0,
    };
    number.into()
}

fn padded(out: &mut String, number: i64, width: usize) {
    let sign = if number < 0 { "-" } else { "" };
    let digits = number.unsigned_abs().to_string();
    out.push_str(sign);
    out.extend(std::iter::repeat_n('0', width.saturating_sub(digits.len())));
    out.push_str(&digits);
}

/// A name shortened as date-fns does: `Jan`, `January`, `J`, and `Ja` for days.
fn named(name: &str, width: usize) -> &str {
    let length = match width {
        4 => name.len(),
        5 => 1,
        6 => 2,
        _ => 3,
    };
    name.get(..length).unwrap_or(name)
}

fn token(out: &mut String, date: &Local, first: char, run: usize) -> Result<(), String> {
    let number = number_of(date, first);
    let named_at = |names: &[&'static str], at: i8| {
        let at = usize::try_from(at).ok();
        at.and_then(|at| names.get(at)).copied().unwrap_or("")
    };
    let month = named_at(&MONTHS, date.at.month() - 1);
    let weekday = named_at(&DAYS, date.at.weekday().to_sunday_zero_offset());
    match first {
        'G' => out.push_str(era(date.at.year() > 0, run)),
        'y' | 'Y' if run == 2 => padded(out, number % 100, 2),
        'Q' | 'q' if run >= 3 => quarter(out, number, run),
        'M' | 'L' if run >= 3 => out.push_str(named(month, run)),
        'E' => out.push_str(named(weekday, run)),
        'i' | 'e' | 'c' if run >= 3 => out.push_str(named(weekday, run)),
        'y' | 'Y' | 'R' | 'u' | 'Q' | 'q' | 'M' | 'L' | 'w' | 'I' | 'd' | 'D' | 'i' | 'e' | 'c'
        | 'h' | 'H' | 'K' | 'k' | 'm' | 's' => padded(out, number, run),
        'S' => fraction(out, date.at.millisecond().unsigned_abs().into(), run),
        'a' | 'b' | 'B' => out.push_str(period(date, first, run)),
        'X' | 'x' | 'O' | 'z' => zone(out, date.offset, first, run),
        't' => padded(out, date.millis / 1000, run),
        'T' => padded(out, date.millis, run),
        _ => {
            return Err(format!(
                "Format string contains an unescaped latin alphabet character `{first}`"
            ));
        }
    }
    Ok(())
}

fn era(common: bool, run: usize) -> &'static str {
    let names = match run {
        4 => ["Before Christ", "Anno Domini"],
        5 => ["B", "A"],
        _ => ["BC", "AD"],
    };
    names[usize::from(common)]
}

fn quarter(out: &mut String, number: i64, run: usize) {
    match run {
        3 => {
            out.push('Q');
            out.push_str(&number.to_string());
        }
        4 => {
            out.push_str(&ordinal(number));
            out.push_str(" quarter");
        }
        _ => out.push_str(&number.to_string()),
    }
}

/// The first `run` digits of a fraction of a second.
fn fraction(out: &mut String, millis: u32, run: usize) {
    let digits = format!("{millis:03}");
    out.push_str(digits.get(..run).unwrap_or(&digits));
    out.extend(std::iter::repeat_n('0', run.saturating_sub(3).min(64)));
}

/// `AM`, `noon`, `in the evening` and their shorter forms.
fn period(date: &Local, token: char, run: usize) -> &'static str {
    let hour = date.at.hour();
    if token == 'B' {
        return match hour {
            17.. => "in the evening",
            12.. => "in the afternoon",
            4.. => "in the morning",
            _ => "at night",
        };
    }
    let pm = usize::from(hour >= 12);
    if token == 'b' && date.at.minute() == 0 && date.at.second() == 0 && hour % 12 == 0 {
        let names = match run {
            5 => ["mi", "n"],
            _ => ["midnight", "noon"],
        };
        return names[pm];
    }
    let names = match (run, token) {
        (1 | 2, _) | (3, 'b') => ["AM", "PM"],
        (3, _) => ["am", "pm"],
        (4, _) => ["a.m.", "p.m."],
        _ => ["a", "p"],
    };
    names[pm]
}

/// `+01:00`, `Z`, `GMT+1` and the like.
fn zone(out: &mut String, offset: i32, token: char, run: usize) {
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.unsigned_abs() / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let gmt = matches!(token, 'O' | 'z');
    if token == 'X' && offset == 0 {
        out.push('Z');
        return;
    }
    if gmt {
        out.push_str("GMT");
    }
    out.push(sign);
    let text = match (run, gmt) {
        (1..=3, true) if minutes == 0 => hours.to_string(),
        (1..=3, true) => format!("{hours}:{minutes:02}"),
        (1, false) if minutes == 0 => format!("{hours:02}"),
        (1 | 2 | 4, false) => format!("{hours:02}{minutes:02}"),
        _ => format!("{hours:02}:{minutes:02}"),
    };
    out.push_str(&text);
}
