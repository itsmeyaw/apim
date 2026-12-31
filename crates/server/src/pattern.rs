//! Route paths, with the syntax of path-to-regexp 8 and Mockoon's conversion of older syntax.
//!
//! Ported from path-to-regexp 8.4.2 and Mockoon's `express5PathConvert`, both MIT licence, see
//! `THIRD_PARTY_NOTICES.md`. The result is the same regular expression, so that the same paths
//! match.

use std::cell::Cell;

use regress::Regex;

use crate::request::percent_decode;
use crate::template::value::{Object, Value};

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
    /// The name of each capture group of `regex`, and whether it is a wildcard.
    names: Vec<(String, bool)>,
}

impl Pattern {
    pub(crate) fn new(path: &str) -> Result<Self, PatternError> {
        let chars: Vec<char> = convert_old_syntax(path)?.chars().collect();
        let tokens = Parser {
            chars: &chars,
            index: 0,
        }
        .tokens(None, 0)?;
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
                Token::Param(name) => Some((name.clone(), false)),
                Token::Wildcard(name) => Some((name.clone(), true)),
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

    /// The parameters of a path that matches, decoded as Express decodes them.
    pub(crate) fn params(&self, path: &str) -> Vec<(String, String)> {
        let params = self.captured(path);
        params
            .map(|(name, value, _)| (name.to_owned(), decoded(value)))
            .collect()
    }

    /// Express's `req.params`, in which a wildcard is the list of its segments.
    pub(crate) fn template_params(&self, path: &str) -> Object {
        let params = self.captured(path).map(|(name, value, wildcard)| {
            let value = if wildcard {
                let segments = value.split('/').map(|one| Value::string(decoded(one)));
                Value::shallow_array(segments.collect())
            } else {
                Value::string(decoded(value))
            };
            (name.into(), value)
        });
        params.collect()
    }

    /// Each parameter as it is in `path`: its name, value and whether it is a wildcard.
    fn captured<'a>(&'a self, path: &'a str) -> impl Iterator<Item = (&'a str, &'a str, bool)> {
        let found = (!self.names.is_empty())
            .then(|| self.regex.find(path))
            .flatten();
        found.into_iter().flat_map(move |found| {
            let values: Vec<_> = found.groups().skip(1).collect();
            let params = self.names.iter().zip(values);
            params.filter_map(move |((name, wildcard), range)| {
                Some((name.as_str(), &path[range?], *wildcard))
            })
        })
    }
}

fn decoded(value: &str) -> String {
    percent_decode(value).unwrap_or_else(|| value.to_owned())
}

/// Mockoon's rewrite of the syntax of Express 4 (`*`, `:id?`, `(ab)?`, …).
fn convert_old_syntax(path: &str) -> Result<String, regress::Error> {
    let wildcards = Cell::new(0);
    let mut path = Regex::new(r#"(^|/)\*(?![A-Za-z0-9_"])"#)?.replace_all_with(path, |found| {
        let number = wildcards.replace(wildcards.get() + 1);
        let slash = if found.as_str(path).starts_with('/') {
            "/"
        } else {
            ""
        };
        format!("{slash}*wildcard{number}")
    });
    for (pattern, replacement) in [
        (r"(?<!\\)\(([^)]+)\)\?", "{$1}"),
        (r"(?<!\\)\(([^)]+)\)", "{$1}"),
        (r"([/.~-]):([A-Za-z_$][A-Za-z0-9_$]*)\?", "{$1:$2}"),
        (r":([A-Za-z_$][A-Za-z0-9_$]*)\+", "*$1"),
        (r"/:([A-Za-z_$][A-Za-z0-9_$]*)\*", "{/*$1}"),
        (r"(?<!\\)([a-zA-Z0-9_])\?", "{$1}"),
        (r"(?<!\\)([a-zA-Z0-9_])\+", "$1{$1}"),
    ] {
        path = Regex::new(pattern)?.replace_all(&path, replacement);
    }
    Ok(path)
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
