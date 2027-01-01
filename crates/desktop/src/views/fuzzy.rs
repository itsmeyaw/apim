//! How well typed letters fit a name, as Mockoon's command palette scores it
//! (`command-palette.service.ts`, after VS Code's `fuzzyScorer.ts`).
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

/// 0 if the letters of `query` do not all occur in `target` in this order. The more they stand
/// together and at the starts of words, the higher.
pub(super) fn score(query: &[char], target: &str) -> u32 {
    fit(query, target, |_| ())
}

/// Which characters of `target` the letters of `query` are found in, for its [`score`].
pub(super) fn letters(query: &[char], target: &str) -> Vec<usize> {
    let mut runs = Vec::new();
    if fit(query, target, |run| runs.push(run > 0)) == 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut end = target.chars().count();
    for row in runs.chunks(end).rev() {
        // The best score up to `end` was made by the last match before it.
        let Some(at) = row[..end].iter().rposition(|&matched| matched) else {
            break;
        };
        found.push(at);
        end = at;
    }
    found.reverse();
    found
}

/// The [`score`]. `each` gets the run of matches that ends at each place, for one letter of
/// `query` after the other.
fn fit(query: &[char], target: &str, mut each: impl FnMut(u32)) -> u32 {
    let target: Vec<char> = target.chars().collect();
    // Of each place in the target: the best score up to here, and the run of matches ending here.
    let mut row = vec![(0_u32, 0_u32); target.len()];
    for (number, &wanted) in query.iter().enumerate() {
        let (mut left, mut diagonal) = (0, (0, 0));
        for (at, cell) in row.iter_mut().enumerate() {
            let above = *cell;
            let (before, run) = diagonal;
            let found = if number > 0 && before == 0 {
                0
            } else {
                char_score(wanted, &target, at, run)
            };
            *cell = if found > 0 && before + found >= left {
                (before + found, run + 1)
            } else {
                (left, 0)
            };
            each(cell.1);
            left = cell.0;
            diagonal = above;
        }
    }
    match row.last() {
        Some(&(score, _)) if !query.is_empty() => score,
        _ => 0,
    }
}

fn char_score(wanted: char, target: &[char], at: usize, run: u32) -> u32 {
    let found = target[at];
    let separator = |c| matches!(c, '/' | '\\');
    let same = wanted.to_lowercase().eq(found.to_lowercase());
    if !(same || separator(wanted) && separator(found)) {
        return 0;
    }
    let mut score = 1 + run * 5 + u32::from(wanted == found);
    score += match at.checked_sub(1).map(|before| target[before]) {
        None => 8,
        Some('/' | '\\') => 5,
        Some('_' | '-' | '.' | ' ' | '\'' | '"' | ':') => 4,
        Some(_) if found.is_ascii_uppercase() && run == 0 => 2,
        Some(_) => 0,
    };
    score
}

#[cfg(test)]
mod tests {
    use super::{letters, score};

    fn of(query: &str, target: &str) -> u32 {
        score(&query.chars().collect::<Vec<_>>(), target)
    }

    #[test]
    fn the_letters_have_to_be_there_in_order() {
        assert_eq!(of("xyz", "GET /users"), 0);
        assert_eq!(of("sg", "GET /users"), 0);
        assert!(of("gus", "GET /users") > 0);
        assert!(of("get", "GET /users") > 0);
        assert_eq!(of("", "GET /users"), 0);
        assert_eq!(of("a", ""), 0);
    }

    #[test]
    fn the_letters_that_count_are_known() {
        let of = |query: &str, target| letters(&query.chars().collect::<Vec<_>>(), target);
        assert_eq!(of("gus", "GET /users"), [0, 5, 6]);
        assert_eq!(of("ord", "/o/r/orders"), [5, 6, 7]);
        assert_eq!(of("sg", "GET /users"), [0_usize; 0]);
        assert_eq!(of("a", ""), [0_usize; 0]);
    }

    #[test]
    fn letters_together_and_at_starts_count_more() {
        // Start of the name: 1 for the letter, 1 for its case, 8 for the place.
        assert_eq!(of("u", "users"), 10);
        assert_eq!(of("U", "users"), 9);
        // After a separator, then 5 more for following on.
        assert_eq!(of("us", "a/users"), 7 + 7);
        assert!(of("use", "GET /users") > of("use", "GET /u-s-e"));
        assert!(of("u", "users") > of("u", "a users"));
        assert_eq!(of("\\", "a/b"), of("/", "a\\b"));
    }
}
