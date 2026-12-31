//! JavaScript dates, and date-fns' `format` in its default English locale.
//!
//! Times are milliseconds since 1970, NaN for an invalid date. Local time is the system's.

use chrono::{
    DateTime, Datelike as _, Days, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeDelta,
    TimeZone as _, Timelike as _, Utc,
};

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
    millis(Utc::now().timestamp_millis())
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

fn utc(time: f64) -> Option<DateTime<Utc>> {
    if time.is_nan() || time.abs() > MAX_TIME {
        return None;
    }
    #[expect(clippy::cast_possible_truncation, reason = "within MAX_TIME")]
    let time = time as i64;
    Utc.timestamp_millis_opt(time).single()
}

fn local(time: f64) -> Option<DateTime<FixedOffset>> {
    Some(utc(time)?.with_timezone(&Local).fixed_offset())
}

/// The time a local clock shows `naive`. A time the clock skips is read an hour later.
fn from_local(naive: NaiveDateTime) -> f64 {
    let found = Local.from_local_datetime(&naive).earliest().or_else(|| {
        let later = naive.checked_add_signed(TimeDelta::hours(1))?;
        Local.from_local_datetime(&later).earliest()
    });
    found.map_or(f64::NAN, |found| millis(found.timestamp_millis()))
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
fn day(year: i32, month: u32, day: u32) -> Option<NaiveDateTime> {
    if !(1..=31).contains(&day) {
        return None;
    }
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    first
        .checked_add_days(Days::new(u64::from(day - 1)))?
        .and_hms_opt(0, 0, 0)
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
    let at = date.checked_add_signed(TimeDelta::try_milliseconds(time)?)?;
    Some(match offset {
        Some(offset) => millis(at.and_utc().timestamp_millis() - offset),
        None => from_local(at),
    })
}

fn legacy(text: &str) -> Option<f64> {
    // What `Date.prototype.toString` writes, without the zone's name.
    let written = text.split(" (").next().unwrap_or(text);
    if let Ok(found) = DateTime::parse_from_str(written, "%a %b %d %Y %H:%M:%S GMT%z") {
        return Some(millis(found.timestamp_millis()));
    }
    if let Ok(found) = DateTime::parse_from_rfc2822(text) {
        return Some(millis(found.timestamp_millis()));
    }
    let with_time = [
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%m/%d/%Y %H:%M:%S",
        "%B %d, %Y %H:%M:%S",
        "%B %d %Y %H:%M:%S",
        "%d %B %Y %H:%M:%S",
    ];
    let without = [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%m/%d/%Y",
        "%B %d, %Y",
        "%d %B %Y",
        "%B %d %Y",
    ];
    with_time
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
        .or_else(|| {
            without
                .iter()
                .find_map(|format| NaiveDate::parse_from_str(text, format).ok())?
                .and_hms_opt(0, 0, 0)
        })
        .map(from_local)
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
    shifted(start.naive_local(), shift).map_or(f64::NAN, |naive| clip(from_local(naive)))
}

fn shifted(start: NaiveDateTime, shift: &Shift) -> Option<NaiveDateTime> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "saturates, then is checked"
    )]
    let whole = |number: f64| number as i64;
    let days = |at: NaiveDateTime, days: i64| at.checked_add_signed(TimeDelta::try_days(days)?);
    let at = days(start, whole(shift.days))?;
    // A day past the end of the new month runs into the next.
    let months = whole(shift.months)
        .checked_add(whole(shift.years).checked_mul(12)?)?
        .checked_add(i64::from(at.year()) * 12 + i64::from(at.month0()))?;
    let year = i32::try_from(months.div_euclid(12)).ok()?;
    let month = u32::try_from(months.rem_euclid(12)).ok()?;
    let first = NaiveDate::from_ymd_opt(year, month + 1, 1)?.and_time(at.time());
    let at = days(first, i64::from(at.day0()))?;
    let at = at.checked_add_signed(TimeDelta::try_hours(whole(shift.hours))?)?;
    let at = at.checked_add_signed(TimeDelta::try_minutes(whole(shift.minutes))?)?;
    at.checked_add_signed(TimeDelta::try_seconds(whole(shift.seconds))?)
}

/// `format(date, pattern)` of date-fns, which refuses letters that mean nothing.
pub(crate) fn format(time: f64, pattern: &str) -> Result<String, String> {
    let date = local(time).ok_or("Invalid time value")?;
    let mut out = String::new();
    write_pattern(&mut out, &date, pattern)?;
    Ok(out)
}

fn write_pattern(
    out: &mut String,
    date: &DateTime<FixedOffset>,
    pattern: &str,
) -> Result<(), String> {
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
fn local_week(date: NaiveDate) -> (i32, u32) {
    let sunday_of = |date: NaiveDate| {
        let back = u64::from(date.weekday().num_days_from_sunday());
        date.checked_sub_days(Days::new(back)).unwrap_or(date)
    };
    let first_week = |year| NaiveDate::from_ymd_opt(year, 1, 1).map(sunday_of);
    let start = sunday_of(date);
    let next = date.year() + 1;
    let year = if first_week(next).is_some_and(|first| start >= first) {
        next
    } else {
        date.year()
    };
    let weeks = first_week(year).map_or(0, |first| (start - first).num_days() / 7);
    (year, u32::try_from(weeks).map_or(1, |weeks| weeks + 1))
}

/// The number a token stands for.
fn number_of(date: &DateTime<FixedOffset>, token: char) -> i64 {
    let day = date.date_naive();
    let era_year = |year: i32| i64::from(if year > 0 { year } else { 1 - year });
    let number = match token {
        'y' => return era_year(date.year()),
        'Y' => return era_year(local_week(day).0),
        'R' => return day.iso_week().year().into(),
        'u' => return date.year().into(),
        'Q' | 'q' => date.month0() / 3 + 1,
        'M' | 'L' => date.month(),
        'w' => local_week(day).1,
        'I' => day.iso_week().week(),
        'd' => date.day(),
        'D' => date.ordinal(),
        'i' => date.weekday().number_from_monday(),
        'e' | 'c' => date.weekday().num_days_from_sunday() + 1,
        'h' => date.hour12().1,
        'H' => date.hour(),
        'K' => date.hour() % 12,
        'k' => match date.hour() {
            0 => 24,
            hour => hour,
        },
        'm' => date.minute(),
        's' => date.second(),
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

fn token(
    out: &mut String,
    date: &DateTime<FixedOffset>,
    first: char,
    run: usize,
) -> Result<(), String> {
    let number = number_of(date, first);
    let month = MONTHS.get(date.month0() as usize).copied().unwrap_or("");
    let weekday = date.weekday().num_days_from_sunday() as usize;
    let weekday = DAYS.get(weekday).copied().unwrap_or("");
    match first {
        'G' => out.push_str(era(date.year() > 0, run)),
        'y' | 'Y' if run == 2 => padded(out, number % 100, 2),
        'Q' | 'q' if run >= 3 => quarter(out, number, run),
        'M' | 'L' if run >= 3 => out.push_str(named(month, run)),
        'E' => out.push_str(named(weekday, run)),
        'i' | 'e' | 'c' if run >= 3 => out.push_str(named(weekday, run)),
        'y' | 'Y' | 'R' | 'u' | 'Q' | 'q' | 'M' | 'L' | 'w' | 'I' | 'd' | 'D' | 'i' | 'e' | 'c'
        | 'h' | 'H' | 'K' | 'k' | 'm' | 's' => padded(out, number, run),
        'S' => fraction(out, date.nanosecond() / 1_000_000, run),
        'a' | 'b' | 'B' => out.push_str(period(date, first, run)),
        'X' | 'x' | 'O' | 'z' => zone(out, date.offset().local_minus_utc(), first, run),
        't' => padded(out, date.timestamp(), run),
        'T' => padded(out, date.timestamp_millis(), run),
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
fn period(date: &DateTime<FixedOffset>, token: char, run: usize) -> &'static str {
    let hour = date.hour();
    if token == 'B' {
        return match hour {
            17.. => "in the evening",
            12.. => "in the afternoon",
            4.. => "in the morning",
            _ => "at night",
        };
    }
    let pm = usize::from(hour >= 12);
    if token == 'b' && date.minute() == 0 && date.second() == 0 && hour % 12 == 0 {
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
