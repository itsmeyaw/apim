//! XML as `xml-js` writes it in its compact form: an element is an object of `_attributes`,
//! `_text`, `_cdata`, `_comment` and its children by name; what occurs twice becomes a list.

use indexmap::IndexMap;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::template::value::{Object, Value};

/// Elements inside each other.
const MAX_DEPTH: usize = 100;

#[derive(Default)]
struct Element {
    name: String,
    children: IndexMap<String, Vec<Value>>,
}

impl Element {
    fn add(&mut self, name: &str, value: Value) {
        match self.children.get_mut(name) {
            Some(values) => values.push(value),
            None => {
                self.children.insert(name.to_owned(), vec![value]);
            }
        }
    }

    fn finish(self) -> Result<Value, String> {
        let entries = self.children.into_iter().map(|(name, mut values)| {
            let value = match values.len() {
                1 => values.pop().unwrap_or_default(),
                _ => Value::array(values).map_err(|error| error.to_string())?,
            };
            Ok((name.into(), value))
        });
        let entries: Object = entries.collect::<Result<_, String>>()?;
        Value::object(entries).map_err(|error| error.to_string())
    }
}

fn attributes(start: &BytesStart<'_>) -> Result<Option<Value>, String> {
    let mut found = Object::new();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|error| error.to_string())?;
        found.insert(attribute.key.as_ref().into(), Value::string(&*value));
    }
    if found.is_empty() {
        return Ok(None);
    }
    Value::object(found)
        .map(Some)
        .map_err(|error| error.to_string())
}

struct Document {
    /// The elements still open, the document itself first.
    open: Vec<Element>,
    /// Text and references read since the last tag.
    text: String,
}

impl Document {
    fn current(&mut self) -> Result<&mut Element, String> {
        self.open
            .last_mut()
            .ok_or_else(|| "Unexpected close tag".to_owned())
    }

    /// Text made only of space between elements is not kept.
    fn flush(&mut self) -> Result<(), String> {
        let text = std::mem::take(&mut self.text);
        if !text.trim().is_empty() {
            if self.open.len() == 1 {
                return Err("Text outside the root element".to_owned());
            }
            self.current()?.add("_text", Value::string(text));
        }
        Ok(())
    }

    fn start(&mut self, start: &BytesStart<'_>) -> Result<(), String> {
        if self.open.len() > MAX_DEPTH {
            return Err(format!("XML nests deeper than {MAX_DEPTH} elements"));
        }
        let mut element = Element {
            name: start.name().as_ref().to_owned(),
            children: IndexMap::new(),
        };
        if let Some(attributes) = attributes(start)? {
            element.add("_attributes", attributes);
        }
        self.open.push(element);
        Ok(())
    }

    fn end(&mut self) -> Result<(), String> {
        let mut element = self.open.pop().ok_or("Unexpected close tag")?;
        let name = std::mem::take(&mut element.name);
        let value = element.finish()?;
        self.current()?.add(&name, value);
        Ok(())
    }

    /// Reads one event; false at the end.
    fn read(&mut self, event: Event<'_>) -> Result<bool, String> {
        match event {
            Event::Text(text) => self
                .text
                .push_str(&text.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(reference) => {
                let character = reference.resolve_char_ref().map_err(|e| e.to_string())?;
                match character {
                    Some(character) => self.text.push(character),
                    None => self.text.push_str(
                        quick_xml::escape::resolve_predefined_entity(&reference)
                            .ok_or("Invalid character entity")?,
                    ),
                }
            }
            event => {
                self.flush()?;
                match event {
                    Event::Start(start) => self.start(&start)?,
                    Event::Empty(start) => {
                        self.start(&start)?;
                        self.end()?;
                    }
                    Event::End(_) => self.end()?,
                    Event::CData(data) => {
                        let data = Value::string(&*data);
                        self.current()?.add("_cdata", data);
                    }
                    Event::Comment(comment) => {
                        let comment = Value::string(&*comment);
                        self.current()?.add("_comment", comment);
                    }
                    Event::DocType(doctype) => {
                        let doctype = Value::string(doctype.trim());
                        self.current()?.add("_doctype", doctype);
                    }
                    Event::Decl(declaration) => {
                        let mut element = Element::default();
                        let start = BytesStart::from_content(&*declaration, 3);
                        if let Some(attributes) = attributes(&start)? {
                            element.add("_attributes", attributes);
                        }
                        let value = element.finish()?;
                        self.current()?.add("_declaration", value);
                    }
                    Event::Eof => return Ok(false),
                    Event::PI(_) | Event::Text(_) | Event::GeneralRef(_) => {}
                }
            }
        }
        Ok(true)
    }
}

pub(super) fn parse(text: &str) -> Result<Value, String> {
    let mut reader = Reader::from_str(text);
    let mut document = Document {
        open: vec![Element::default()],
        text: String::new(),
    };
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        if !document.read(event)? {
            break;
        }
    }
    match (document.open.pop(), document.open.is_empty()) {
        (Some(root), true) => root.finish(),
        _ => Err("Unclosed root tag".to_owned()),
    }
}
