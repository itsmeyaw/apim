//! Laying out JSON, also when it is a Template that makes JSON. Only the whitespace between its
//! parts changes: writing a parsed value again would round large numbers, and rendering it would
//! lose the Template.

use std::iter::Peekable;
use std::ops::Range;
use std::slice::Iter;

use mockaw_server::{TagRole, template_tags};
use serde_json::Value;

type Tags<'a> = Peekable<Iter<'a, (Range<usize>, TagRole)>>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Close,
    Comma,
    Colon,
    /// A number or a name outside strings and tags that stands alone.
    Word,
    /// What is kept as written: a string, a tag that writes, a block on one line without
    /// brackets, and any of these written together.
    Atom,
    /// A tag of a block, or a comment.
    Tag(TagRole),
}

/// What stands between two parts.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    None,
    Space,
    Line,
}

#[derive(Clone, Copy)]
struct Part {
    start: usize,
    end: usize,
    kind: Kind,
    /// What was before it as written.
    gap: Gap,
    line: usize,
}

/// Adds `part`, joined to the one before it if nothing parts them.
fn push(parts: &mut Vec<Part>, part: Part) {
    let text = |kind| matches!(kind, Kind::Atom | Kind::Word);
    match parts.last_mut() {
        Some(last) if part.gap == Gap::None && text(last.kind) && text(part.kind) => {
            last.end = part.end;
            last.kind = Kind::Atom;
        }
        _ => parts.push(part),
    }
}

/// Where the string that starts at `start` ends. Tags in it may hold quotes of their own.
fn string_end(text: &str, start: usize, tags: &mut Tags<'_>, line: usize) -> Result<usize, String> {
    let crossed = || format!("A block begins or ends inside a string at line {line}");
    let mut at = start + 1;
    let mut blocks = 0_usize;
    loop {
        if let Some((span, role)) = tags.next_if(|(span, _)| span.start == at) {
            match role {
                TagRole::Open => blocks += 1,
                TagRole::Close => blocks = blocks.checked_sub(1).ok_or_else(crossed)?,
                TagRole::Else if blocks == 0 => return Err(crossed()),
                TagRole::Else | TagRole::Value | TagRole::Comment => {}
            }
            at = span.end;
            continue;
        }
        match text.as_bytes().get(at) {
            Some(b'"') if blocks == 0 => return Ok(at + 1),
            Some(b'"') => return Err(crossed()),
            // Handlebars reads a tag after `\\\`, which would otherwise be taken as escaped.
            Some(b'\\') if tags.peek().is_some_and(|(span, _)| span.start == at + 1) => at += 1,
            Some(b'\\') => at += 2,
            Some(b'\n') | None => return Err(format!("A string is not closed at line {line}")),
            Some(_) => at += 1,
        }
    }
}

fn split(text: &str, tags: &[(Range<usize>, TagRole)]) -> Result<Vec<Part>, String> {
    let bytes = text.as_bytes();
    let ends_word = |byte: &u8| byte.is_ascii_whitespace() || b"{}[],:\"".contains(byte);
    let mut tags = tags.iter().peekable();
    let mut parts = Vec::new();
    let (mut at, mut line, mut gap) = (0, 1, Gap::None);
    while let Some(&byte) = bytes.get(at) {
        if byte.is_ascii_whitespace() {
            if byte == b'\n' {
                line += 1;
                gap = Gap::Line;
            } else if gap == Gap::None {
                gap = Gap::Space;
            }
            at += 1;
            continue;
        }
        let (end, kind) = if let Some((span, role)) = tags.next_if(|(span, _)| span.start == at) {
            let kind = match role {
                TagRole::Value => Kind::Atom,
                role => Kind::Tag(*role),
            };
            (span.end, kind)
        } else {
            match byte {
                b'{' | b'[' => (at + 1, Kind::Open),
                b'}' | b']' => (at + 1, Kind::Close),
                b',' => (at + 1, Kind::Comma),
                b':' => (at + 1, Kind::Colon),
                b'"' => (string_end(text, at, &mut tags, line)?, Kind::Atom),
                _ => {
                    let rest = bytes[at..].iter().position(ends_word);
                    let end = rest.map_or(bytes.len(), |length| at + length);
                    let word = &text[at..end];
                    // Text such as XML must not pass for JSON.
                    let number = word.bytes().all(|b| b"0123456789+-.eE".contains(&b));
                    if !number && !matches!(word, "true" | "false" | "null") {
                        return Err(format!("`{word}` is not JSON at line {line}"));
                    }
                    (end, Kind::Word)
                }
            }
        };
        let part = Part {
            start: at,
            end,
            kind,
            gap,
            line,
        };
        push(&mut parts, part);
        line += text[at..end].matches('\n').count();
        (at, gap) = (end, Gap::None);
    }
    Ok(parts)
}

/// The index of the part that closes the block `parts` begins with, if the block is on one line
/// and holds no brackets.
fn inline_block(text: &str, parts: &[Part]) -> Option<usize> {
    let mut blocks = 0_usize;
    for (index, part) in parts.iter().enumerate() {
        match part.kind {
            Kind::Open | Kind::Close => return None,
            Kind::Tag(TagRole::Open) => blocks += 1,
            Kind::Tag(TagRole::Close) => blocks = blocks.saturating_sub(1),
            _ => {}
        }
        if blocks == 0 {
            let start = parts.first()?.start;
            return (!text[start..part.end].contains('\n')).then_some(index);
        }
    }
    None
}

/// Makes one part of each block such as `{{#unless @last}},{{/unless}}`.
fn keep_inline_blocks(text: &str, parts: &[Part]) -> Vec<Part> {
    let mut kept = Vec::with_capacity(parts.len());
    let mut index = 0;
    while let Some(&(mut part)) = parts.get(index) {
        if part.kind == Kind::Tag(TagRole::Open)
            && let Some(length) = inline_block(text, &parts[index..])
        {
            part.end = parts[index + length].end;
            part.kind = Kind::Atom;
            index += length;
        }
        push(&mut kept, part);
        index += 1;
    }
    kept
}

/// What goes between `before` and `part`.
fn between(before: Kind, part: &Part) -> Gap {
    let as_written = part.gap;
    match (before, part.kind) {
        (_, Kind::Tag(TagRole::Comment)) => as_written,
        (Kind::Tag(_), Kind::Comma | Kind::Colon) | (Kind::Colon, Kind::Tag(_))
            if as_written == Gap::Line =>
        {
            Gap::Line
        }
        // An empty object or array stays on one line.
        (Kind::Open, Kind::Close) | (_, Kind::Comma | Kind::Colon) => Gap::None,
        (Kind::Colon, _) => Gap::Space,
        (Kind::Open | Kind::Comma | Kind::Tag(_), _)
        | (_, Kind::Open | Kind::Close | Kind::Tag(_)) => Gap::Line,
        _ => as_written,
    }
}

/// The brackets that are open, each with its line.
type Brackets = Vec<(u8, usize)>;

struct Block {
    /// The brackets that were open where it begins.
    start: Brackets,
    /// Those its first branch left open, which every other branch must leave too.
    first: Option<Brackets>,
    has_else: bool,
}

/// Ends a branch of the innermost block and says what was open where it began.
fn end_branch(blocks: &mut [Block], open: &Brackets, part: &Part) -> Result<Brackets, String> {
    let line = part.line;
    let uneven = || format!("The branches of a block differ in their brackets at line {line}");
    let block = blocks.last_mut().ok_or_else(uneven)?;
    let same = |a: &Brackets, b: &Brackets| a.iter().map(|x| x.0).eq(b.iter().map(|x| x.0));
    let first = block.first.get_or_insert_with(|| open.clone());
    let without_else = part.kind == Kind::Tag(TagRole::Close) && !block.has_else;
    if !same(first, open) || without_else && !same(&block.start, open) {
        return Err(uneven());
    }
    Ok(block.start.clone())
}

fn lay_out(text: &str, parts: &[Part]) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut open = Brackets::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut before = None;
    for part in parts {
        let written = &text[part.start..part.end];
        match part.kind {
            Kind::Close => {
                let opening = if written == "}" { b'{' } else { b'[' };
                if open.pop().is_none_or(|(bracket, _)| bracket != opening) {
                    let line = part.line;
                    return Err(format!("`{written}` closes nothing at line {line}"));
                }
            }
            Kind::Tag(TagRole::Else) => {
                open = end_branch(&mut blocks, &open, part)?;
                if let Some(block) = blocks.last_mut() {
                    block.has_else = true;
                }
            }
            Kind::Tag(TagRole::Close) => {
                end_branch(&mut blocks, &open, part)?;
                blocks.pop();
            }
            _ => {}
        }
        match before.map(|before| between(before, part)) {
            Some(Gap::Line) => {
                out.push('\n');
                out.extend(std::iter::repeat_n("  ", open.len()));
            }
            Some(Gap::Space) => out.push(' '),
            Some(Gap::None) | None => {}
        }
        out.push_str(written);
        match part.kind {
            Kind::Open => open.extend(written.bytes().next().map(|b| (b, part.line))),
            Kind::Tag(TagRole::Open) => blocks.push(Block {
                start: open.clone(),
                first: None,
                has_else: false,
            }),
            _ => {}
        }
        before = Some(part.kind);
    }
    match open.last() {
        Some(&(bracket, line)) => {
            let bracket = char::from(bracket);
            Err(format!("`{bracket}` is not closed at line {line}"))
        }
        None => Ok(out),
    }
}

/// `text` with two spaces a level, or why it cannot be laid out.
pub(crate) fn pretty(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("There is nothing to format".to_owned());
    }
    let not_json = serde_json::from_str::<Value>(text).err();
    let templated = not_json.is_some() && text.contains("{{");
    if let Some(error) = not_json.filter(|_| !templated) {
        return Err(error.to_string());
    }
    // JSON keeps the tags inside its strings as part of them.
    let tags = if templated {
        template_tags(text)?
    } else {
        Vec::new()
    };
    let parts = split(text, &tags)?;
    for part in parts.iter().filter(|part| part.kind == Kind::Word) {
        let word = &text[part.start..part.end];
        if serde_json::from_str::<Value>(word).is_err() {
            let line = part.line;
            return Err(format!("`{word}` is not JSON at line {line}"));
        }
    }
    lay_out(text, &keep_inline_blocks(text, &parts))
}

#[cfg(test)]
mod tests {
    use super::pretty;

    /// The order of a shop's page: a block around an object, as the example Environment has.
    const PAGE: &str = r#"{
  "page": {{queryParam 'page' 1}},
  "items": [
    {{#repeat 3}}
    {
      "id": "{{faker 'string.uuid'}}",
      "price": {{faker 'commerce.price'}}
    }
    {{/repeat}}
  ]
}"#;

    const BRANCHES: &str = r#"{
  {{!-- who asks --}}
  "user": {{#if (queryParam 'id')}}
  {
    "id": "{{queryParam "id"}}"
  }
  {{else}}
  null
  {{/if}},
  "tags": [
    {{#each (array 'a' 'b')}}
    "{{this}}"{{#unless @last}},{{/unless}}
    {{/each}}
  ],
  "n": -{{int 1 9}}.5, {{! a note }}
  "empty": {}
}"#;

    /// Takes away the whitespace that stands between the lines and after punctuation.
    fn crushed(text: &str) -> String {
        let lines = text.lines().map(str::trim);
        let joined = lines.collect::<String>().replace("\": ", "\":");
        // Handlebars reads three braces as its own tag.
        joined.replace("{{{", "{ {{").replace("}}}", "}} }")
    }

    fn assert_only_whitespace(from: &str, to: &str) {
        let bare = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(bare(from), bare(to));
    }

    #[test]
    fn formatting_changes_only_whitespace() {
        let text = r#" {"b":12345678901234567890123,"a":[],"c":{ },"d":["x, \"{ \\",1.50]} "#;
        let laid_out = r#"{
  "b": 12345678901234567890123,
  "a": [],
  "c": {},
  "d": [
    "x, \"{ \\",
    1.50
  ]
}"#;
        assert_eq!(pretty(text).as_deref(), Ok(laid_out));
    }

    #[test]
    fn a_template_that_makes_json_is_laid_out() {
        assert_eq!(pretty(PAGE).as_deref(), Ok(PAGE));
        assert_eq!(pretty(&crushed(PAGE)).as_deref(), Ok(PAGE));
        assert_eq!(pretty(BRANCHES).as_deref(), Ok(BRANCHES));
        assert_eq!(pretty("{{ now }}").as_deref(), Ok("{{ now }}"));
    }

    #[test]
    fn tags_and_strings_stay_as_written_and_a_second_time_changes_nothing() {
        let texts = [
            crushed(BRANCHES),
            "[{{#repeat 2}}{\"a  b\": {{  int  }} }{{/repeat}}]".to_owned(),
            "[{{#if a}}\n1{{else if b}}\n2\n   {{^}} 3 {{/if}}]".to_owned(),
            "[\r\n\t{{~#each x~}} {{this}} {{~/each~}}\r\n]".to_owned(),
            "{ \"a\":[{{#repeat 2}}{}{{/repeat}}], \"b\": {{a}} {{b}} }".to_owned(),
            "[{{{{raw}}}} {{ x }}  y {{{{/raw}}}}]".to_owned(),
            "[\"a \\\\\\{{x \"}\"}}\", {{y}}]".to_owned(),
        ];
        for text in texts {
            let once = pretty(&text).expect("a layout");
            assert_only_whitespace(&text, &once);
            assert_eq!(pretty(&once).as_deref(), Ok(once.as_str()), "{text}");
        }
    }

    #[test]
    fn what_cannot_be_laid_out_says_why_and_where() {
        let cases = [
            ("", "There is nothing to format"),
            ("{\n  a: 1}", "key must be a string at line 2"),
            ("{\n  {{#repeat 2}}\n}", "line 2"),
            ("<a>\n  {{x}}\n</a>", "`<a>` is not JSON at line 1"),
            ("{\n  \"a\": {{x}} yes}", "`yes` is not JSON at line 2"),
            ("[{{x}},\n 1.2.3]", "`1.2.3` is not JSON at line 2"),
            ("[\n \"{{x}}", "A string is not closed at line 2"),
            ("[\"{{#if a}}\"{{/if}}]", "inside a string at line 1"),
            ("[{{x}}}]", "Parse error on line 1"),
            ("[{{x}}]\n}", "`}` closes nothing at line 2"),
            ("{\n \"a\": {{x}}", "`{` is not closed at line 1"),
            ("{{#if a}}\n[\n{{/if}}]", "branches of a block differ"),
            ("\\{{x}}", "is not JSON at line 1"),
        ];
        for (text, why) in cases {
            let error = pretty(text).expect_err("a reason");
            assert!(error.contains(why), "{text:?}: {error:?}");
        }
    }
}
