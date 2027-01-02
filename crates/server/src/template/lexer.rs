//! Splitting a Template into text and tags, with Handlebars' whitespace rules.

use std::ops::Range;

use super::Error;
use super::value::parse_number;

#[derive(Debug, PartialEq)]
pub(super) enum Token {
    /// A path or a name, as written.
    Path(Path),
    Text(String),
    Number(f64),
    Open,
    Close,
    Equals,
    Pipe,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Path {
    /// Written with `@`.
    pub(super) data: bool,
    /// How many `../` lead it.
    pub(super) up: usize,
    /// Starts with `this` or `.`, so it never names a Helper or block parameter.
    pub(super) scoped: bool,
    pub(super) parts: Vec<Box<str>>,
    pub(super) original: Box<str>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Kind {
    Mustache {
        escaped: bool,
    },
    Open,
    OpenInverse,
    Else,
    Close,
    Comment,
    /// A whole `{{{{name}}}}…{{{{/name}}}}` block.
    Raw,
}

#[derive(Debug)]
pub(super) struct Tag {
    pub(super) kind: Kind,
    pub(super) tokens: Vec<Token>,
    pub(super) line: usize,
    /// The bytes of the source it takes.
    pub(super) span: Range<usize>,
    /// The content of a raw block.
    pub(super) raw: Box<str>,
    strip_left: bool,
    strip_right: bool,
}

#[derive(Debug)]
pub(super) enum Piece {
    Text(String),
    Tag(Tag),
}

const NOT_IN_NAMES: &str = "!\"#%&'()*+,./;<=>@[\\]^`{|}~";

fn in_name(c: char) -> bool {
    !c.is_whitespace() && !NOT_IN_NAMES.contains(c)
}

struct Lexer<'a> {
    rest: &'a str,
    line: usize,
}

pub(super) fn pieces(source: &str) -> Result<Vec<Piece>, Error> {
    let mut lexer = Lexer {
        rest: source,
        line: 1,
    };
    let mut pieces = Vec::new();
    let mut text = String::new();
    while let Some(start) = lexer.rest.find("{{") {
        let before = lexer.take(start);
        // `\{{` is literal up to the next `{{`; `\\{{` is a backslash and then a tag.
        if let Some(before) = before.strip_suffix("\\\\") {
            text.push_str(before);
            text.push('\\');
        } else if let Some(before) = before.strip_suffix('\\') {
            text.push_str(before);
            text.push_str(lexer.literal());
            continue;
        } else {
            text.push_str(before);
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
        }
        let from = source.len() - lexer.rest.len();
        let mut tag = lexer.tag()?;
        tag.span = from..source.len() - lexer.rest.len();
        pieces.push(Piece::Tag(tag));
    }
    text.push_str(lexer.rest);
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    strip_whitespace(&mut pieces);
    Ok(pieces)
}

impl<'a> Lexer<'a> {
    fn take(&mut self, length: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(length);
        self.line += taken.matches('\n').count();
        self.rest = rest;
        taken
    }

    fn eat(&mut self, prefix: &str) -> bool {
        let found = self.rest.starts_with(prefix);
        if found {
            self.take(prefix.len());
        }
        found
    }

    fn error(&self, message: &str) -> Error {
        Error::new(format!("Parse error on line {}: {message}", self.line))
    }

    /// The text of an escaped tag, up to where another one starts.
    fn literal(&mut self) -> &'a str {
        let after = self.rest.get(2..).and_then(|rest| rest.find("{{"));
        let mut end = after.map_or(self.rest.len(), |end| end + 2);
        // Leaves the backslashes of the next tag to it.
        if after.is_some() {
            end -= self.rest[..end]
                .chars()
                .rev()
                .take_while(|&c| c == '\\')
                .take(2)
                .count();
        }
        self.take(end)
    }

    fn tag(&mut self) -> Result<Tag, Error> {
        let line = self.line;
        let mut tag = Tag {
            kind: Kind::Mustache { escaped: true },
            tokens: Vec::new(),
            line,
            span: 0..0,
            raw: "".into(),
            strip_left: false,
            strip_right: false,
        };
        if self.eat("{{{{") {
            self.raw_block(&mut tag)?;
            return Ok(tag);
        }
        self.eat("{{");
        tag.strip_left = self.eat("~");
        if self.eat("!") {
            tag.kind = Kind::Comment;
            tag.strip_right = self.comment()?;
            return Ok(tag);
        }
        tag.kind = self.kind()?;
        let triple = tag.kind == (Kind::Mustache { escaped: false }) && self.eat("{");
        tag.tokens = self.expression()?;
        // Handlebars reads `}}}` as the end of a `{{{` tag, wherever it stands.
        let unescaped = self.rest.starts_with("}}}") || self.rest.starts_with("}~}}");
        if triple != unescaped {
            return Err(self.error(if triple {
                "expected `}}}`"
            } else {
                "expected `}}`"
            }));
        }
        if triple {
            self.take(1);
        }
        tag.strip_right = self.eat("~");
        if !self.eat("}}") {
            return Err(self.error("expected `}}`"));
        }
        // `{{else}}` and `{{^}}`, with or without a chained block.
        if tag.kind == (Kind::Mustache { escaped: true })
            && matches!(tag.tokens.first(), Some(Token::Path(path)) if &*path.original == "else")
        {
            tag.kind = Kind::Else;
            tag.tokens.remove(0);
        }
        if tag.kind == Kind::OpenInverse && tag.tokens.is_empty() {
            tag.kind = Kind::Else;
        }
        Ok(tag)
    }

    fn kind(&mut self) -> Result<Kind, Error> {
        if self.rest.starts_with('{') {
            return Ok(Kind::Mustache { escaped: false });
        }
        if self.eat("&") {
            return Ok(Kind::Mustache { escaped: false });
        }
        if self.rest.starts_with('>') || self.rest.starts_with("#>") {
            return Err(self.error("partials are not supported"));
        }
        if self.rest.starts_with('*') || self.rest.starts_with("#*") {
            return Err(self.error("decorators are not supported"));
        }
        let kinds = [
            ("#", Kind::Open),
            ("^", Kind::OpenInverse),
            ("/", Kind::Close),
        ];
        let found = kinds.into_iter().find(|(mark, _)| self.eat(mark));
        Ok(found.map_or(Kind::Mustache { escaped: true }, |(_, kind)| kind))
    }

    /// Skips the rest of a comment and says whether it strips the whitespace after it.
    fn comment(&mut self) -> Result<bool, Error> {
        let long = self.eat("--");
        let mut from = 0;
        while let Some(found) = self.rest[from..].find("}}") {
            let end = from + found;
            let body = &self.rest[..end];
            let strip = body.ends_with('~');
            if !long || body.trim_end_matches('~').ends_with("--") {
                self.take(end + 2);
                return Ok(strip);
            }
            from = end + 1;
        }
        Err(self.error("unclosed comment"))
    }

    fn raw_block(&mut self, tag: &mut Tag) -> Result<(), Error> {
        tag.kind = Kind::Raw;
        tag.tokens = self.expression()?;
        let Some(Token::Path(name)) = tag.tokens.first() else {
            return Err(self.error("a raw block needs a name"));
        };
        let close = format!("{{{{{{{{/{}}}}}}}}}", name.original);
        if !self.eat("}}}}") {
            return Err(self.error("expected `}}}}`"));
        }
        let Some(end) = self.rest.find(&close) else {
            return Err(self.error("unclosed raw block"));
        };
        tag.raw = self.take(end).into();
        self.take(close.len());
        Ok(())
    }

    /// The tokens up to the `}}` that ends the tag.
    fn expression(&mut self) -> Result<Vec<Token>, Error> {
        let mut tokens = Vec::new();
        loop {
            let trimmed = self.rest.trim_start();
            self.take(self.rest.len() - trimmed.len());
            let Some(first) = self.rest.chars().next() else {
                return Err(self.error("unclosed tag"));
            };
            let single = match first {
                '}' | '~' => return Ok(tokens),
                '(' => Token::Open,
                ')' => Token::Close,
                '=' => Token::Equals,
                '|' => Token::Pipe,
                '"' | '\'' => {
                    tokens.push(Token::Text(self.quoted(first)?));
                    continue;
                }
                _ => {
                    tokens.push(self.word()?);
                    continue;
                }
            };
            self.take(1);
            tokens.push(single);
        }
    }

    /// Only the quote itself can be escaped; every other backslash stays.
    fn quoted(&mut self, quote: char) -> Result<String, Error> {
        self.take(1);
        let mut text = String::new();
        let mut chars = self.rest.char_indices().peekable();
        while let Some((index, c)) = chars.next() {
            if c == quote {
                self.take(index + 1);
                return Ok(text);
            }
            let escaped = c == '\\' && chars.peek().is_some_and(|&(_, next)| next == quote);
            if escaped {
                chars.next();
                text.push(quote);
            } else {
                text.push(c);
            }
        }
        Err(self.error("unclosed string"))
    }

    fn number(&mut self) -> Option<Token> {
        let digits =
            |text: &str| text.len() - text.trim_start_matches(|c| char::is_ascii_digit(&c)).len();
        let sign = usize::from(self.rest.starts_with('-'));
        let mut end = sign + digits(&self.rest[sign..]);
        if end == sign {
            return None;
        }
        if let Some(fraction) = self.rest[end..].strip_prefix('.') {
            let length = digits(fraction);
            if length > 0 {
                end += 1 + length;
            }
        }
        let next = self.rest[end..].chars().next();
        if next.is_some_and(|c| !(c.is_whitespace() || "}~)|=".contains(c))) {
            return None;
        }
        Some(Token::Number(parse_number(self.take(end))))
    }

    /// A number, or a path such as `this`, `../a.b`, `@index` or `a.[b c]`.
    fn word(&mut self) -> Result<Token, Error> {
        if let Some(number) = self.number() {
            return Ok(number);
        }
        let whole = self.rest;
        let mut path = Path {
            data: self.eat("@"),
            ..Path::default()
        };
        while self.eat("../") || (self.rest.starts_with("..") && self.eat("..")) {
            path.up += 1;
            path.scoped = true;
        }
        self.segments(&mut path)?;
        let length = whole.len() - self.rest.len();
        if length == 0 {
            let c = whole.chars().next().unwrap_or(' ');
            return Err(self.error(&format!("unexpected `{c}`")));
        }
        path.original = whole[..length].into();
        Ok(Token::Path(path))
    }

    fn segments(&mut self, path: &mut Path) -> Result<(), Error> {
        let mut first = true;
        loop {
            if self.eat("[") {
                path.parts.push(self.bracketed()?.into());
            } else {
                let end = self.rest.find(|c| !in_name(c)).unwrap_or(self.rest.len());
                let name = self.take(end);
                if first && name == "this" {
                    path.scoped = true;
                } else if !name.is_empty() {
                    path.parts.push(name.into());
                } else if first && path.up == 0 && self.rest.starts_with('.') {
                    path.scoped = true;
                }
            }
            first = false;
            // A separator; `.` alone is `this`.
            if !(self.eat(".") || self.eat("/")) {
                return Ok(());
            }
        }
    }

    fn bracketed(&mut self) -> Result<String, Error> {
        let mut name = String::new();
        let mut chars = self.rest.char_indices().peekable();
        while let Some((index, c)) = chars.next() {
            match c {
                ']' => {
                    self.take(index + 1);
                    return Ok(name);
                }
                '\\' => match chars.next_if(|&(_, next)| next == ']' || next == '\\') {
                    Some((_, next)) => name.push(next),
                    None => name.push(c),
                },
                _ => name.push(c),
            }
        }
        Err(self.error("unclosed `[`"))
    }
}

/// Whether only whitespace is before the tag at `index` on its line.
fn blank_before(pieces: &[Piece], index: usize) -> bool {
    match index.checked_sub(1).map(|before| &pieces[before]) {
        None => true,
        Some(Piece::Tag(_)) => false,
        Some(Piece::Text(text)) => {
            let indent = text.trim_end_matches([' ', '\t', '\r']);
            ends_line(text) || (index == 1 && indent.trim().is_empty())
        }
    }
}

/// Whether the whitespace at the end of `text` holds a newline.
fn ends_line(text: &str) -> bool {
    text[text.trim_end().len()..].contains('\n')
}

/// Whether only whitespace is after the tag at `index` on its line.
fn blank_after(pieces: &[Piece], index: usize) -> bool {
    match pieces.get(index + 1) {
        None => true,
        Some(Piece::Tag(_)) => false,
        Some(Piece::Text(text)) => {
            let blank = text.len() - text.trim_start().len();
            text[..blank].contains('\n') || (index + 2 == pieces.len() && blank == text.len())
        }
    }
}

/// A block that is open.
#[derive(Default)]
struct Opened {
    /// It has an `{{else …}}` that opens another.
    chained: bool,
    /// Whether the first branch such an `{{else …}}` opened ended a line.
    first_ended_line: Option<bool>,
}

#[derive(Clone, Copy, Default)]
struct Strip {
    /// All whitespace, from `~`.
    all: bool,
    /// The rest of the line, for a tag alone on it.
    line: bool,
}

/// What each piece loses at its (start, end) because of the tags around it.
fn strips(pieces: &[Piece]) -> Vec<(Strip, Strip)> {
    let mut strips = vec![(Strip::default(), Strip::default()); pieces.len()];
    let mut open: Vec<Opened> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let Piece::Tag(tag) = piece else { continue };
        let ended_line = || {
            let before = index.checked_sub(1).map(|before| &pieces[before]);
            matches!(before, Some(Piece::Text(text)) if ends_line(text))
        };
        let mut chain_end = None;
        match tag.kind {
            Kind::Open | Kind::OpenInverse => open.push(Opened::default()),
            Kind::Else => {
                if let Some(block) = open.last_mut() {
                    if block.chained {
                        block.first_ended_line.get_or_insert_with(ended_line);
                    }
                    block.chained |= !tag.tokens.is_empty();
                }
            }
            Kind::Close => {
                chain_end = open
                    .pop()
                    .filter(|block| block.chained)
                    .map(|block| block.first_ended_line.unwrap_or_else(ended_line));
            }
            _ => {}
        }
        let prints = matches!(tag.kind, Kind::Mustache { .. } | Kind::Raw);
        let alone = !prints && blank_before(pieces, index) && blank_after(pieces, index);
        // As in Handlebars, the `{{/…}}` of an `{{else …}}` chain never takes its indentation,
        // and takes the rest of its line if the chain's first branch ended one.
        let (line_before, line_after) = match chain_end {
            Some(ended) => (false, ended && blank_after(pieces, index)),
            None => (alone, alone),
        };
        if let Some(before) = index.checked_sub(1) {
            strips[before].1 = Strip {
                all: tag.strip_left,
                line: line_before,
            };
        }
        if let Some(after) = strips.get_mut(index + 1) {
            after.0 = Strip {
                all: tag.strip_right,
                line: line_after,
            };
        }
    }
    strips
}

fn strip_whitespace(pieces: &mut [Piece]) {
    let strips = strips(pieces);
    for (piece, (start, end)) in pieces.iter_mut().zip(strips) {
        let Piece::Text(text) = piece else { continue };
        let mut kept = text.as_str();
        if start.all {
            kept = kept.trim_start();
        } else if start.line {
            let rest = kept.trim_start_matches([' ', '\t']);
            let rest = rest.strip_prefix('\r').unwrap_or(rest);
            kept = rest.strip_prefix('\n').unwrap_or(rest);
        }
        if end.all {
            kept = kept.trim_end();
        } else if end.line {
            kept = kept.trim_end_matches([' ', '\t']);
        }
        *text = kept.to_owned();
    }
}
