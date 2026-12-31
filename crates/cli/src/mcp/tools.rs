//! The tools of `mockaw mcp`: those of Mockoon's MCP server, with its names and messages (MIT
//! license, see `THIRD_PARTY_NOTICES.md`), and `get_mock`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mockaw_core::{Environment, file_within};
use mockaw_server::{MockServer, Options};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::log::{Console, Log};
use crate::openapi;
use crate::start::STOP_LIMIT;

/// What `tools/list` answers.
pub(super) fn definitions() -> Value {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": { "type": "object", "properties": properties, "required": required },
        })
    };
    let data = json!({
        "type": "string",
        "description": "Absolute path of the Environment or OpenAPI file, as list_mocks gives it",
    });
    json!([
        tool(
            "list_mocks",
            "Lists the local mock files (Environment Files) with their UUID, name, port and path. \
             Looks in the Mockaw app's data folder and the folders given with --data-dir.",
            json!({}),
            &[],
        ),
        tool(
            "start_mock",
            "Starts a mock server from a local mock file. It listens on this computer only, unless \
             the file names a hostname, and stops when this session ends.",
            json!({
                "data": data,
                "port": { "type": "integer", "description": "Port to use instead of the file's" },
            }),
            &["data"],
        ),
        tool(
            "list_running_mocks",
            "Lists the mock servers started in this session, with their UUID, name and port.",
            json!({}),
            &[],
        ),
        tool(
            "stop_mock",
            "Stops a mock server started in this session.",
            json!({
                "uuid": { "type": "string", "description": "UUID as list_running_mocks gives it" },
            }),
            &["uuid"],
        ),
        tool(
            "get_mock",
            "Gives the whole content of a local mock file as Environment JSON: routes, responses, \
             rules and data. An OpenAPI file is given as the Environment it becomes.",
            json!({ "data": data }),
            &["data"],
        ),
    ])
}

#[derive(Deserialize)]
struct Start {
    data: String,
    port: Option<u16>,
}

#[derive(Deserialize)]
struct Stop {
    uuid: String,
}

#[derive(Deserialize)]
struct Get {
    data: String,
}

fn arguments<'a, T: Deserialize<'a>>(given: &'a Value) -> Result<T, String> {
    T::deserialize(given).map_err(|error| format!("Invalid arguments: {error}"))
}

struct Running {
    uuid: String,
    name: String,
    server: MockServer,
    log: Arc<Log>,
}

/// The folders that may be read and the mock servers of this session.
pub(super) struct Mocks {
    folders: Vec<PathBuf>,
    running: Vec<Running>,
}

impl Mocks {
    pub(super) fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            running: Vec::new(),
        }
    }

    /// The text of a tool's result, `Err` if it failed. `None` for a tool we do not have.
    pub(super) async fn call(
        &mut self,
        name: &str,
        given: &Value,
    ) -> Option<Result<String, String>> {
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
            "stop_mock" => match arguments(given) {
                Ok(stop) => self.stop(stop).await,
                Err(message) => Err(message),
            },
            "get_mock" => match arguments::<Get>(given) {
                Ok(get) => self.get(&get.data).await,
                Err(message) => Err(message),
            },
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

    fn list(&self) -> String {
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        for file in self.folders.iter().flat_map(|folder| json_files(folder)) {
            if let Some((uuid, line)) = self.describe(&file)
                && seen.insert(uuid)
            {
                lines.push(line);
            }
        }
        if lines.is_empty() {
            let folders = self.list_folders();
            return format!("No mocks found. Searched directories: {folders}");
        }
        lines.join("\n")
    }

    /// The UUID of a mock file and its line in the list. `None` if it is not one.
    fn describe(&self, file: &Path) -> Option<(String, String)> {
        let text = fs::read_to_string(file_within(&self.folders, file)?).ok()?;
        let mock: Value = serde_json::from_str(&text).ok()?;
        let uuid = mock["uuid"].as_str().filter(|uuid| !uuid.is_empty())?;
        let name = mock["name"].as_str().unwrap_or_default();
        let line = format!(
            "- [{uuid}] {name} (port: {}, file: {})",
            mock["port"],
            file.display()
        );
        Some((uuid.to_owned(), line))
    }

    /// The Environment in `data`, and the folder its relative paths start at.
    async fn load(&self, data: &str) -> Result<(Environment, PathBuf), String> {
        let file = file_within(&self.folders, Path::new(data)).ok_or_else(|| {
            format!(
                "could not load file {data}: it is not a file in the allowed folders ({}). Use \
                 list_mocks to find one, or have `mockaw mcp` started with --data-dir.",
                self.list_folders()
            )
        })?;
        let name = file
            .to_str()
            .ok_or_else(|| format!("could not load file {data}: its path is not UTF-8"))?;
        let environment = openapi::load(name, None, true, |_| false).await?;
        let folder = file.parent().map(Path::to_path_buf).unwrap_or(file);
        Ok((environment, folder))
    }

    /// Refuses an Environment whose Mock Server would read a file elsewhere.
    fn check_files(&self, environment: &Environment, folder: &Path) -> Result<(), String> {
        let tls = &environment.tls_options;
        let named = [&tls.pfx_path, &tls.cert_path, &tls.key_path, &tls.ca_path];
        let outside = named.into_iter().filter(|_| tls.enabled).find(|named| {
            !named.is_empty() && file_within(&self.folders, &folder.join(named)).is_none()
        });
        match outside {
            Some(named) => Err(format!(
                "its TLS file {named} is missing or outside the allowed folders"
            )),
            None => Ok(()),
        }
    }

    async fn start(&mut self, start: Start) -> Result<String, String> {
        let failed = |error: String| format!("Failed to start mock server: {error}");
        let (mut environment, folder) = self.load(&start.data).await.map_err(failed)?;
        let name = environment.name.clone();
        let uuid = environment.uuid.clone();
        if self.running.iter().any(|running| running.uuid == uuid) {
            return Err(format!("Server for mock '{name}' is already running."));
        }
        let failed = |error: String| format!("Failed to start mock server '{name}': {error}");
        self.check_files(&environment, &folder).map_err(failed)?;
        if let Some(port) = start.port {
            environment.port = port;
        }
        // Mockoon listens on every interface then.
        if environment.hostname.is_empty() {
            "127.0.0.1".clone_into(&mut environment.hostname);
        }
        let log = Arc::new(Log::new(&environment, true, false, Console::Errors));
        let options = Options {
            folder,
            // Nothing here reads them.
            admin_api: None,
            max_transactions: 0,
            ..Options::default()
        };
        let events = Arc::clone(&log);
        let server = MockServer::start(environment, options, move |event| events.event(event));
        let server = server.await.map_err(|error| {
            log.error(&error.to_string());
            failed(error.to_string())
        })?;
        let port = server.address().port();
        log.info(&format!("Server started on port {port}"));
        let started = format!("Mock server '{name}' started on port {port}.");
        self.running.push(Running {
            uuid,
            name,
            server,
            log,
        });
        Ok(started)
    }

    fn list_running(&self) -> String {
        if self.running.is_empty() {
            return "No mock servers are currently running.".to_owned();
        }
        let lines: Vec<_> = self
            .running
            .iter()
            .map(|running| {
                let port = running.server.address().port();
                format!("- [{}] {} (port: {port})", running.uuid, running.name)
            })
            .collect();
        lines.join("\n")
    }

    async fn stop(&mut self, stop: Stop) -> Result<String, String> {
        let uuid = stop.uuid;
        let index = self.running.iter().position(|running| running.uuid == uuid);
        let index =
            index.ok_or_else(|| format!("No running mock server found with UUID '{uuid}'."))?;
        let running = self.running.remove(index);
        let stopped = format!("Mock server '{}' stopped.", running.name);
        stop_server(running).await;
        Ok(stopped)
    }

    pub(super) async fn stop_all(&mut self) {
        for running in self.running.drain(..) {
            stop_server(running).await;
        }
    }

    async fn get(&self, data: &str) -> Result<String, String> {
        let (environment, _) = self.load(data).await?;
        environment.to_json().map_err(|error| error.to_string())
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
