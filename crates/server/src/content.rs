//! What a Response or Callback sends: its inline body, a Data Bucket or a file, and whether its
//! Template is filled in. HTTP answers, messages and Callbacks only deliver it.
//!
//! Where they differ, they differ as in Mockoon, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::borrow::Cow;
use std::fmt::Display;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use hyper::StatusCode;
use hyper::body::Bytes;
use mockaw_core::{BodyType, Callback, RouteResponse, RouteType};

use crate::data_bucket::{Bucket, body_text};
use crate::file::{self, FILE_ERROR, FileAccess, Loaded, Named, Refusal};
use crate::request_data::RequestData;
use crate::response;
use crate::template::{Rendered, Scope, Templates};

/// The content types whose files are Templates.
const TEMPLATED_TYPES: [&str; 10] = [
    "application/json",
    "text/html",
    "text/css",
    "text/csv",
    "application/javascript",
    "application/typescript",
    "text/plain",
    "application/xhtml+xml",
    "application/xml",
    "text/x-handlebars-template",
];

/// What is configured to be sent.
#[derive(Clone, Copy)]
enum Source<'a> {
    Body,
    /// Its id.
    DataBucket(&'a str),
    /// Its path.
    File(&'a str),
}

impl<'a> Source<'a> {
    /// Without an id or a path it is the inline body.
    fn new(kind: BodyType, data_bucket_id: &'a str, file_path: &'a str) -> Self {
        match kind {
            BodyType::DataBucket if !data_bucket_id.is_empty() => Self::DataBucket(data_bucket_id),
            BodyType::File if !file_path.is_empty() => Self::File(file_path),
            BodyType::Inline | BodyType::DataBucket | BodyType::File => Self::Body,
        }
    }

    fn of(response: &'a RouteResponse) -> Self {
        Self::new(
            response.body_type,
            &response.data_bucket_id,
            &response.file_path,
        )
    }

    fn of_callback(callback: &'a Callback) -> Self {
        Self::new(
            callback.body_type,
            &callback.data_bucket_id,
            &callback.file_path,
        )
    }
}

/// Whether a Callback sends a file.
pub(crate) fn sends_file(callback: &Callback) -> bool {
    matches!(Source::of_callback(callback), Source::File(_))
}

/// What an HTTP Route answers.
pub(crate) struct Answer<'a> {
    /// In place of the status of the Response.
    pub(crate) status: Option<StatusCode>,
    /// The file the headers describe, also when it turns out that it cannot be sent.
    pub(crate) file: Option<Named>,
    /// `Err` is the message to answer with.
    pub(crate) content: Result<Content<'a>, String>,
}

impl Answer<'_> {
    fn error(file: Option<Named>, message: String) -> Self {
        Self {
            status: None,
            file,
            content: Err(message),
        }
    }
}

pub(crate) enum Content<'a> {
    Text(Cow<'a, str>),
    /// An open file that is no Template, and its length. It is not read yet.
    File(File, u64),
}

/// Why a message or a Callback has nothing to send.
pub(crate) enum Problem {
    /// The file cannot be read, or its path may not be followed.
    File(String),
    /// The Template fails, or the Data Bucket cannot be written out.
    Body(String),
}

/// The error for content that cannot be sent.
pub(crate) fn unservable(problem: &dyn Display) -> String {
    format!("Error while serving the content: {problem}")
}

/// Makes what is sent for one request.
pub(crate) struct Contents<'a> {
    pub(crate) templates: &'a Templates,
    pub(crate) files: &'a FileAccess,
    pub(crate) request: &'a RequestData,
}

impl Contents<'_> {
    /// For an HTTP answer. Files that are no Templates are only opened, so that they can be
    /// streamed.
    pub(crate) async fn answer<'b>(&self, chosen: &'b RouteResponse) -> Answer<'b> {
        match Source::of(chosen) {
            Source::File(path) => self.file_answer(chosen, path).await,
            Source::DataBucket(id) => {
                let text = self.stored(id, &chosen.body);
                Answer {
                    status: text.is_err().then_some(StatusCode::INTERNAL_SERVER_ERROR),
                    file: None,
                    content: text.map(Content::Text).map_err(|error| unservable(&error)),
                }
            }
            Source::Body => self.inline_answer(chosen),
        }
    }

    /// For a message of a WebSocket Route or a chunk of a streaming one. Every file is a
    /// Template, and the `status` Helper does nothing. `None` if there is nothing to send.
    pub(crate) async fn message<'b>(
        &self,
        chosen: &'b RouteResponse,
        kind: RouteType,
    ) -> Result<Option<Cow<'b, str>>, Problem> {
        let source = Source::of(chosen);
        let text = match source {
            Source::File(path) => Cow::Owned(lossy(self.read(path).await?.0)),
            Source::DataBucket(id) => self.stored(id, &chosen.body).map_err(Problem::Body)?,
            Source::Body => Cow::Borrowed(chosen.body.as_str()),
        };
        // Only a WebSocket Route fills in a Data Bucket once more.
        let as_is = matches!(source, Source::DataBucket(_)) && kind == RouteType::Http;
        let text = if chosen.disable_templating || as_is {
            text
        } else {
            self.filled(text)?
        };
        // An empty file is sent; an empty body is not.
        let sent = matches!(source, Source::File(_)) || !text.is_empty();
        Ok(sent.then_some(text))
    }

    /// For the body of a Callback, with the content type of a file. `templating` is that of the
    /// Response. A `.handlebars` file is no Template here, nor is one that goes into a form, and
    /// the `status` Helper does nothing.
    pub(crate) async fn callback(
        &self,
        callback: &Callback,
        templating: bool,
    ) -> Result<(Bytes, Option<&'static str>), Problem> {
        let (text, mime) = match Source::of_callback(callback) {
            Source::File(path) => {
                let (content, mime) = self.read(path).await?;
                let template = callback.send_file_as_body && mime.is_some_and(is_templated);
                if !templating || !template {
                    return Ok((content.into(), mime));
                }
                (self.filled(lossy(content).into())?, mime)
            }
            Source::DataBucket(id) => {
                let text = self.stored(id, &callback.body).map_err(Problem::Body)?;
                (text, None)
            }
            Source::Body if templating => (self.filled(callback.body.as_str().into())?, None),
            Source::Body => (callback.body.as_str().into(), None),
        };
        Ok((text.into_owned().into(), mime))
    }

    /// The Data Bucket a Response names, if it is there.
    pub(crate) fn data_bucket(&self, chosen: &RouteResponse) -> Option<Arc<Bucket>> {
        match Source::of(chosen) {
            Source::DataBucket(id) => self.templates.data_bucket(id, self.request),
            Source::Body | Source::File(_) => None,
        }
    }

    /// A Data Bucket as text. Without it, the body is sent as written.
    fn stored<'b>(&self, id: &str, body: &'b str) -> Result<Cow<'b, str>, String> {
        let bucket = self.templates.data_bucket(id, self.request);
        let Some(content) = bucket.and_then(|bucket| bucket.content()) else {
            return Ok(Cow::Borrowed(body));
        };
        match body_text(&content.value) {
            Ok(text) => Ok(Cow::Owned(text.into_owned())),
            Err(error) => Err(error.to_string()),
        }
    }

    /// A whole file of up to 32 MiB and its content type.
    async fn read(&self, path: &str) -> Result<(Vec<u8>, Option<&'static str>), Problem> {
        let read = file::read(self.files, self.templates, path, self.request).await;
        read.map_err(Problem::File)
    }

    fn inline_answer<'b>(&self, chosen: &'b RouteResponse) -> Answer<'b> {
        let body = Cow::Borrowed(chosen.body.as_str());
        let (status, text) = if chosen.disable_templating {
            (None, Ok(body))
        } else {
            self.answered(body)
        };
        Answer {
            status,
            file: None,
            content: text.map(Content::Text).map_err(|error| unservable(&error)),
        }
    }

    async fn file_answer<'b>(&self, chosen: &'b RouteResponse, path: &str) -> Answer<'b> {
        let target = match file::locate(self.files, self.templates, path, self.request) {
            Ok(target) => target,
            Err(problem) => return Answer::error(None, unservable(&problem)),
        };
        let named = target.named();
        let handlebars = named.path.extension().is_some_and(|e| e == "handlebars");
        let template =
            !chosen.disable_templating && (handlebars || named.mime.is_some_and(is_templated));
        let loaded = match file::open(self.files, target, template).await {
            Ok(loaded) => loaded,
            Err(Refusal::Outside(problem)) => return Answer::error(None, unservable(&problem)),
            // The headers do not describe the file yet.
            Err(Refusal::Unreadable(error)) => {
                let message = unreadable(&error, &named.path);
                return self.missing(chosen, None, message);
            }
        };
        match loaded {
            Err(error) => {
                let message = unreadable(&error, &named.path);
                self.missing(chosen, Some(named), message)
            }
            Ok(Loaded::TooLarge) => {
                let message = format!(
                    "{FILE_ERROR}: {} is larger than 32 MiB, too large for a Template; disable \
                     templating to send it as it is",
                    named.path.display()
                );
                Answer::error(Some(named), message)
            }
            Ok(Loaded::Whole(content)) => {
                let (status, text) = self.answered(lossy(content).into());
                let text = text.map_err(|error| format!("{FILE_ERROR}: {error}"));
                Answer {
                    status,
                    file: Some(named),
                    content: text.map(Content::Text),
                }
            }
            Ok(Loaded::Open(file, size)) => Answer {
                status: None,
                file: Some(named),
                content: Ok(Content::File(file, size)),
            },
        }
    }

    /// For a file that cannot be read: the inline body with a 404 if the Response asks for that.
    fn missing<'b>(
        &self,
        chosen: &'b RouteResponse,
        file: Option<Named>,
        message: String,
    ) -> Answer<'b> {
        if !chosen.fallback_to_404 {
            return Answer::error(file, message);
        }
        let inline = self.inline_answer(chosen);
        Answer {
            status: inline.status.or(Some(StatusCode::NOT_FOUND)),
            file,
            ..inline
        }
    }

    /// `text` filled in for an HTTP answer, and the status to answer with if it asks for one. One
    /// that cannot be sent gives a 500; a Template that fails keeps the status, as in Mockoon.
    fn answered<'b>(
        &self,
        text: Cow<'b, str>,
    ) -> (Option<StatusCode>, Result<Cow<'b, str>, String>) {
        let Rendered { text, status } = self.render(text);
        let Some(code) = status else {
            return (None, text.map_err(|error| error.to_string()));
        };
        match response::status(code) {
            Some(status) => (Some(status), text.map_err(|error| error.to_string())),
            None => (
                Some(StatusCode::INTERNAL_SERVER_ERROR),
                Err(format!("status {code} cannot be sent")),
            ),
        }
    }

    /// `text` filled in where there is no status to set.
    fn filled<'b>(&self, text: Cow<'b, str>) -> Result<Cow<'b, str>, Problem> {
        let rendered = self.render(text).text;
        rendered.map_err(|error| Problem::Body(error.to_string()))
    }

    fn render<'b>(&self, text: Cow<'b, str>) -> Rendered<'b> {
        let scope = Scope {
            request: Some(self.request),
            response: true,
        };
        let text = match text {
            Cow::Borrowed(text) => return self.templates.render(text, scope),
            Cow::Owned(text) => text,
        };
        let Rendered {
            text: rendered,
            status,
        } = self.templates.render(&text, scope);
        let rendered = rendered.map(|rendered| match rendered {
            Cow::Owned(rendered) => Some(rendered),
            // Nothing to fill in.
            Cow::Borrowed(_) => None,
        });
        Rendered {
            text: rendered.map(|rendered| Cow::Owned(rendered.unwrap_or(text))),
            status,
        }
    }
}

fn is_templated(mime: &str) -> bool {
    TEMPLATED_TYPES.contains(&mime)
}

fn unreadable(error: &std::io::Error, path: &Path) -> String {
    format!("{FILE_ERROR}: {error}: {}", path.display())
}

/// The content of a file as text, copied only if it is not UTF-8.
fn lossy(content: Vec<u8>) -> String {
    String::from_utf8(content)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}
