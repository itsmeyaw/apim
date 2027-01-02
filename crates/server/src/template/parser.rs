//! From tags to the tree that is rendered.

use std::collections::VecDeque;
use std::sync::Arc;
use std::vec::IntoIter;

use super::lexer::{self, Kind, Path, Piece, Tag, Token};
use super::value::{Value, number_text};
use super::{Error, MAX_NESTING};

/// A parsed Template.
#[derive(Debug, Default)]
pub(crate) struct Template {
    pub(super) nodes: Vec<Node>,
    /// Whether it can change a Data Bucket.
    pub(super) writes: bool,
    /// Whether a block can run more than once.
    pub(super) loops: bool,
}

#[derive(Debug)]
pub(super) enum Node {
    Text(Box<str>),
    Mustache {
        call: Call,
        escaped: bool,
    },
    Block {
        call: Call,
        params: Vec<Arc<str>>,
        program: Vec<Node>,
        inverse: Vec<Node>,
    },
}

#[derive(Debug)]
pub(super) struct Call {
    pub(super) path: Path,
    pub(super) args: Vec<Expression>,
    /// Last written first, the order Handlebars builds the object in.
    pub(super) hash: Vec<(Arc<str>, Expression)>,
    pub(super) line: usize,
}

impl Call {
    /// A lone name without `this.`, `../` or `@` may be a Helper.
    pub(super) fn helper_name(&self) -> Option<&str> {
        match self.path.parts.as_slice() {
            [name] if !self.path.scoped && !self.path.data => Some(name),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(super) enum Expression {
    Literal(Value),
    Path(Path),
    Call(Box<Call>),
}

impl Template {
    pub(crate) fn parse(source: &str) -> Result<Self, Error> {
        let mut parser = Parser {
            pieces: lexer::pieces(source)?.into_iter(),
            depth: 0,
        };
        let (nodes, end) = parser.program()?;
        match end {
            None => {
                let writes = nodes_call(&nodes, &["setData"]);
                let loops = nodes_loop(&nodes);
                Ok(Self {
                    nodes,
                    writes,
                    loops,
                })
            }
            Some(tag) => Err(at(tag.line, "nothing is open here")),
        }
    }

    /// Whether any part calls one of these Helpers.
    pub(super) fn calls(&self, names: &[&str]) -> bool {
        nodes_call(&self.nodes, names)
    }

    /// The lone names called with arguments, which only a Helper can be.
    pub(super) fn called(&self) -> Vec<&str> {
        let mut names = Vec::new();
        visit(&self.nodes, &mut |call| {
            if !call.args.is_empty() || !call.hash.is_empty() {
                names.extend(call.helper_name());
            }
        });
        names
    }

    /// The Data Buckets that `data`, `dataRaw` and `setData` name in writing.
    pub(super) fn data_buckets(&self) -> Vec<Arc<str>> {
        let mut named = Vec::new();
        visit(&self.nodes, &mut |call| {
            let at = match call.helper_name() {
                Some("data" | "dataRaw") => 0,
                Some("setData") => 1,
                _ => return,
            };
            if let Some(Expression::Literal(Value::String(name))) = call.args.get(at) {
                named.push(Arc::clone(name));
            }
        });
        named
    }
}

/// A block may run again and again, unless its Helper only chooses.
fn nodes_loop(nodes: &[Node]) -> bool {
    const ONCE: [&str; 6] = ["if", "unless", "with", "switch", "case", "default"];
    nodes.iter().any(|node| match node {
        Node::Text(_) | Node::Mustache { .. } => false,
        Node::Block {
            call,
            program,
            inverse,
            ..
        } => {
            let once = call.helper_name().is_some_and(|name| ONCE.contains(&name));
            !once || nodes_loop(program) || nodes_loop(inverse)
        }
    })
}

/// Gives `seen` every call of these nodes, subexpressions included.
fn visit<'a>(nodes: &'a [Node], seen: &mut dyn FnMut(&'a Call)) {
    for node in nodes {
        match node {
            Node::Text(_) => {}
            Node::Mustache { call, .. } => visit_call(call, seen),
            Node::Block {
                call,
                program,
                inverse,
                ..
            } => {
                visit_call(call, seen);
                visit(program, seen);
                visit(inverse, seen);
            }
        }
    }
}

fn visit_call<'a>(call: &'a Call, seen: &mut dyn FnMut(&'a Call)) {
    seen(call);
    let values = call.hash.iter().map(|(_, value)| value);
    for value in call.args.iter().chain(values) {
        if let Expression::Call(call) = value {
            visit_call(call, seen);
        }
    }
}

fn nodes_call(nodes: &[Node], names: &[&str]) -> bool {
    let mut found = false;
    visit(nodes, &mut |call| {
        found |= call.helper_name().is_some_and(|name| names.contains(&name));
    });
    found
}

fn at(line: usize, message: &str) -> Error {
    Error::new(format!("Parse error on line {line}: {message}"))
}

struct Parser {
    pieces: IntoIter<Piece>,
    depth: usize,
}

type Tokens = VecDeque<Token>;

impl Parser {
    fn enter(&mut self, line: usize) -> Result<(), Error> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(at(line, &format!("nested more than {MAX_NESTING} deep")));
        }
        Ok(())
    }

    /// The nodes up to the `{{else}}`, `{{/…}}` or end that follows them.
    fn program(&mut self) -> Result<(Vec<Node>, Option<Tag>), Error> {
        let mut nodes = Vec::new();
        while let Some(piece) = self.pieces.next() {
            let tag = match piece {
                Piece::Text(text) => {
                    if !text.is_empty() {
                        nodes.push(Node::Text(text.into()));
                    }
                    continue;
                }
                Piece::Tag(tag) => tag,
            };
            match tag.kind {
                Kind::Comment => {}
                Kind::Mustache { escaped } => {
                    let line = tag.line;
                    let call = self.call(&mut tag.tokens.into(), line)?;
                    nodes.push(Node::Mustache { call, escaped });
                }
                Kind::Raw => nodes.push(self.raw(tag)?),
                Kind::Open | Kind::OpenInverse => nodes.push(self.block(tag)?),
                Kind::Else | Kind::Close => return Ok((nodes, Some(tag))),
            }
        }
        Ok((nodes, None))
    }

    fn raw(&mut self, tag: Tag) -> Result<Node, Error> {
        let call = self.call(&mut tag.tokens.into(), tag.line)?;
        Ok(Node::Block {
            call,
            params: Vec::new(),
            program: vec![Node::Text(tag.raw)],
            inverse: Vec::new(),
        })
    }

    /// The block `tag` opens, up to its `{{/…}}`.
    fn block(&mut self, tag: Tag) -> Result<Node, Error> {
        let line = tag.line;
        let (node, name, end) = self.section(tag)?;
        close_name(end, &name, line)?;
        Ok(node)
    }

    /// The block that `tag` or a chained `{{else …}}` starts, with its name, and the tag after it,
    /// which closes the whole chain.
    fn section(&mut self, tag: Tag) -> Result<(Node, Box<str>, Option<Tag>), Error> {
        let line = tag.line;
        self.enter(line)?;
        let inverted = tag.kind == Kind::OpenInverse;
        let mut tokens = Tokens::from(tag.tokens);
        let call = self.head(&mut tokens, line)?;
        let params = block_params(&mut tokens, line)?;
        let name = call.path.original.clone();
        let (first, end) = self.program()?;
        let (second, end) = match end {
            // `{{else if x}}` opens a block that shares this one's close.
            Some(tag) if tag.kind == Kind::Else && !tag.tokens.is_empty() => {
                if inverted {
                    return Err(at(tag.line, "`{{else …}}` cannot follow `{{^…}}`"));
                }
                let (node, _, end) = self.section(tag)?;
                (vec![node], end)
            }
            Some(tag) if tag.kind == Kind::Else => self.program()?,
            end => (Vec::new(), end),
        };
        self.depth -= 1;
        let (program, inverse) = if inverted {
            (second, first)
        } else {
            (first, second)
        };
        let node = Node::Block {
            call,
            params,
            program,
            inverse,
        };
        Ok((node, name, end))
    }

    /// A call that must end its tag.
    fn call(&mut self, tokens: &mut Tokens, line: usize) -> Result<Call, Error> {
        let call = self.head(tokens, line)?;
        match tokens.pop_front() {
            None => Ok(call),
            Some(_) => Err(at(line, "unexpected text after the expression")),
        }
    }

    /// A name, its arguments and `key=value` pairs.
    fn head(&mut self, tokens: &mut Tokens, line: usize) -> Result<Call, Error> {
        let literal = |text: String| Path {
            parts: vec![text.as_str().into()],
            original: text.into(),
            ..Path::default()
        };
        let path = match tokens.pop_front() {
            Some(Token::Path(path)) => path,
            Some(Token::Text(text)) => literal(text),
            Some(Token::Number(number)) => literal(number_text(number)),
            _ => return Err(at(line, "expected a name")),
        };
        let mut call = Call {
            path,
            args: Vec::new(),
            hash: Vec::new(),
            line,
        };
        while let Some(token) = tokens.front() {
            if matches!(token, Token::Close | Token::Pipe) || is_block_params(tokens) {
                break;
            }
            let value = self.expression(tokens, line)?;
            if tokens
                .pop_front_if(|token| *token == Token::Equals)
                .is_some()
            {
                let Expression::Path(key) = value else {
                    return Err(at(line, "expected a name before `=`"));
                };
                let value = self.expression(tokens, line)?;
                call.hash.insert(0, (key.original.into(), value));
            } else if call.hash.is_empty() {
                call.args.push(value);
            } else {
                return Err(at(line, "expected `key=value`"));
            }
        }
        Ok(call)
    }

    fn expression(&mut self, tokens: &mut Tokens, line: usize) -> Result<Expression, Error> {
        Ok(match tokens.pop_front() {
            Some(Token::Text(text)) => Expression::Literal(Value::string(text)),
            Some(Token::Number(number)) => Expression::Literal(Value::Number(number)),
            Some(Token::Path(path)) => {
                keyword(&path.original).map_or(Expression::Path(path), Expression::Literal)
            }
            Some(Token::Open) => {
                self.enter(line)?;
                let call = self.head(tokens, line)?;
                if tokens.pop_front() != Some(Token::Close) {
                    return Err(at(line, "expected `)`"));
                }
                self.depth -= 1;
                Expression::Call(Box::new(call))
            }
            _ => return Err(at(line, "expected a value")),
        })
    }
}

fn keyword(word: &str) -> Option<Value> {
    Some(match word {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        "undefined" => Value::Undefined,
        _ => return None,
    })
}

/// Whether what follows is `as |a b|`.
fn is_block_params(tokens: &Tokens) -> bool {
    matches!(tokens.front(), Some(Token::Path(path)) if &*path.original == "as")
        && tokens.get(1) == Some(&Token::Pipe)
}

fn block_params(tokens: &mut Tokens, line: usize) -> Result<Vec<Arc<str>>, Error> {
    let mut params = Vec::new();
    if tokens.is_empty() {
        return Ok(params);
    }
    if is_block_params(tokens) {
        for token in tokens.drain(..).skip(2) {
            match token {
                Token::Path(path) => params.push(path.original.into()),
                Token::Pipe if !params.is_empty() => return Ok(params),
                _ => break,
            }
        }
    }
    Err(at(line, "expected `as |name|`"))
}

fn close_name(end: Option<Tag>, open: &str, line: usize) -> Result<(), Error> {
    match end {
        Some(tag) if tag.kind == Kind::Close => match tag.tokens.into_iter().next() {
            Some(Token::Path(path)) if &*path.original == open => Ok(()),
            Some(Token::Path(path)) => {
                Err(at(line, &format!("{open} doesn't match {}", path.original)))
            }
            _ => Err(at(tag.line, "expected a name")),
        },
        _ => Err(at(line, &format!("{open} is not closed"))),
    }
}
