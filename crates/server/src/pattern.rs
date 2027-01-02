//! Route paths, with the syntax of path-to-regexp 8 and Mockoon's conversion of older syntax.
//!
//! Ported from path-to-regexp 8.4.2 and Mockoon's `express5PathConvert`, both MIT licence, see
//! `THIRD_PARTY_NOTICES.md`. The result is the same regular expression, so that the same paths
//! match.

use std::cell::Cell;
use std::sync::LazyLock;

use regress::Regex;

use crate::request::percent_decode;

const MAX_COMBINATIONS: usize = 256;
/// Deeper groups could not be told apart within `MAX_COMBINATIONS`, and would exhaust the stack.
const MAX_DEPTH: usize = 32;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PatternError {
    #[error("Unexpected {0} at index {1}")]
    Unexpected(char, usize),
    #[error("Unexpected end of the path")]
    End,
    #[error("Missing parameter name at index {0}")]
    MissingName(usize),
    #[error("Missing text between two parameters")]
    MissingText,
    #[error("Too many optional parts")]
    TooComplex,
    #[error("{0}")]
    Regex(#[from] regress::Error),
}

pub(crate) struct Pattern {
    regex: Regex,
    /// The name of each capture group of `regex`.
    names: Vec<String>,
}

impl Pattern {
    pub(crate) fn new(path: &str) -> Result<Self, PatternError> {
        let tokens = parse(path)?;
        let sequences = combinations(&tokens)?;
        let sources = sequences
            .iter()
            .map(|sequence| source(sequence))
            .collect::<Result<Vec<_>, _>>()?;
        // Ignores case and an optional trailing slash, Express's defaults.
        let pattern = format!("^(?:{})(?:\\/$)?$", sources.join("|"));
        let names = sequences
            .iter()
            .flatten()
            .filter_map(|token| match token {
                Token::Param(name) | Token::Wildcard(name) => Some(name.clone()),
                Token::Text(_) | Token::Group(_) => None,
            })
            .collect();
        Ok(Self {
            regex: Regex::with_flags(&pattern, "i")?,
            names,
        })
    }

    pub(crate) fn matches(&self, path: &str) -> bool {
        self.regex.find(path).is_some()
    }

    /// The parameters of a path that matches, decoded as Express decodes them. A wildcard is its
    /// segments as one text, as Mockoon joins them.
    pub(crate) fn params(&self, path: &str) -> Vec<(String, String)> {
        let found = (!self.names.is_empty())
            .then(|| self.regex.find(path))
            .flatten();
        let Some(found) = found else {
            return Vec::new();
        };
        let values = self.names.iter().zip(found.groups().skip(1));
        values
            .filter_map(|(name, range)| Some((name.clone(), decoded(&path[range?]))))
            .collect()
    }
}

/// A character this path needs and no request path holds: `?` and `#` end a path, and the server
/// refuses the others.
pub(crate) fn never_requested(path: &str) -> Result<Option<char>, PatternError> {
    let tokens = parse(path)?;
    let never = |c: &char| "?#<>`".contains(*c) || c.is_ascii_control();
    // An optional part can be left out.
    Ok(tokens.iter().find_map(|token| match token {
        Token::Text(text) => text.chars().find(never),
        _ => None,
    }))
}

/// Stands for what a request may have in the place of a parameter. No path holds it.
pub(crate) const ANY: &str = "\u{1}";

/// What the paths that one way of a path matches start with.
pub(crate) struct Start {
    /// In lower case, and [`ANY`] for one with a parameter.
    pub(crate) segments: Vec<String>,
    /// Whether more segments may follow.
    pub(crate) open: bool,
}

/// What tells which requests a path is for, without compiling it: for each way to take or leave its
/// optional parts.
#[derive(Default)]
pub(crate) struct Outline {
    pub(crate) starts: Vec<Start>,
    /// Paths it matches: for each way one, or two with a wildcard, which may be one segment or
    /// many. Another path that matches all of these is taken to match whatever this one does.
    pub(crate) samples: Vec<String>,
}

impl Outline {
    pub(crate) fn new(path: &str) -> Result<Self, PatternError> {
        let mut outline = Self::default();
        for sequence in combinations(&parse(path)?)? {
            let wildcard = sequence
                .iter()
                .position(|token| matches!(token, Token::Wildcard(_)));
            outline.starts.push(start(&sequence, wildcard));
            outline.samples.push(sample(&sequence, ANY));
            if wildcard.is_some() {
                let many = [ANY; MANY].join("/");
                outline.samples.push(sample(&sequence, &many));
            }
        }
        // The server joins slashes before it looks for a Route.
        outline.samples.retain(|sample| !sample.contains("//"));
        Ok(outline)
    }
}

/// The segments of a path that are looked at to tell it from others.
const DEPTH: usize = 32;
/// More segments than a path has parameters.
const MANY: usize = 12;

fn start(tokens: &[&Token], wildcard: Option<usize>) -> Start {
    let fixed = &tokens[..wildcard.unwrap_or(tokens.len())];
    let text = sample(fixed, ANY).to_ascii_lowercase();
    let text = text.trim_end_matches('/');
    let all = text.split('/').skip(1);
    // Case is ignored beyond ASCII too, in ways of its own.
    let simple = all.clone().take(DEPTH).take_while(|one| one.is_ascii());
    let mut segments: Vec<String> = simple
        .map(|one| if one.contains(ANY) { ANY } else { one }.to_owned())
        .collect();
    let open = wildcard.is_some() || segments.len() < all.count();
    // A wildcard may go on with the last one.
    if open {
        segments.pop();
    }
    Start { segments, open }
}

fn sample(tokens: &[&Token], wildcard: &str) -> String {
    let parts = tokens.iter().map(|token| match token {
        Token::Text(text) => text,
        Token::Param(_) => ANY,
        Token::Wildcard(_) => wildcard,
        // `combinations` has removed them.
        Token::Group(_) => "",
    });
    parts.collect()
}

fn decoded(value: &str) -> String {
    percent_decode(value).unwrap_or_else(|| value.to_owned())
}

/// Mockoon's rewrite of the syntax of Express 4 (`*`, `:id?`, `(ab)?`, …).
fn convert_old_syntax(path: &str) -> Result<String, regress::Error> {
    // Most paths have none of it.
    if !path.contains(['*', '(', '?', '+']) {
        return Ok(path.to_owned());
    }
    let (wildcard, others) = match &*OLD_SYNTAX {
        Ok(found) => found,
        Err(error) => return Err(error.clone()),
    };
    let wildcards = Cell::new(0);
    let mut path = wildcard.replace_all_with(path, |found| {
        let number = wildcards.replace(wildcards.get() + 1);
        let slash = if found.as_str(path).starts_with('/') {
            "/"
        } else {
            ""
        };
        format!("{slash}*wildcard{number}")
    });
    for (pattern, replacement) in others {
        path = pattern.replace_all(&path, replacement);
    }
    Ok(path)
}

/// What finds a wildcard without a name, and the rest of the old syntax with what replaces it.
type OldSyntax = (Regex, Vec<(Regex, &'static str)>);

/// Compiled once, as that takes far longer than looking for them.
static OLD_SYNTAX: LazyLock<Result<OldSyntax, regress::Error>> = LazyLock::new(|| {
    let others = [
        (r"(?<!\\)\(([^)]+)\)\?", "{$1}"),
        (r"(?<!\\)\(([^)]+)\)", "{$1}"),
        (r"([/.~-]):([A-Za-z_$][A-Za-z0-9_$]*)\?", "{$1:$2}"),
        (r":([A-Za-z_$][A-Za-z0-9_$]*)\+", "*$1"),
        (r"/:([A-Za-z_$][A-Za-z0-9_$]*)\*", "{/*$1}"),
        (r"(?<!\\)([a-zA-Z0-9_])\?", "{$1}"),
        (r"(?<!\\)([a-zA-Z0-9_])\+", "$1{$1}"),
    ];
    let others = others.map(|(pattern, with)| Ok((Regex::new(pattern)?, with)));
    Ok((
        Regex::new(r#"(^|/)\*(?![A-Za-z0-9_"])"#)?,
        others.into_iter().collect::<Result<_, _>>()?,
    ))
});

fn parse(path: &str) -> Result<Vec<Token>, PatternError> {
    let chars: Vec<char> = convert_old_syntax(path)?.chars().collect();
    let mut parser = Parser {
        chars: &chars,
        index: 0,
    };
    parser.tokens(None, 0)
}

enum Token {
    Text(String),
    Param(String),
    Wildcard(String),
    /// An optional part.
    Group(Vec<Token>),
}

struct Parser<'a> {
    chars: &'a [char],
    index: usize,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<char> {
        let next = self.chars.get(self.index).copied();
        self.index += usize::from(next.is_some());
        next
    }

    fn tokens(&mut self, end: Option<char>, depth: usize) -> Result<Vec<Token>, PatternError> {
        let mut tokens = Vec::new();
        let mut text = String::new();
        let closed = loop {
            let Some(value) = self.next() else {
                break end.is_none();
            };
            if Some(value) == end {
                break true;
            }
            let token = match value {
                '\\' => {
                    text.push(self.next().ok_or(PatternError::End)?);
                    continue;
                }
                ':' | '*' => {
                    let name = self.name()?;
                    if value == ':' {
                        Token::Param(name)
                    } else {
                        Token::Wildcard(name)
                    }
                }
                '{' if depth < MAX_DEPTH => Token::Group(self.tokens(Some('}'), depth + 1)?),
                '{' => return Err(PatternError::TooComplex),
                '}' | '(' | ')' | '[' | ']' | '+' | '?' | '!' => {
                    return Err(PatternError::Unexpected(value, self.index - 1));
                }
                _ => {
                    text.push(value);
                    continue;
                }
            };
            if !text.is_empty() {
                tokens.push(Token::Text(std::mem::take(&mut text)));
            }
            tokens.push(token);
        };
        if !text.is_empty() {
            tokens.push(Token::Text(text));
        }
        if closed {
            Ok(tokens)
        } else {
            Err(PatternError::End)
        }
    }

    /// Reads the name of a parameter: an identifier or a quoted string.
    fn name(&mut self) -> Result<String, PatternError> {
        let start = self.index;
        let starts = |c: char| c.is_alphabetic() || c == '$' || c == '_';
        let continues = |c: char| starts(c) || c.is_numeric() || c == '\u{200c}' || c == '\u{200d}';
        match self.chars.get(self.index) {
            Some(&first) if starts(first) => {
                while self.chars.get(self.index).is_some_and(|&c| continues(c)) {
                    self.index += 1;
                }
                Ok(self.chars[start..self.index].iter().collect())
            }
            Some('"') => {
                self.index += 1;
                let mut name = String::new();
                loop {
                    match self.next().ok_or(PatternError::End)? {
                        '"' => break,
                        '\\' => name.extend(self.next()),
                        c => name.push(c),
                    }
                }
                if name.is_empty() {
                    return Err(PatternError::MissingName(start));
                }
                Ok(name)
            }
            _ => Err(PatternError::MissingName(start)),
        }
    }
}

/// Every way of taking or leaving the optional parts, taking them first.
fn combinations(tokens: &[Token]) -> Result<Vec<Vec<&Token>>, PatternError> {
    let mut sequences: Vec<Vec<&Token>> = vec![Vec::new()];
    for token in tokens {
        if let Token::Group(inner) = token {
            let mut inner = combinations(inner)?;
            inner.push(Vec::new());
            if sequences.len() * inner.len() > MAX_COMBINATIONS {
                return Err(PatternError::TooComplex);
            }
            sequences = sequences
                .iter()
                .flat_map(|start| inner.iter().map(|end| [&start[..], end].concat()))
                .collect();
        } else {
            for sequence in &mut sequences {
                sequence.push(token);
            }
        }
    }
    Ok(sequences)
}

/// The regular expression for one combination.
fn source(tokens: &[&Token]) -> Result<String, PatternError> {
    let mut result = String::new();
    // The text since the last capture, and since the last wildcard.
    let mut backtrack = String::new();
    let mut wildcard_backtrack = String::new();
    let mut after_capture = false;
    let mut after_wildcard = false;
    let (mut param_in_segment, mut wildcard_in_segment) = (false, false);
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Text(text) => {
                result.push_str(&escape(text));
                backtrack.push_str(text);
                if after_wildcard {
                    wildcard_backtrack.push_str(text);
                }
                if text.contains('/') {
                    (param_in_segment, wildcard_in_segment) = (false, false);
                }
            }
            Token::Param(_) | Token::Wildcard(_) => {
                if after_capture && backtrack.is_empty() {
                    return Err(PatternError::MissingText);
                }
                after_capture = true;
                after_wildcard = matches!(token, Token::Wildcard(_));
                let capture = if after_wildcard {
                    let capture = if wildcard_in_segment {
                        format!("({}+)", negate(&backtrack, ""))
                    } else if wildcard_backtrack.is_empty() {
                        "([^]+)".to_owned()
                    } else {
                        format!(
                            "({}+|{}+)",
                            negate(&wildcard_backtrack, ""),
                            negate("/", "")
                        )
                    };
                    wildcard_backtrack.clear();
                    wildcard_in_segment = true;
                    capture
                } else {
                    let capture = if wildcard_in_segment {
                        format!("({}+)", negate("/", &backtrack))
                    } else if wildcard_later_in_segment(&tokens[index + 1..]) {
                        format!("({}+)", negate("/", &text_after(&tokens[index + 1..])))
                    } else if param_in_segment {
                        format!("({}+|{})", negate("/", &backtrack), escape(&backtrack))
                    } else {
                        format!("({}+)", negate("/", ""))
                    };
                    param_in_segment = true;
                    capture
                };
                result.push_str(&capture);
                backtrack.clear();
            }
            // `combinations` has removed them.
            Token::Group(_) => {}
        }
    }
    Ok(result)
}

fn wildcard_later_in_segment(tokens: &[&Token]) -> bool {
    tokens
        .iter()
        .take_while(|token| !matches!(token, Token::Text(text) if text.contains('/')))
        .any(|token| matches!(token, Token::Wildcard(_)))
}

fn text_after(tokens: &[&Token]) -> String {
    tokens
        .iter()
        .map_while(|token| match token {
            Token::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Matches one character that does not begin `a` or `b`, which stops the captures from
/// backtracking over the text around them.
fn negate(a: &str, b: &str) -> String {
    let length = |text: &str| text.encode_utf16().count();
    let (a, b) = if length(b) > length(a) {
        (b, a)
    } else {
        (a, b)
    };
    let b = if a == b { "" } else { b };
    if length(b) > 1 {
        format!("(?:(?!{}|{})[^])", escape(a), escape(b))
    } else if length(a) > 1 {
        format!("(?:(?!{})[^{}])", escape(a), escape(b))
    } else {
        format!("[^{}{}]", escape(a), escape(b))
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if ".+*?^${}()[]|/\\".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}
