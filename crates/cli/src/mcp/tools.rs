//! The tools of `mockaw mcp`: those of Mockoon's MCP server, with its names and messages (MIT
//! license, see `THIRD_PARTY_NOTICES.md`), and our own to see into mocks and to change them.

mod edit;
mod inspect;
mod limit;
mod requests;
mod routes;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mockaw_core::{Environment, file_within};
use mockaw_server::{MockServer, Options};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use crate::log::{Console, Log};
use crate::openapi;
use crate::start::STOP_LIMIT;
use crate::{init, skill, strict};

/// The largest mock file that a tool reads.
const MAX_FILE: u64 = 64 << 20;
const TOO_LARGE: &str = "larger than 64 MiB, the most a tool reads";

#[derive(Deserialize)]
struct Start {
    data: String,
    port: Option<u16>,
}

#[derive(Deserialize)]
struct Named {
    uuid: String,
}

#[derive(Deserialize)]
struct Create {
    data: String,
    name: String,
    port: Option<u16>,
}

#[derive(Deserialize)]
struct Guide {
    topic: Option<String>,
}

/// The guide of `mockaw skill`, or one topic of it.
fn guide(asked: &Guide) -> Result<Done, String> {
    let text = skill::guide(asked.topic.as_deref())?.into_owned();
    let data = json!({ "text": text });
    Ok(Done::new(text, data))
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
}

/// What a mock file holds.
fn read(file: &Path) -> Result<Vec<u8>, String> {
    let mut content = Vec::new();
    File::open(file)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_end(&mut content))
        .map_err(|error| error.to_string())?;
    if content.len() as u64 > MAX_FILE {
        return Err(format!("it is {TOO_LARGE}"));
    }
    Ok(content)
}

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

/// What a list says of a file.
struct Listed {
    /// `None` for an `OpenAPI` specification, which gets one when it is read.
    uuid: Option<String>,
    name: String,
    /// As the file says, which may not be a number.
    port: Value,
}

/// The properties that a list reads from a JSON file; the rest is skipped over.
#[derive(Deserialize)]
struct Head {
    uuid: Option<Value>,
    name: Option<Value>,
    port: Option<Value>,
    openapi: Option<IgnoredAny>,
    swagger: Option<IgnoredAny>,
    info: Option<Value>,
}

/// The most problems that are written out, and the most of each.
const PROBLEMS: usize = 10;
const PROBLEM_LENGTH: usize = 256;

/// What `validate --strict` reports of an Environment File. Nothing of a specification.
fn reported(content: &[u8]) -> Vec<String> {
    let Ok(text) = str::from_utf8(content) else {
        return Vec::new();
    };
    let specification = serde_json::from_str::<Head>(text)
        .is_ok_and(|head| head.openapi.is_some() || head.swagger.is_some());
    if specification {
        return Vec::new();
    }
    // A file that was loaded is JSON.
    let Ok(found) = strict::report(text, true) else {
        return Vec::new();
    };
    let found = found.iter().map(|(_, problem)| problem.to_string());
    found.collect()
}

/// Adds to what `start_mock` says what is wrong with the file.
fn tell_problems(done: &mut Done, content: &[u8]) {
    let mut problems = reported(content);
    if problems.is_empty() {
        return;
    }
    let count = problems.len();
    problems.truncate(PROBLEMS);
    let mut problems = json!(problems);
    limit::cut_strings(&mut problems, PROBLEM_LENGTH);
    let shown = problems.as_array().into_iter().flatten();
    let shown: Vec<_> = shown
        .filter_map(Value::as_str)
        .map(|problem| format!("- {problem}"))
        .collect();
    let first = if count > shown.len() {
        format!(" The first {}:", shown.len())
    } else {
        String::new()
    };
    done.text.push(format!(
        "The file has {count} problems, as `mockaw validate --strict` reports them.{first}\n{}",
        shown.join("\n")
    ));
    done.data["problems"] = problems;
    done.data["problemCount"] = count.into();
}

/// Whether a YAML text is a specification: it has the property at its start of a line.
fn yaml_specification(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').lines().any(|line| {
        let line = line.trim_start_matches(['"', '\'']);
        ["openapi", "swagger"].iter().any(|key| {
            let rest = line.strip_prefix(key);
            rest.is_some_and(|rest| rest.trim_start_matches(['"', '\'', ' ']).starts_with(':'))
        })
    })
}

struct Loaded {
    /// With links and `..` followed.
    file: PathBuf,
    environment: Environment,
    content: Vec<u8>,
}

/// The folders that may be read and written, and the mock servers of this session.
pub(super) struct Mocks {
    folders: Vec<PathBuf>,
    running: Vec<Running>,
    /// What each file held when the client last saw or wrote it.
    seen: HashMap<PathBuf, u64>,
}

impl Mocks {
    pub(super) fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            running: Vec::new(),
            seen: HashMap::new(),
        }
    }

    /// The result of a tool, `Err` with what to say if it failed. `None` for a tool we do not
    /// have.
    pub(super) async fn call(&mut self, name: &str, given: &Value) -> Option<Result<Done, String>> {
        // A call without arguments is one with none.
        let none = json!({});
        let given = if given.is_null() { &none } else { given };
        Some(match name {
            "list_mocks" => Ok(self.list()),
            "start_mock" => match arguments(given) {
                Ok(start) => self.start(start).await,
                Err(message) => Err(message),
            },
            "list_running_mocks" => Ok(self.list_running()),
            "stop_mock" => match arguments::<Named>(given) {
                Ok(named) => self.stop(&named.uuid).await,
                Err(message) => Err(message),
            },
            "get_mock" => match arguments::<inspect::Get>(given) {
                Ok(get) => self.get(&get).await,
                Err(message) => Err(message),
            },
            "get_requests" => arguments(given).and_then(|asked| self.requests(&asked)),
            "reset_mock" => arguments::<Named>(given).and_then(|named| self.reset(&named.uuid)),
            "create_mock" => arguments(given).and_then(|asked| self.create(&asked)),
            "set_response" => arguments(given).and_then(|asked| self.set(&asked)),
            "get_guide" => arguments(given).and_then(|asked| guide(&asked)),
            _ => return None,
        })
    }

    fn list_folders(&self) -> String {
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|f| f.display().to_string())
            .collect();
        folders.join(", ")
    }

    /// What a list says of each file, and the files that are too large to be read for it.
    fn found(&self) -> (Vec<(PathBuf, Listed)>, Vec<String>) {
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        let mut large = Vec::new();
        for file in self.folders.iter().flat_map(|folder| mock_files(folder)) {
            let Some(real) = file_within(&self.folders, &file) else {
                continue;
            };
            // The same file may be in two of the folders, or be linked to.
            if !seen.insert(real.clone()) {
                continue;
            }
            if fs::metadata(&real).is_ok_and(|real| real.len() > MAX_FILE) {
                large.push(file.display().to_string());
            } else if let Some(listed) = describe(&real) {
                found.push((file, listed));
            }
        }
        (found, large)
    }

    fn list(&self) -> Done {
        let (found, mut large) = self.found();
        let mut uuids = HashMap::new();
        for uuid in found
            .iter()
            .filter_map(|(_, listed)| listed.uuid.as_deref())
        {
            *uuids.entry(uuid.to_owned()).or_insert(0_usize) += 1;
        }
        let mut lines = Vec::new();
        let mut mocks = Vec::new();
        let mut size = 0;
        for (file, listed) in &found {
            let shared = listed.uuid.as_ref().and_then(|uuid| uuids.get(uuid));
            let (line, data) = entry(file, listed, shared.is_some_and(|&files| files > 1));
            size += line.len();
            // Those that do not fit are only counted.
            if size > limit::RESULT {
                continue;
            }
            lines.push(line);
            mocks.push(data);
        }
        let text = if found.is_empty() {
            let folders = self.list_folders();
            format!("No mocks found. Searched directories: {folders}")
        } else {
            lines.join("\n")
        };
        let mut done = Done::new(text, json!({ "mocks": mocks }));
        let mut cut = Vec::new();
        if size > limit::RESULT {
            cut.push(format!(
                "Only {} of the {} mocks are listed. Name a narrower folder with --data-dir.",
                lines.len(),
                found.len()
            ));
        }
        if !large.is_empty() {
            let count = large.len();
            large.truncate(10);
            cut.push(format!(
                "Files left out, as they are {TOO_LARGE} ({count}): {}",
                large.join(", ")
            ));
        }
        if !cut.is_empty() {
            let cut = cut.join(" ");
            done.data["cut"] = cut.as_str().into();
            done.text.push(cut);
        }
        done
    }

    /// Writes the example of `mockaw init` to a new file.
    fn create(&mut self, asked: &Create) -> Result<Done, String> {
        let data = &asked.data;
        let failed = |why: &str| format!("cannot create {data}: {why}");
        let path = Path::new(data);
        if path.extension().is_none_or(|extension| extension != "json") {
            return Err(failed("the name of a mock file ends in .json"));
        }
        if asked.name.is_empty() {
            return Err(failed("give the mock a name"));
        }
        // The folder must be there, and be allowed once links and `..` are followed.
        let folder = path.parent().filter(|_| path.is_absolute());
        let file = folder
            .and_then(|folder| fs::canonicalize(folder).ok())
            .filter(|folder| {
                let mut allowed = self.folders.iter();
                allowed.any(|one| fs::canonicalize(one).is_ok_and(|one| folder.starts_with(one)))
            })
            .zip(path.file_name())
            .map(|(folder, name)| folder.join(name));
        let file = file.ok_or_else(|| {
            let folders = self.list_folders();
            failed(&format!(
                "it must be an absolute path in one of the allowed folders ({folders}), in a \
                 folder that exists"
            ))
        })?;
        let environment = init::example(Some(&asked.name), asked.port)?;
        let json = environment.to_json().map_err(|error| error.to_string())?;
        init::create(&file, &json).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => failed("it exists already, and is left as it is"),
            _ => failed(&error.to_string()),
        })?;
        self.seen
            .insert(file.clone(), edit::fingerprint(json.as_bytes()));
        let text = format!(
            "Created the mock '{}' in {}. It holds the example of `mockaw init`; see it with \
             get_mock, change it with set_response and serve it with start_mock.",
            environment.name,
            shown(&file)
        );
        let data = json!({
            "uuid": environment.uuid,
            "name": environment.name,
            "port": environment.port,
            "file": shown(&file),
        });
        Ok(Done::new(text, data))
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

    /// The file `data`, the Environment in it and a fingerprint of its content.
    async fn load(&self, data: &str) -> Result<Loaded, String> {
        let file = self.allowed(data)?;
        // Before it is read for good, so that a change in between counts as one.
        let content =
            read(&file).map_err(|error| format!("could not load file {data}: {error}"))?;
        let name = file
            .to_str()
            .ok_or_else(|| format!("could not load file {data}: its path is not UTF-8"))?;
        let environment = openapi::load(name, None, true, |_| Ok(false)).await?;
        Ok(Loaded {
            file,
            environment,
            content,
        })
    }

    /// Only one mock of a UUID runs at a time, whichever file it is from.
    fn check_not_running(&self, uuid: &str, name: &str, file: &Path) -> Result<(), String> {
        let Ok(running) = self.find(uuid) else {
            return Ok(());
        };
        let other = if running.file == file {
            String::new()
        } else {
            format!(" {} has the same UUID.", shown(file))
        };
        Err(format!(
            "Server for mock '{name}' is already running. It was started from {} and listens on \
             port {}.{other}",
            shown(&running.file),
            running.server.address().port()
        ))
    }

    async fn start(&mut self, start: Start) -> Result<Done, String> {
        let failed = |error: String| format!("Failed to start mock server: {error}");
        let Loaded {
            file,
            mut environment,
            content,
        } = self.load(&start.data).await.map_err(failed)?;
        let folder = file
            .parent()
            .map_or_else(|| file.clone(), Path::to_path_buf);
        let name = environment.name.clone();
        let uuid = environment.uuid.clone();
        self.check_not_running(&uuid, &name, &file)?;
        let failed = |error: String| format!("Failed to start mock server '{name}': {error}");
        if let Some(port) = start.port {
            environment.port = port;
        }
        // Mockoon listens on every interface then.
        if environment.hostname.is_empty() {
            "127.0.0.1".clone_into(&mut environment.hostname);
        }
        let scheme = if environment.tls_options.enabled {
            "https"
        } else {
            "http"
        };
        let (server, log) = self.serve(environment, folder).await.map_err(failed)?;
        let port = server.address().port();
        log.info(&format!("Server started on port {port}"));
        let address = format!("{scheme}://{}", server.address());
        // It has not been shown, so what was seen of it before stays.
        self.seen
            .entry(file.clone())
            .or_insert_with(|| edit::fingerprint(&content));
        let running = Running {
            file,
            uuid,
            address,
            name,
            server,
            log,
        };
        let mut done = Done::new(
            format!("Mock server '{}' started on port {port}.", running.name),
            running.data(),
        );
        // A block of its own: clients read the port from the first one.
        done.text.push(format!(
            "UUID: {}\nAddress: {}",
            running.uuid, running.address
        ));
        // It starts all the same, as `mockaw start` does.
        tell_problems(&mut done, &content);
        self.running.push(running);
        Ok(done)
    }

    /// Runs `environment`, logging as it goes.
    async fn serve(
        &self,
        environment: Environment,
        folder: PathBuf,
    ) -> Result<(MockServer, Arc<Log>), String> {
        let log = Arc::new(Log::new(&environment, true, false, Console::Errors));
        let options = Options {
            folder,
            allowed_folders: Some(self.folders.clone()),
            // What a tool does with a mock, it does here, not over the network.
            admin_api: None,
            max_transactions: requests::KEPT,
            // No tool shows them, and they would push received requests out.
            keep_callbacks: false,
            ..Options::default()
        };
        let events = Arc::clone(&log);
        let server = MockServer::start(environment, options, move |event| events.event(event));
        let server = server.await.map_err(|error| {
            log.error(&error.to_string());
            error.to_string()
        })?;
        Ok((server, log))
    }

    fn list_running(&self) -> Done {
        if self.running.is_empty() {
            let text = "No mock servers are currently running.".to_owned();
            return Done::new(text, json!({ "mocks": [] }));
        }
        let mut lines = Vec::new();
        let mut mocks = Vec::new();
        let mut size = 0;
        for running in &self.running {
            let mut data = running.data();
            // So that a long name does not push other mocks out.
            limit::cut_strings(&mut data, 256);
            size += limit::size(&data);
            if size > limit::RESULT {
                break;
            }
            lines.push(format!(
                "- [{}] {} (port: {})",
                running.uuid,
                data["name"].as_str().unwrap_or_default(),
                data["port"]
            ));
            mocks.push(data);
        }
        let mut done = Done::new(lines.join("\n"), json!({ "mocks": mocks }));
        if lines.len() < self.running.len() {
            let cut = format!(
                "Only {} of the {} running mocks are listed.",
                lines.len(),
                self.running.len()
            );
            done.data["cut"] = cut.as_str().into();
            done.text.push(cut);
        }
        done
    }

    /// Where the mock server with this UUID is in the list of the running ones.
    fn position(&self, uuid: &str) -> Result<usize, String> {
        let index = self.running.iter().position(|running| running.uuid == uuid);
        index.ok_or_else(|| format!("No running mock server found with UUID '{uuid}'."))
    }

    fn find(&self, uuid: &str) -> Result<&Running, String> {
        Ok(&self.running[self.position(uuid)?])
    }

    async fn stop(&mut self, uuid: &str) -> Result<Done, String> {
        let index = self.position(uuid)?;
        let running = self.running.remove(index);
        let stopped = Done::new(
            format!("Mock server '{}' stopped.", running.name),
            json!({ "uuid": running.uuid, "name": running.name }),
        );
        stop_server(running).await;
        Ok(stopped)
    }

    pub(super) async fn stop_all(&mut self) {
        for running in self.running.drain(..) {
            stop_server(running).await;
        }
    }

    async fn get(&mut self, asked: &inspect::Get) -> Result<Done, String> {
        let loaded = self.load(&asked.data).await?;
        let done = inspect::get(loaded.environment, asked)?;
        let fingerprint = edit::fingerprint(&loaded.content);
        self.seen.insert(loaded.file, fingerprint);
        Ok(done)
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

/// One file as `list_mocks` writes it, in words and as data.
fn entry(file: &Path, listed: &Listed, shared: bool) -> (String, Value) {
    let mut data = json!({ "name": listed.name, "file": file.to_string_lossy() });
    let Some(uuid) = &listed.uuid else {
        data["openapi"] = true.into();
        let (name, file) = (&listed.name, file.display());
        let line = format!("- OpenAPI specification: {name} (file: {file})");
        return (line, data);
    };
    data["uuid"] = uuid.as_str().into();
    if listed.port.is_u64() {
        data["port"] = listed.port.clone();
    }
    let mut line = format!(
        "- [{uuid}] {} (port: {}, file: {})",
        listed.name,
        listed.port,
        file.display()
    );
    if shared {
        data["sharedUuid"] = true.into();
        line.push_str(" [same UUID as another file]");
    }
    (line, data)
}

/// What a list says of a file. `None` if it is neither a mock nor a specification.
fn describe(file: &Path) -> Option<Listed> {
    let content = read(file).ok()?;
    let named = || {
        file.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    let specification = |name| Listed {
        uuid: None,
        name,
        port: Value::Null,
    };
    if file
        .extension()
        .is_some_and(|extension| extension != "json")
    {
        let found = str::from_utf8(&content).is_ok_and(yaml_specification);
        return found.then(|| specification(named()));
    }
    let head: Head = serde_json::from_slice(&content).ok()?;
    if head.openapi.is_some() || head.swagger.is_some() {
        let title = head.info.as_ref().and_then(|info| info["title"].as_str());
        return Some(specification(title.map_or_else(named, str::to_owned)));
    }
    let uuid = head.uuid?;
    let uuid = uuid.as_str().filter(|uuid| !uuid.is_empty())?;
    Some(Listed {
        uuid: Some(uuid.to_owned()),
        name: head
            .name
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        port: head.port.unwrap_or_default(),
    })
}

/// The files directly in `folder` that may be mocks, by name. A folder that cannot be read has
/// none.
fn mock_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| {
                ["json", "yaml", "yml"].iter().any(|one| extension == *one)
            })
        })
        .collect();
    files.sort();
    files
}
