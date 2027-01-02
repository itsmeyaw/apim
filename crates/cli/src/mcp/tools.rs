//! The tools of `mockaw mcp`: those of Mockoon's MCP server, with its names and messages (MIT
//! license, see `THIRD_PARTY_NOTICES.md`), and our own to see into mocks and to change them.

mod create_mock;
mod get_guide;
mod get_mock;
mod get_requests;
mod limit;
mod list_mocks;
mod list_running_mocks;
mod reset_mock;
mod routes;
mod schema;
mod set_response;
mod start_mock;
mod stop_mock;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use mockaw_core::{KnownFiles, file_within, fingerprint};
use mockaw_server::{MockServer, OpenedFile, References, STOP_LIMIT, open_text};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::log::Log;
use crate::{data, openapi};

/// The largest mock file that a tool reads.
const MAX_FILE: usize = 64 << 20;
const TOO_LARGE: &str = "larger than 64 MiB, the most a tool reads";

/// One tool: what an assistant is told of it, and what it does.
struct Tool {
    name: &'static str,
    description: String,
    input: Value,
    output: Value,
    annotations: Value,
    /// Gets the arguments once [`schema::check`] has passed them.
    action: for<'a> fn(&'a mut Mocks, &'a Value) -> Answer<'a>,
}

/// The result of a tool, `Err` with what to say if it failed.
type Answer<'a> = Pin<Box<dyn Future<Output = Result<Done, String>> + 'a>>;

/// Every tool, in the order they are listed.
static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    vec![
        list_mocks::tool(),
        start_mock::tool(),
        list_running_mocks::tool(),
        stop_mock::tool(),
        get_mock::tool(),
        get_requests::tool(),
        reset_mock::tool(),
        set_response::tool(),
        create_mock::tool(),
        get_guide::tool(),
    ]
});

/// What `tools/list` answers.
pub(super) fn definitions() -> Value {
    let tools = TOOLS.iter().map(|tool| {
        json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.input,
            "outputSchema": tool.output,
            "annotations": tool.annotations,
        })
    });
    tools.collect()
}

/// What a tool that worked gives: text for every client, and the same as data for newer ones.
pub(super) struct Done {
    pub(super) text: Vec<String>,
    pub(super) data: Value,
}

impl Done {
    fn new(text: String, data: Value) -> Self {
        Self {
            text: vec![text],
            data,
        }
    }

    /// Adds what [`warnings`] found, for which the tool has [`schema::warnings`].
    fn warn(&mut self, warnings: &[String]) {
        if !warnings.is_empty() {
            self.data["warnings"] = json!(warnings);
            let warnings = warnings.join("\n- ");
            self.text.push(format!("Warnings:\n- {warnings}"));
        }
    }
}

/// What an assistant has to know of how a file was read: what an import left out of a
/// specification, or what was replaced in an Environment File.
fn warnings(opened: &OpenedFile) -> Vec<String> {
    let mut warnings = opened.left_out.clone();
    warnings.extend(openapi::repairs(opened));
    warnings
}

/// What a mock file holds.
fn read(file: &Path) -> Result<Vec<u8>, String> {
    let mut content = Vec::new();
    File::open(file)
        .and_then(|file| file.take(MAX_FILE as u64 + 1).read_to_end(&mut content))
        .map_err(|error| error.to_string())?;
    if content.len() > MAX_FILE {
        return Err(format!("it is {TOO_LARGE}"));
    }
    Ok(content)
}

/// What `data` leads to, step by step: to a name in a folder, with links and `..` of the folder
/// followed, and from there to the `file`. So a link is the same by every spelling, and is told
/// from the file it leads to.
fn steps(data: &str, file: &Path) -> Vec<(PathBuf, PathBuf)> {
    let data = Path::new(data);
    let folder = data
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let folder = fs::canonicalize(folder.unwrap_or(Path::new(".")));
    let place = folder.ok().zip(data.file_name());
    let place = place.map_or_else(|| data.to_owned(), |(folder, name)| folder.join(name));
    let mut steps = Vec::new();
    if place != data {
        steps.push((data.to_owned(), place.clone()));
    }
    steps.push((place, file.to_owned()));
    steps
}

/// Reads the arguments of a tool. Null for an optional one means "not given", as many clients send
/// it. That is tolerated on purpose, and the schemas do not advertise it.
fn arguments<'a, T: Deserialize<'a>>(given: &'a Value) -> Result<T, String> {
    T::deserialize(given).map_err(|error| format!("Invalid arguments: {error}"))
}

struct Running {
    /// The file it was started from, with links and `..` followed.
    file: PathBuf,
    uuid: String,
    /// `http://` or `https://` and where it listens.
    address: String,
    name: String,
    server: MockServer,
    log: Arc<Log>,
}

struct Loaded {
    /// With links and `..` followed.
    file: PathBuf,
    opened: OpenedFile,
}

/// The folders that may be read and written, and the mock servers of this session.
pub(super) struct Mocks {
    folders: Vec<PathBuf>,
    running: Vec<Running>,
    /// What each file held when the client last saw or wrote it, by its path with links and `..`
    /// followed.
    known: KnownFiles,
    /// What each path led to then, see [`steps`].
    led: HashMap<PathBuf, PathBuf>,
}

impl Mocks {
    pub(super) fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            running: Vec::new(),
            known: KnownFiles::default(),
            led: HashMap::new(),
        }
    }

    /// The result of a tool, `Err` with what to say if it failed. `None` for a tool we do not
    /// have.
    pub(super) async fn call(&mut self, name: &str, given: &Value) -> Option<Result<Done, String>> {
        let tool = TOOLS.iter().find(|tool| tool.name == name)?;
        // A call without arguments is one with none.
        let mut given = if given.is_null() {
            json!({})
        } else {
            given.clone()
        };
        if let Err(error) = schema::check(&tool.input, &mut given) {
            return Some(Err(format!("Invalid arguments: {error}")));
        }
        Some((tool.action)(self, &given).await)
    }

    fn list_folders(&self) -> String {
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|f| f.display().to_string())
            .collect();
        folders.join(", ")
    }

    /// The file that `data` leads to, if it is in the allowed folders.
    fn allowed(&self, data: &str) -> Result<PathBuf, String> {
        file_within(&self.folders, Path::new(data)).ok_or_else(|| {
            format!(
                "could not load file {data}: it is not a file in the allowed folders ({}). Use \
                 list_mocks to find one, or have `mockaw mcp` started with --data-dir.",
                self.list_folders()
            )
        })
    }

    /// The file `data` and what is in it. It is read once, so that what is opened is what was
    /// checked.
    fn load(&self, data: &str) -> Result<Loaded, String> {
        let file = self.allowed(data)?;
        let failed = |error: String| data::unreadable(data, &error);
        let content = read(&file).map_err(failed)?;
        let text = String::from_utf8(content).map_err(|error| failed(error.to_string()))?;
        let name = file
            .to_str()
            .ok_or_else(|| failed("its path is not UTF-8".to_owned()))?;
        let opened = open_text(name, text, References::FollowedUpTo(MAX_FILE));
        let opened = opened.or_else(|failure| openapi::rescue(name, failure, |_| Ok(false)))?;
        openapi::warn(&opened.left_out);
        Ok(Loaded { file, opened })
    }

    /// The client saw or wrote `content`, in the `file` that `data` leads to.
    fn saw(&mut self, data: &str, file: &Path, content: &[u8]) {
        self.led.extend(steps(data, file));
        self.known.remember(file, content);
    }

    /// Like [`Self::saw`], for what was not shown: what the client saw before stays.
    fn served(&mut self, data: &str, file: &Path, content: &[u8]) {
        for (from, to) in steps(data, file) {
            self.led.entry(from).or_insert(to);
        }
        if self.known.get(file).is_none() {
            self.known.remember(file, content);
        }
    }

    /// Whether `data` now leads to another file than the client saw, or `file` holds something
    /// else.
    fn changed(&self, data: &str, file: &Path, content: &[u8]) -> bool {
        let elsewhere = |(from, to)| self.led.get(&from).is_some_and(|led| *led != to);
        let known = self.known.get(file);
        steps(data, file).into_iter().any(elsewhere)
            || known.is_some_and(|known| known != fingerprint(content))
    }

    /// Where the mock server with this UUID is in the list of the running ones.
    fn position(&self, uuid: &str) -> Result<usize, String> {
        let index = self.running.iter().position(|running| running.uuid == uuid);
        index.ok_or_else(|| format!("No running mock server found with UUID '{uuid}'."))
    }

    fn find(&self, uuid: &str) -> Result<&Running, String> {
        Ok(&self.running[self.position(uuid)?])
    }

    pub(super) async fn stop_all(&mut self) {
        for running in self.running.drain(..) {
            stop_server(running).await;
        }
    }
}

impl Running {
    fn data(&self) -> Value {
        json!({
            "uuid": self.uuid,
            "name": self.name,
            "address": self.address,
            "port": self.server.address().port(),
        })
    }
}

async fn stop_server(running: Running) {
    running.server.stop(STOP_LIMIT).await;
    running.log.info("Server stopped");
}

/// `file` without the `\\?\` that Windows puts before a path whose links were followed.
fn shown(file: &Path) -> String {
    let name = file.to_string_lossy();
    match name.strip_prefix(r"\\?\") {
        Some(drive) if drive.get(1..2) == Some(":") => drive.to_owned(),
        _ => name.into_owned(),
    }
}
