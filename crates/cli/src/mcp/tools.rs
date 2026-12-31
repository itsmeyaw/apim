//! The tools of `mockaw mcp`: those of Mockoon's MCP server, with its names and messages (MIT
//! license, see `THIRD_PARTY_NOTICES.md`), and our own to see into mocks and to change them.

mod edit;
mod inspect;
mod limit;
mod requests;
mod routes;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mockaw_core::{Environment, file_within};
use mockaw_server::{MockServer, Options};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::log::{Console, Log};
use crate::openapi;
use crate::skill;
use crate::start::STOP_LIMIT;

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

struct Listed {
    uuid: String,
    name: String,
    /// As the file says, which may not be a number.
    port: Value,
}

struct Loaded {
    /// With links and `..` followed.
    file: PathBuf,
    environment: Environment,
    fingerprint: u64,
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

    fn list(&self) -> Done {
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        let mut mocks = Vec::new();
        let mut size = 0;
        let mut large = Vec::new();
        for file in self.folders.iter().flat_map(|folder| json_files(folder)) {
            if fs::metadata(&file).is_ok_and(|found| found.len() > MAX_FILE) {
                large.push(file.display().to_string());
            } else if let Some(mock) = self.describe(&file)
                && seen.insert(mock.uuid.clone())
            {
                let line = format!(
                    "- [{}] {} (port: {}, file: {})",
                    mock.uuid,
                    mock.name,
                    mock.port,
                    file.display()
                );
                size += line.len();
                // Those that do not fit are only counted.
                if size > limit::RESULT {
                    continue;
                }
                lines.push(line);
                let mut data =
                    json!({ "uuid": mock.uuid, "name": mock.name, "file": file.to_string_lossy() });
                if mock.port.is_u64() {
                    data["port"] = mock.port;
                }
                mocks.push(data);
            }
        }
        let text = if seen.is_empty() {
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
                seen.len()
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

    /// What a list says of a mock file. `None` if it is not one.
    fn describe(&self, file: &Path) -> Option<Listed> {
        let content = read(&file_within(&self.folders, file)?).ok()?;
        let mut mock: Value = serde_json::from_slice(&content).ok()?;
        let uuid = mock["uuid"].as_str().filter(|uuid| !uuid.is_empty())?;
        Some(Listed {
            uuid: uuid.to_owned(),
            name: mock["name"].as_str().unwrap_or_default().to_owned(),
            port: mock["port"].take(),
        })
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
            environment,
            fingerprint: edit::fingerprint(&content),
            file,
        })
    }

    async fn start(&mut self, start: Start) -> Result<Done, String> {
        let failed = |error: String| format!("Failed to start mock server: {error}");
        let Loaded {
            file,
            mut environment,
            fingerprint,
        } = self.load(&start.data).await.map_err(failed)?;
        let folder = file
            .parent()
            .map_or_else(|| file.clone(), Path::to_path_buf);
        let name = environment.name.clone();
        let uuid = environment.uuid.clone();
        if self.running.iter().any(|running| running.uuid == uuid) {
            return Err(format!("Server for mock '{name}' is already running."));
        }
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
        self.seen.entry(file.clone()).or_insert(fingerprint);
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
        self.seen.insert(loaded.file, loaded.fingerprint);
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

/// The `.json` files directly in `folder`, by name. A folder that cannot be read has none.
fn json_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    files
}
