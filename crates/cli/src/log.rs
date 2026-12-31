//! The log of one Mock Server: JSON lines as Mockoon's CLI writes them, in `~/.mockaw/logs/` and
//! on the [`Console`].

use std::collections::BTreeMap;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use mockaw_core::Environment;
use mockaw_server::{Event, Transaction, WebSocketConnection};
use serde_json::{Value, json};

/// What of the log is shown besides the file.
#[derive(Clone, Copy)]
pub(crate) enum Console {
    /// Every line, on stdout.
    Stdout,
    /// Errors only, on stderr: stdout belongs to a protocol.
    Errors,
}

pub(crate) struct Log {
    environment_name: String,
    environment_uuid: String,
    file: Option<Mutex<File>>,
    /// Writes each Transaction in full, as `--log-transaction` asks.
    full_transactions: bool,
    console: Console,
}

/// The log file, named after the Environment as Mockoon names it.
fn open_file(name: &str) -> io::Result<File> {
    let name = name.trim().to_lowercase().replace([' ', '/', '\\'], "-");
    let name = if name.is_empty() { "mock" } else { &name };
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let folder = home.join(".mockaw").join("logs");
    let mut folders = DirBuilder::new();
    folders.recursive(true);
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    // A log can hold the Admin API token and what requests carried. Windows keeps a user's home
    // folder to that user already.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        folders.mode(0o700);
        options.mode(0o600);
    }
    folders.create(&folder)?;
    options.open(folder.join(format!("{name}.log")))
}

impl Log {
    /// A log file that cannot be opened is reported and then done without.
    pub(crate) fn new(
        environment: &Environment,
        to_file: bool,
        full_transactions: bool,
        console: Console,
    ) -> Self {
        let file = to_file.then(|| open_file(&environment.name));
        let (file, failure) = match file {
            Some(Ok(file)) => (Some(Mutex::new(file)), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let log = Self {
            environment_name: environment.name.clone(),
            environment_uuid: environment.uuid.clone(),
            file,
            full_transactions,
            console,
        };
        if let Some(error) = failure {
            log.error(&format!("Cannot open the log file: {error}"));
        }
        log
    }

    pub(crate) fn info(&self, message: &str) {
        self.write("info", message, []);
    }

    pub(crate) fn warn(&self, message: &str) {
        self.write("warn", message, []);
    }

    pub(crate) fn error(&self, message: &str) {
        self.write("error", message, []);
    }

    pub(crate) fn event(&self, event: Event) {
        match event {
            Event::Transaction(transaction) if transaction.callback.is_some() => {
                self.callback(&transaction);
            }
            Event::Transaction(transaction) => {
                let method = transaction.method.to_ascii_uppercase();
                let full = self.full_transactions.then(|| {
                    let mut entry = transaction.log_entry();
                    entry["request"]["method"] = method.as_str().into();
                    ("transaction", entry)
                });
                let fields = [
                    ("requestMethod", method.into()),
                    ("requestPath", transaction.path.as_str().into()),
                    ("requestProxied", transaction.proxied.into()),
                    ("responseStatus", transaction.status.into()),
                ];
                self.write(
                    "info",
                    "Transaction recorded",
                    fields.into_iter().chain(full),
                );
            }
            // Only asked for over the Admin API, which logs nothing.
            Event::Cleared => {}
            Event::WebSocketOpened(connection) => {
                let message = "New WebSocket connection";
                self.web_socket(message, &connection, Self::of_route(&connection));
            }
            Event::WebSocketMessage {
                connection,
                message,
                truncated,
            } => {
                let data = self.full_transactions.then(|| {
                    let data = ("messageData", message.into());
                    let cut = truncated.then(|| ("truncated", true.into()));
                    [Some(data), cut].into_iter().flatten()
                });
                let fields = Self::of_route(&connection).into_iter();
                let fields = fields.chain(data.into_iter().flatten());
                self.web_socket("WebSocket message received", &connection, fields);
            }
            Event::WebSocketClosed {
                connection,
                code,
                reason,
            } => {
                let fields = [("code", code.into()), ("reason", reason.into())];
                self.web_socket("WebSocket closed", &connection, fields);
            }
            Event::Error { message, route } => {
                let route = route.map(|route| {
                    [
                        ("routePath", route.path.into()),
                        ("routeUUID", route.uuid.into()),
                    ]
                });
                self.write("error", &message, route.into_iter().flatten());
            }
        }
    }

    fn of_route(connection: &WebSocketConnection) -> [(&'static str, Value); 2] {
        [
            ("url", connection.path.as_str().into()),
            ("routeUUID", connection.route_uuid.as_str().into()),
        ]
    }

    /// A line about a WebSocket, with the upgrade request if Transactions are logged in full.
    fn web_socket(
        &self,
        message: &str,
        connection: &WebSocketConnection,
        fields: impl IntoIterator<Item = (&'static str, Value)>,
    ) {
        let full = self
            .full_transactions
            .then(|| ("inflightRequest", connection.log_entry()));
        let uuid = ("websocketUuid", connection.uuid.to_string().into());
        let fields = fields.into_iter().chain([uuid]).chain(full);
        self.write("info", message, fields);
    }

    /// Mockoon's line for a Callback that was answered. One that failed is an error line.
    fn callback(&self, transaction: &Transaction) {
        let Some(name) = transaction.callback.as_deref() else {
            return;
        };
        if transaction.status == 0 {
            return;
        }
        let method = transaction.method.to_ascii_lowercase();
        let full = self.full_transactions.then(|| {
            let entry = transaction.log_entry();
            let (request, response) = (&entry["request"], &entry["response"]);
            let callback = json!({
                "name": name,
                "url": transaction.path,
                "method": method,
                "requestBody": request["body"],
                "requestHeaders": request["headers"],
                "status": transaction.status,
                "responseBody": response["body"],
                "responseHeaders": response["headers"],
            });
            ("callback", callback)
        });
        let fields = [
            ("callbackName", name.into()),
            ("callbackMethod", method.as_str().into()),
            ("callbackUrl", transaction.path.as_str().into()),
            ("callbackStatus", transaction.status.into()),
        ];
        self.write("info", "Callback invoked", fields.into_iter().chain(full));
    }

    fn write(
        &self,
        level: &str,
        message: &str,
        fields: impl IntoIterator<Item = (&'static str, Value)>,
    ) {
        // Winston writes the keys in alphabetical order.
        let mut line: BTreeMap<&str, Value> = fields.into_iter().collect();
        line.extend([
            ("app", "mockaw-server".into()),
            ("environmentName", self.environment_name.as_str().into()),
            ("environmentUUID", self.environment_uuid.as_str().into()),
            ("level", level.into()),
            ("message", message.into()),
            ("timestamp", timestamp(SystemTime::now()).into()),
        ]);
        let Ok(line) = serde_json::to_string(&line) else {
            return;
        };
        let line = line + "\n";
        // Nothing is left to tell the user if a log line cannot be written.
        match self.console {
            Console::Stdout => drop(io::stdout().lock().write_all(line.as_bytes())),
            Console::Errors if level == "error" => {
                drop(io::stderr().lock().write_all(line.as_bytes()));
            }
            Console::Errors => {}
        }
        if let Some(Ok(mut file)) = self.file.as_ref().map(Mutex::lock) {
            drop(file.write_all(line.as_bytes()));
        }
    }
}

/// UTC as in `2026-12-31T23:59:59.999Z`.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH);
    let since = since.map_or(0, |since| since.as_millis());
    let millis = since % 1000;
    let seconds = since / 1000;
    let (days, seconds) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's `civil_from_days`, for years after 1970.
    let days = days + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    let year = era * 400 + year_of_era + u128::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timestamps_are_iso_8601() {
        for (millis, text) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400_123, "2000-02-29T00:00:00.123Z"),
            (1_798_761_599_999, "2026-12-31T23:59:59.999Z"),
        ] {
            assert_eq!(timestamp(UNIX_EPOCH + Duration::from_millis(millis)), text);
        }
    }
}
