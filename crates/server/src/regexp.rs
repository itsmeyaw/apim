//! Searching with a regular expression from an Environment or a request, without letting it stall
//! the Mock Server: the pattern, the input, the backtracking and the time are all limited.

use std::time::{Duration, Instant};

use regress::{BudgetedMatch, Regex};

/// A longer pattern made for a request could nest deeper than the parser's stack.
const MAX_PATTERN: usize = 2000;
/// Without it, a greedy loop would keep one entry for every character it passes.
const MAX_INPUT: usize = 1024 * 1024;
/// A lookaround or backreference can read the text again and again without backtracking, which
/// no other limit sees until the search ends. At this size that takes up to about 2 s.
const MAX_REREAD_INPUT: usize = 64 * 1024;
/// A text this short is read again and again within milliseconds.
const QUICK_REREAD_INPUT: usize = 4 * 1024;
/// Under 100 ms even for an exponential pattern, and no real search seen needs as many.
const MAX_BACKTRACKS: u64 = 1_000_000;
const MAX_TIME: Duration = Duration::from_millis(500);

/// Why a search has no answer.
pub(crate) const GAVE_UP: &str = "the regular expression takes too long, or its text is too large";

/// A compiled expression and the longest text it is tried on.
#[derive(Debug)]
pub(crate) struct Expression {
    regex: Regex,
    max_input: usize,
}

/// Whether the pattern has a lookaround or a backreference.
fn rereads(pattern: &str) -> bool {
    let groups = ["(?=", "(?!", "(?<=", "(?<!", "\\k<"];
    groups.iter().any(|group| pattern.contains(group))
        || pattern
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'\\' && matches!(pair[1], b'1'..=b'9'))
}

/// JavaScript's `new RegExp(pattern, flags)`.
pub(crate) fn compile(pattern: &str, flags: &str) -> Result<Expression, String> {
    let invalid =
        |problem: String| format!("Invalid regular expression: /{pattern}/{flags}: {problem}");
    if pattern.len() > MAX_PATTERN {
        return Err(invalid(format!("longer than {MAX_PATTERN} characters")));
    }
    let regex = Regex::with_flags(pattern, flags).map_err(|error| invalid(error.to_string()))?;
    let max_input = if rereads(pattern) {
        MAX_REREAD_INPUT
    } else {
        MAX_INPUT
    };
    Ok(Expression { regex, max_input })
}

/// The searches made for one Rule or one `JSONPath`, which share their time.
#[derive(Default)]
pub(crate) struct Searches {
    spent: Duration,
    gave_up: bool,
}

impl Searches {
    /// JavaScript's `regex.test(text)`; `false` once a search has been given up.
    pub(crate) fn test(&mut self, expression: &Expression, text: &str) -> bool {
        self.gave_up |= text.len() > expression.max_input || self.spent > MAX_TIME;
        if self.gave_up {
            return false;
        }
        let started = Instant::now();
        let find = || expression.regex.find_from_budgeted(text, 0, MAX_BACKTRACKS);
        let slow = expression.max_input == MAX_REREAD_INPUT && text.len() > QUICK_REREAD_INPUT;
        let found = if slow {
            crate::off_worker(find)
        } else {
            find()
        };
        self.spent += started.elapsed();
        self.gave_up = matches!(found, BudgetedMatch::BudgetExhausted);
        matches!(found, BudgetedMatch::Match(_))
    }

    /// Whether an answer given so far cannot be trusted.
    pub(crate) fn gave_up(&self) -> bool {
        self.gave_up
    }
}
