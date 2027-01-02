//! `start_mock`: serves a mock file, and says what is wrong with it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mockaw_core::Environment;
use mockaw_server::{MockServer, Options};
use serde::Deserialize;
use serde_json::{Value, json};

use super::schema::{changes, data, integer, kind, only, running, told};
use super::{
    Done, Head, Loaded, Mocks, Running, Tool, arguments, fingerprint, get_requests, limit, shown,
};
use crate::log::{Console, Log};
use crate::strict;

#[derive(Deserialize)]
struct Start {
    data: String,
    port: Option<u16>,
}

/// The most problems that are written out, and the most of each.
const PROBLEMS: usize = 10;
const PROBLEM_LENGTH: usize = 256;

/// What the tool gives.
fn started() -> Value {
    let mut schema = running();
    schema["properties"]["problems"] = json!({
        "type": "array",
        "items": kind("string"),
        "description": "The first problems that `validate --strict` reports of the file",
    });
    schema["properties"]["problemCount"] = told("integer", "How many problems the file has");
    schema
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "start_mock",
        description: "Starts a mock server from a local mock file, and gives its UUID, address \
             and port. It listens on this computer only, unless the file names a \
             hostname, and stops when this session ends. A file with problems is \
             started too, and the result lists them. TLS without a certificate of its own uses \
             Mockaw's, one per installation, kept in ~/.mockaw/tls."
            .to_owned(),
        input: only(
            json!({
                "data": data(),
                "port": integer(
                    0,
                    Some(u16::MAX),
                    "Port to use instead of the file's; 0 takes a free one",
                ),
            }),
            &["data"],
        ),
        output: started(),
        annotations: changes(false, true),
        action: |mocks, given| Box::pin(async move { mocks.start(arguments(given)?).await }),
    }
}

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

impl Mocks {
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
            .or_insert_with(|| fingerprint(&content));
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
            max_transactions: get_requests::KEPT,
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
}
