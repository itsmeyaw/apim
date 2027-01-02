//! Reading the files that Responses and Callbacks name, and answering with one over HTTP. Ranges
//! and the guard of templated paths are Mockoon's, MIT licence, see `THIRD_PARTY_NOTICES.md`.

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use http_body_util::BodyExt as _;
use hyper::StatusCode;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{self, HeaderMap, HeaderValue};
use mockaw_core::{RouteResponse, file_within};
use tokio::io::{AsyncRead as _, ReadBuf};
use tokio::task::spawn_blocking;

use crate::request_data::RequestData;
use crate::response::{self, BoxError, Response, Shown};
use crate::template::{Scope, Templates};

/// The largest file that is read as a Template, as much as a Template may give.
const MAX_TEMPLATE_FILE: u64 = 32 << 20;
const CHUNK: usize = 64 * 1024;
pub(crate) const FILE_ERROR: &str = "Error while serving the file content";

/// A content type and its extensions on each line: `mime-types` 2.1.35, as Mockoon has it.
const MIME_TYPES: &str = include_str!("mime_types.txt");

/// Marks an answer that does not serve the Response.
#[derive(Clone)]
pub(crate) struct Unserved;

/// Which files a Mock Server reads.
pub(crate) struct FileAccess {
    /// Relative paths start here.
    pub(crate) folder: PathBuf,
    /// `None` for any file the user can read.
    pub(crate) allowed: Option<Vec<PathBuf>>,
}

/// A file as headers describe it.
pub(crate) struct Named {
    pub(crate) path: PathBuf,
    pub(crate) mime: Option<&'static str>,
}

/// The file a path leads to, and for one with a Template the folder it may not leave.
pub(crate) struct Target {
    path: PathBuf,
    base: Option<PathBuf>,
    /// The Template gave an absolute path.
    absolute: bool,
}

/// Why a templated path is not followed.
pub(crate) enum Refusal {
    Outside(String),
    /// Mockoon treats this as a file that cannot be read.
    Unreadable(io::Error),
}

pub(crate) enum Loaded {
    Whole(Vec<u8>),
    /// Too large to be read as a whole.
    TooLarge,
    /// An open file and its length.
    Open(File, u64),
}

/// Checks and opens a file off the runtime's workers, and reads it if the `whole` is asked for.
pub(crate) async fn open(
    files: &FileAccess,
    target: Target,
    whole: bool,
) -> Result<io::Result<Loaded>, Refusal> {
    let allowed = files.allowed.clone();
    let loading = spawn_blocking(move || {
        target.check_links()?;
        Ok(load(&target.path, allowed.as_deref(), whole))
    });
    loading
        .await
        .unwrap_or_else(|error| Ok(Err(io::Error::other(error))))
}

/// The whole file that `file_path` leads to and its content type. It may hold as much as a file
/// that is a Template.
pub(crate) async fn read(
    files: &FileAccess,
    templates: &Templates,
    file_path: &str,
    request: &RequestData,
) -> Result<(Vec<u8>, Option<&'static str>), String> {
    let target = locate(files, templates, file_path, request)?;
    let path = target.path.clone();
    let failed = |error: io::Error| format!("{error}: {}", path.display());
    let loaded = match open(files, target, true).await {
        Ok(loaded) => loaded.map_err(failed)?,
        Err(Refusal::Outside(problem)) => return Err(problem),
        Err(Refusal::Unreadable(error)) => return Err(failed(error)),
    };
    match loaded {
        Loaded::Whole(content) => Ok((content, mime_type(&path))),
        Loaded::TooLarge | Loaded::Open(..) => {
            Err(format!("{} is larger than 32 MiB", path.display()))
        }
    }
}

/// Where `file_path` leads. A path with a Template may not leave the folder written before the
/// first placeholder, or else the Environment's folder: a request can put anything into it.
pub(crate) fn locate(
    files: &FileAccess,
    templates: &Templates,
    file_path: &str,
    request: &RequestData,
) -> Result<Target, String> {
    let written = forward_slashes(file_path);
    let folder = &files.folder;
    let resolved = |path: &str| resolve(folder, path).map_err(|error| error.to_string());
    if !has_placeholder(&written) {
        return Ok(Target {
            path: resolved(&written)?,
            base: None,
            absolute: false,
        });
    }
    let fixed = static_folder(&written).map(resolved).transpose()?;
    let scope = Scope {
        request: Some(request),
        response: false,
    };
    let rendered = templates.render(&written, scope).text;
    let rendered = rendered.map_err(|error| error.to_string())?;
    // As Node's `isAbsolute`.
    let absolute = Path::new(rendered.as_ref()).has_root();
    let path = resolved(&rendered)?;
    let base = match fixed {
        Some(base) => Some(base),
        None if absolute => None,
        None => Some(resolved("")?),
    };
    let target = Target {
        path,
        base,
        absolute,
    };
    match &target.base {
        Some(base) if base.parent().is_some() => {
            if target.path.starts_with(base) {
                Ok(target)
            } else {
                Err(target.outside())
            }
        }
        _ => Err(target.no_base()),
    }
}

impl Target {
    pub(crate) fn named(&self) -> Named {
        Named {
            path: self.path.clone(),
            mime: mime_type(&self.path),
        }
    }

    fn no_base(&self) -> String {
        let path = self.path.display();
        format!("Templated file path requires a non-root base directory ({path})")
    }

    fn outside(&self) -> String {
        let path = self.path.display();
        if self.absolute {
            format!(
                "Access to absolute path outside of the original static base directory ({path})"
            )
        } else {
            format!("Access to relative path outside of the allowed base directory ({path})")
        }
    }

    /// The guard of [`locate`] once more, with links followed. This reads the file system.
    fn check_links(&self) -> Result<(), Refusal> {
        let Some(base) = &self.base else {
            return Ok(());
        };
        let base = real_path(base).map_err(Refusal::Unreadable)?;
        if base.parent().is_none() {
            return Err(Refusal::Outside(self.no_base()));
        }
        if real_path(&self.path)
            .map_err(Refusal::Unreadable)?
            .starts_with(base)
        {
            Ok(())
        } else {
            Err(Refusal::Outside(self.outside()))
        }
    }
}

/// `path` with links followed as far as it exists.
fn real_path(path: &Path) -> io::Result<PathBuf> {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut real) => {
                real.extend(rest.iter().rev());
                return Ok(real);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Ok(path.to_owned());
                };
                rest.push(name);
                existing = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Node's `path.resolve`: absolute, with `.` and `..` taken out of the text.
fn resolve(folder: &Path, path: &str) -> io::Result<PathBuf> {
    let joined = std::path::absolute(Path::new(".").join(folder).join(path))?;
    let mut resolved = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => _ = resolved.pop(),
            Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    Ok(resolved)
}

/// Mockoon takes a backslash for a slash, unless a dot follows it.
fn forward_slashes(path: &str) -> String {
    let mut characters = path.chars().peekable();
    let mut written = String::with_capacity(path.len());
    while let Some(character) = characters.next() {
        let slash = character == '\\' && characters.peek() != Some(&'.');
        written.push(if slash { '/' } else { character });
    }
    written
}

/// Mockoon's test for a path with a Template: `{{`, something without `}`, `}}`.
fn has_placeholder(path: &str) -> bool {
    path.match_indices("{{").any(|(start, _)| {
        let inside = &path[start + 2..];
        inside
            .find('}')
            .is_some_and(|end| end > 0 && inside[end..].starts_with("}}"))
    })
}

/// The folders written before the first placeholder.
fn static_folder(path: &str) -> Option<&str> {
    let fixed = path.find(['{', '}']).map_or(path, |end| &path[..end]);
    fixed.rfind('/').map(|slash| &fixed[..=slash])
}

/// Opens a regular file, and reads it if the `whole` is asked for.
fn load(path: &Path, allowed: Option<&[PathBuf]>, whole: bool) -> io::Result<Loaded> {
    let file = match allowed {
        // The same answer for a file that is not there.
        Some(folders) => file_within(folders, path).ok_or_else(|| {
            let reason = "missing, or outside the allowed folders";
            io::Error::new(io::ErrorKind::NotFound, reason)
        })?,
        None => path.to_owned(),
    };
    // Asked before opening: opening a pipe waits for a writer, and a device may never end.
    if !fs::metadata(&file)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let file = File::open(file)?;
    let size = file.metadata()?.len();
    if !whole {
        return Ok(Loaded::Open(file, size));
    }
    let mut content = Vec::new();
    file.take(MAX_TEMPLATE_FILE + 1).read_to_end(&mut content)?;
    let too_large = u64::try_from(content.len()).map_or(true, |read| read > MAX_TEMPLATE_FILE);
    Ok(if too_large {
        Loaded::TooLarge
    } else {
        Loaded::Whole(content)
    })
}

fn mime_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    MIME_TYPES.lines().find_map(|line| {
        let mut words = line.split(' ');
        let mime = words.next()?;
        words.any(|word| word == extension).then_some(mime)
    })
}

/// The headers Mockoon adds for the file: its content type, unless the Response has one, and its
/// name, unless it is sent as the body.
pub(crate) fn describe(headers: &mut HeaderMap, chosen: &RouteResponse, file: &Named) {
    let own_type = chosen
        .headers
        .iter()
        .any(|header| header.key.eq_ignore_ascii_case("content-type") && !header.value.is_empty());
    if let Some(mime) = file.mime.filter(|_| !own_type) {
        response::set_content_type(headers, mime);
    }
    if chosen.send_file_as_body {
        return;
    }
    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
    let disposition = format!("attachment; filename=\"{}\"", encode_component(&name));
    if let Ok(disposition) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, disposition);
    }
}

/// JavaScript's `encodeURIComponent`.
fn encode_component(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    encoded
}

/// The first and last byte a `Range` header asks for, as the `range-parser` 1.3.0 of Mockoon
/// reads it: the first part that can be given. `Err` holds the status and message otherwise.
fn range(value: &str, size: u64) -> Result<(u64, u64), (StatusCode, &'static str)> {
    let malformed = (StatusCode::BAD_REQUEST, "Malformed range header");
    let (_, parts) = value.split_once('=').ok_or(malformed)?;
    let number = |digits: &str| {
        let all_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        all_digits.then(|| digits.parse().unwrap_or(u64::MAX))
    };
    let mut first = None;
    for part in parts.split(',') {
        let (start, end) = part.split_once('-').ok_or(malformed)?;
        let (start, end) = (start.trim(), end.trim());
        let last = size.checked_sub(1);
        // `None` if the part cannot be given.
        let part = if start.is_empty() {
            let length = number(end).ok_or(malformed)?;
            size.checked_sub(length).zip(last)
        } else {
            let start = number(start).ok_or(malformed)?;
            let end = if end.is_empty() {
                u64::MAX
            } else {
                number(end).ok_or(malformed)?
            };
            last.map(|last| (start, end.min(last)))
        };
        first = first.or(part.filter(|(start, end)| start <= end));
    }
    first.ok_or((
        StatusCode::RANGE_NOT_SATISFIABLE,
        "Requested range not satisfiable",
    ))
}

/// An answer in place of the file, after which Mockoon sends no Callbacks.
fn unserved(mut refused: Response) -> Response {
    refused.extensions_mut().insert(Unserved);
    refused
}

/// Sends the file, or the part the request asks for, without reading it into memory.
pub(crate) fn stream(
    (mut file, size): (File, u64),
    mime: Option<&str>,
    request: &RequestData,
    mut status: StatusCode,
    headers: &mut HeaderMap,
) -> Response {
    let asked = request.head.headers.get(header::RANGE);
    let asked = asked.filter(|value| !value.is_empty());
    let mut length = size;
    if let Some(asked) = asked {
        let (start, end) = match range(&String::from_utf8_lossy(asked.as_bytes()), size) {
            Ok(part) => part,
            Err((status, message)) => {
                return unserved(response::text(status, std::mem::take(headers), message));
            }
        };
        // Cannot fail for a regular file and a position inside it.
        if let Err(error) = file.seek(SeekFrom::Start(start)) {
            let message = format!("{FILE_ERROR}: {error}");
            return unserved(response::text(status, std::mem::take(headers), &message));
        }
        status = StatusCode::PARTIAL_CONTENT;
        length = end - start + 1;
        let content_range = format!("bytes {start}-{end}/{size}");
        if let Ok(content_range) = HeaderValue::from_str(&content_range) {
            headers.insert(header::CONTENT_RANGE, content_range);
        }
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Some(mime) = mime {
            response::set_content_type(headers, mime);
        }
    }
    headers.remove(header::TRANSFER_ENCODING);
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    if matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED) {
        length = 0;
    }
    let body = FileBody {
        file: tokio::fs::File::from_std(file),
        left: length,
    };
    response::boxed(status, std::mem::take(headers), body.boxed(), Shown::File)
}

/// The next `left` bytes of a file, read a chunk at a time off the runtime's workers.
struct FileBody {
    file: tokio::fs::File,
    left: u64,
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        if self.left == 0 {
            return Poll::Ready(None);
        }
        let size = usize::try_from(self.left).map_or(CHUNK, |left| left.min(CHUNK));
        let mut chunk = vec![0; size];
        let mut buffer = ReadBuf::new(&mut chunk);
        ready!(Pin::new(&mut self.file).poll_read(context, &mut buffer))?;
        let read = buffer.filled().len();
        if read == 0 {
            // The head has promised more, so the connection has to end.
            return Poll::Ready(Some(
                Err("the file became shorter while it was sent".into()),
            ));
        }
        chunk.truncate(read);
        self.left = self
            .left
            .saturating_sub(u64::try_from(read).unwrap_or(u64::MAX));
        Poll::Ready(Some(Ok(Frame::data(chunk.into()))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}
