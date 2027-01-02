//! Numbers and pages that a query asks for, as JavaScript reads them.

/// JavaScript's `parseInt`, `None` for `NaN`.
pub(crate) fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let digits = &digits[..end.unwrap_or(digits.len())];
    // Only too many digits can fail once there is one.
    (!digits.is_empty()).then(|| sign * digits.parse().unwrap_or(i64::MAX))
}

/// JavaScript's `slice(start, end)`: a negative position counts from the end.
pub(crate) fn slice<T>(items: &[T], start: i64, end: i64) -> &[T] {
    let position = |at: i64| {
        let from_end = usize::try_from(at.unsigned_abs()).unwrap_or(usize::MAX);
        if at < 0 {
            items.len().saturating_sub(from_end)
        } else {
            from_end.min(items.len())
        }
    };
    items
        .get(position(start)..position(end))
        .unwrap_or_default()
}
