//! The Transactions of each Environment: which are listed, which one is looked at, and turning them
//! into Routes and cURL commands. They stay in the server crate's list; only references are held.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use mockaw_server::{Headers, MAX_TRANSACTIONS, Transaction, Transactions, har_file_name};

use super::recorded::{File, known, recorded, target};
use super::{
    Action, Effect, EnvironmentId, FileEffect, Job, SocketEntry, View, WindowEffect, Workspace,
    curl,
};

/// Something done in the Logs view, or what a Mock Server reports about what it received.
#[derive(Debug)]
pub enum LogsAction {
    /// There are new Transactions. Sent at most once in a while, however many there are.
    Arrived(EnvironmentId, Vec<SocketEntry>),
    /// The Admin API emptied the list.
    Purged(EnvironmentId),
    Filter(String),
    Select(String),
    Clear,
    /// Whether new requests become Routes.
    Record(bool),
    /// Makes a Route from the selected Transaction.
    CreateRoute,
    CopyAsCurl,
    GoToRoute {
        route: String,
        response: String,
    },
    /// Writes a HAR file.
    Export(Box<HarExport>, PathBuf),
}

/// What a HAR file is to hold, taken when it was asked for.
#[derive(Debug)]
pub struct HarExport {
    /// Oldest first.
    pub transactions: Vec<Arc<Transaction>>,
    /// Where the Mock Server listens, as `http://localhost:3000`.
    pub origin: String,
    pub sensitive: bool,
    /// The WebSocket connections that a HAR cannot hold.
    pub sockets: usize,
    /// One request that was picked, not all that are kept.
    pub one: bool,
    /// All are exported while a filter is set, which may hide some of them.
    pub filtered: bool,
}

impl HarExport {
    /// The name the save dialog offers.
    pub fn file_name(&self) -> String {
        match self.transactions.first() {
            Some(transaction) if self.one => har_file_name(transaction),
            _ => "mockaw-logs.har".to_owned(),
        }
    }
}

/// One line of the list.
#[derive(Clone, Debug)]
pub struct LogRow {
    pub id: String,
    pub entry: Entry,
}

#[derive(Clone, Debug)]
pub enum Entry {
    /// A request and its answer, or a Callback.
    Http(Arc<Transaction>),
    Socket(Arc<SocketEntry>),
}

impl LogRow {
    fn new(transaction: Arc<Transaction>) -> Self {
        Self {
            id: transaction.uuid.to_string(),
            entry: Entry::Http(transaction),
        }
    }

    fn time(&self) -> SystemTime {
        match &self.entry {
            Entry::Http(transaction) => transaction.time,
            Entry::Socket(socket) => socket.time,
        }
    }

    pub fn transaction(&self) -> Option<&Arc<Transaction>> {
        match &self.entry {
            Entry::Http(transaction) => Some(transaction),
            Entry::Socket(_) => None,
        }
    }
}

/// What the last thing done with a Transaction came to.
#[derive(Clone, Debug)]
pub struct Notice {
    pub words: String,
    /// The UUIDs of the Route that was made and its Response.
    pub route: Option<(String, String)>,
}

#[derive(Debug)]
pub struct Logs {
    /// What the Mock Servers of this Environment received. Kept until it is closed.
    pub store: Arc<Transactions>,
    pub filter: String,
    /// What the WebSocket Routes told of, oldest first, at most as many as `store` keeps.
    sockets: VecDeque<LogRow>,
    /// Counts them, for their ids.
    socket_number: u64,
    /// The listed ones, newest first. Empty while the list is not shown.
    pub rows: Vec<LogRow>,
    /// How many there are to list, also those that the filter hides.
    pub kept: usize,
    /// Counts the changes to `rows`.
    pub version: u64,
    /// Kept even after the list drops it, so that it can still be read.
    selected: Option<LogRow>,
    pub recording: bool,
    /// It was switched on with no Mock Server running: it starts one, once the last one has stopped,
    /// and goes off again if that fails.
    pub(super) needs_start: bool,
    /// The newest Transaction that recording has dealt with.
    recorded: Option<Arc<Transaction>>,
    /// Whether each Transaction matches `filter`, as bodies are slow to search.
    // shortcut: a new filter searches every body again; index them if typing lags.
    matches: HashMap<String, bool>,
    pub notice: Option<Notice>,
}

impl Default for Logs {
    fn default() -> Self {
        Self {
            store: Arc::new(Transactions::new(MAX_TRANSACTIONS)),
            filter: String::new(),
            sockets: VecDeque::new(),
            socket_number: 0,
            rows: Vec::new(),
            kept: 0,
            version: 0,
            selected: None,
            recording: false,
            needs_start: false,
            recorded: None,
            matches: HashMap::new(),
            notice: None,
        }
    }
}

/// `time` in the system's time zone, written as `format` says.
pub fn local_time(time: SystemTime, format: &str) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime(format)
                .to_string()
        },
    )
}

/// Everything of a Transaction that the filter looks at, in lower case.
fn searched(transaction: &Transaction) -> String {
    let proxied = if transaction.proxied { "proxied" } else { "" };
    let callback = transaction.callback.as_ref();
    let callback = callback.map_or_else(String::new, |name| format!("callback {name}"));
    let mut text = format!(
        "{} {}?{} {} {} {} {proxied} {callback}",
        transaction.method,
        transaction.path,
        transaction.query,
        transaction.status,
        transaction.status_message(),
        local_time(transaction.time, "%Y-%m-%d %H:%M:%S%.3f"),
    );
    let headers = [&transaction.request_headers, &transaction.response_headers];
    for (name, value) in headers.into_iter().flat_map(Headers::pairs) {
        text.extend(["\n", &name, ": ", &value]);
    }
    let bodies = [&transaction.request_body, &transaction.response_body];
    for body in bodies.into_iter().flatten() {
        text.push('\n');
        text.push_str(&body.text().0);
    }
    text.to_lowercase()
}

/// Whether every word of `filter` is in the row.
fn matches(row: &LogRow, filter: &str) -> bool {
    let text = match &row.entry {
        Entry::Http(transaction) => searched(transaction),
        Entry::Socket(socket) => socket.searched().to_lowercase(),
    };
    filter
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

impl Logs {
    /// Whether there is no request to show or to filter.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.filter.is_empty() && self.selected().is_none()
    }

    /// The selected Transaction, unless the filter hides it.
    pub fn selected(&self) -> Option<&LogRow> {
        let selected = self.selected.as_ref()?;
        let hidden = self.matches.get(&selected.id) == Some(&false);
        (!hidden).then_some(selected)
    }

    /// Names `part` of the selected entry, apart from that of any other.
    pub fn part(&self, part: &str) -> String {
        let id = self.selected().map_or("", |row| row.id.as_str());
        format!("{part} {id}")
    }

    /// Every entry kept, newest first, and no more than the limit of the list.
    fn kept(&self) -> Vec<LogRow> {
        let transactions = self.store.list().into_iter().rev().map(LogRow::new);
        let mut kept: Vec<LogRow> = transactions.collect();
        if !self.sockets.is_empty() {
            kept.extend(self.sockets.iter().rev().cloned());
            kept.sort_by_key(|row| Reverse(row.time()));
            kept.truncate(self.store.limit());
        }
        kept
    }

    /// Lists what is kept now.
    fn refresh(&mut self) {
        let kept = self.kept();
        self.kept = kept.len();
        let filtered = !self.filter.trim().is_empty();
        let mut known = std::mem::take(&mut self.matches);
        self.rows.clear();
        for row in kept {
            if filtered {
                let found = known
                    .remove(&row.id)
                    .unwrap_or_else(|| matches(&row, &self.filter));
                self.matches.insert(row.id.clone(), found);
                if !found {
                    continue;
                }
            }
            self.rows.push(row);
        }
        // One that the list no longer holds is still shown, if it matches.
        if let Some(selected) = self.selected.as_ref().filter(|_| filtered)
            && !self.matches.contains_key(&selected.id)
        {
            let found = matches(selected, &self.filter);
            self.matches.insert(selected.id.clone(), found);
        }
        if self.selected.is_none() {
            self.selected = self.rows.first().cloned();
        }
        self.version += 1;
    }

    /// Takes what WebSocket Routes told of.
    fn receive(&mut self, entries: Vec<SocketEntry>) {
        for entry in entries {
            self.socket_number += 1;
            self.sockets.push_back(LogRow {
                id: format!("ws-{}", self.socket_number),
                entry: Entry::Socket(Arc::new(entry)),
            });
        }
        self.drop_old_sockets();
    }

    fn drop_old_sockets(&mut self) {
        let over = self.sockets.len().saturating_sub(self.store.limit());
        self.sockets.drain(..over);
    }

    /// Keeps at most `limit` of each kind from now on.
    pub(super) fn keep(&mut self, limit: usize) {
        self.store.set_limit(limit);
        self.drop_old_sockets();
    }

    fn hide(&mut self) {
        self.rows = Vec::new();
        self.matches = HashMap::new();
    }

    fn set_filter(&mut self, filter: String) {
        if self.filter != filter {
            self.filter = filter;
            self.matches.clear();
        }
    }

    fn select(&mut self, id: &str) {
        if let Some(row) = self.rows.iter().find(|row| row.id == id) {
            self.selected = Some(row.clone());
            self.notice = None;
        }
    }

    fn forget(&mut self) {
        self.sockets.clear();
        self.selected = None;
        self.recorded = None;
        self.notice = None;
    }

    /// What recording has not dealt with yet.
    fn unrecorded(&mut self) -> Vec<Arc<Transaction>> {
        let mut kept = self.store.list();
        let seen = self.recorded.as_ref().and_then(|last| {
            kept.iter()
                .rposition(|transaction| Arc::ptr_eq(transaction, last))
        });
        self.recorded = kept.last().cloned().or_else(|| self.recorded.take());
        kept.split_off(seen.map_or(0, |seen| seen + 1))
    }
}

impl Workspace {
    /// Lists the Transactions of the Environment whose Logs are shown, and drops the other lists.
    pub(super) fn refresh_logs(&mut self) {
        let shown = self.selected.filter(|_| self.view == View::Logs);
        for entry in &mut self.environments {
            if shown == Some(entry.id) {
                entry.logs.refresh();
            } else {
                entry.logs.hide();
            }
        }
    }

    /// Whether `action` changes anything that is on screen.
    pub fn changes_the_window(&self, action: &Action) -> bool {
        match *action {
            Action::Logs(LogsAction::Arrived(id, _)) => {
                let shown = self.selected == Some(id) && self.view == View::Logs;
                shown || self.environment(id).is_some_and(|e| e.logs.recording)
            }
            Action::ServerProblem(id, ref problem) => self
                .environment(id)
                .is_some_and(|e| e.takes_problem(problem)),
            _ => true,
        }
    }

    pub(super) fn logs(&mut self, action: LogsAction) -> Vec<Effect> {
        let effects = match action {
            LogsAction::Arrived(id, sockets) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.logs.receive(sockets);
                }
                self.record_new(id)
            }
            LogsAction::Purged(id) => {
                if let Some(entry) = self.environment_mut(id) {
                    entry.logs.forget();
                }
                Vec::new()
            }
            LogsAction::Record(on) => return self.set_recording(on),
            LogsAction::CreateRoute => self.create_route(),
            LogsAction::CopyAsCurl => return self.copy_as_curl(),
            LogsAction::Export(export, to) => return self.export_har(export, to),
            LogsAction::GoToRoute { route, response } => {
                self.go_to_route(&route, &response);
                Vec::new()
            }
            LogsAction::Filter(filter) => {
                if let Some(logs) = self.selected_logs() {
                    logs.set_filter(filter);
                }
                Vec::new()
            }
            LogsAction::Select(id) => {
                if let Some(logs) = self.selected_logs() {
                    logs.select(&id);
                }
                Vec::new()
            }
            LogsAction::Clear => {
                self.clear_logs();
                Vec::new()
            }
        };
        self.refresh_logs();
        effects
    }

    /// Every request the selected Environment keeps, also those the filter hides, or the one in
    /// the row `only`.
    pub fn har_export(&self, only: Option<&str>, sensitive: bool) -> Option<HarExport> {
        let environment = self.selected_environment()?;
        let logs = &environment.logs;
        let transactions: Vec<Arc<Transaction>> = match only {
            None => logs.store.list(),
            Some(id) => {
                let mut rows = logs.rows.iter().chain(logs.selected());
                let row = rows.find(|row| row.id == id)?;
                row.transaction().cloned().into_iter().collect()
            }
        };
        // A connection has an entry for each thing that happened on it.
        let sockets = logs.sockets.iter().filter_map(|row| match &row.entry {
            Entry::Socket(socket) => Some(socket.connection.uuid),
            Entry::Http(_) => None,
        });
        let sockets: HashSet<_> = sockets.collect();
        Some(HarExport {
            transactions,
            origin: environment.origin()?,
            sensitive,
            sockets: if only.is_none() { sockets.len() } else { 0 },
            one: only.is_some(),
            filtered: only.is_none() && !logs.filter.trim().is_empty(),
        })
    }

    fn export_har(&mut self, export: Box<HarExport>, to: PathBuf) -> Vec<Effect> {
        if self.refuse_open(&to) {
            return Vec::new();
        }
        vec![FileEffect::Job(Job::ExportHar { export, to }).into()]
    }

    fn selected_logs(&mut self) -> Option<&mut Logs> {
        let id = self.selected?;
        Some(&mut self.environment_mut(id)?.logs)
    }

    fn clear_logs(&mut self) {
        let Some(entry) = self.selected.and_then(|id| self.environment_mut(id)) else {
            return;
        };
        // Who empties the list has seen the failed Callbacks in it.
        entry.problems = entry.problems_not_in_logs().into_iter().cloned().collect();
        entry.logs.store.clear();
        // As in Mockoon, clearing takes the filter with it.
        entry.logs.set_filter(String::new());
        entry.logs.forget();
    }

    /// Recording starts the Mock Server if it is not running, as in Mockoon. One that is stopping
    /// starts again after that.
    fn set_recording(&mut self, on: bool) -> Vec<Effect> {
        let Some(id) = self.selected else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if entry.document().is_none() {
            return Vec::new();
        }
        entry.logs.recording = on;
        entry.logs.needs_start = on && !entry.server.is_up();
        entry.logs.recorded = entry.logs.store.list().pop();
        let name = entry.name();
        let said = if on {
            format!("Recording {name}")
        } else {
            format!("Recording of {name} stopped")
        };
        let start = on && !entry.serving();
        let mut effects = if start {
            self.start(id, false)
        } else {
            Vec::new()
        };
        effects.push(WindowEffect::Announce(said).into());
        effects
    }

    /// Makes Routes for the new requests that none answered yet.
    fn record_new(&mut self, id: EnvironmentId) -> Vec<Effect> {
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        if !entry.logs.recording {
            return Vec::new();
        }
        let new = entry.logs.unrecorded();
        let folder = entry.folder();
        let mut effects = Vec::new();
        let mut added = false;
        let mut refused = Vec::new();
        let Some(document) = entry.document_mut() else {
            return Vec::new();
        };
        let received = new.iter().filter(|t| t.callback.is_none());
        for transaction in received.filter(|t| t.route.is_none()) {
            let environment = &mut document.environment;
            // Checked before the bodies are decompressed.
            let route = target(transaction, environment).and_then(|(method, endpoint)| {
                if known(environment, method, &endpoint) {
                    return Ok(None);
                }
                recorded(transaction, environment).map(Some)
            });
            match route {
                Ok(Some(route)) => {
                    let (_, file) = route.add_to(environment, false);
                    effects.extend(write_file(&folder, file));
                    added = true;
                }
                Ok(None) => {}
                Err(reason) => refused.push(format!(
                    "Not recorded: {} {}: {reason}",
                    transaction.method, transaction.path
                )),
            }
        }
        if added {
            document.refresh();
        }
        for problem in refused {
            entry.add_problem(problem);
        }
        if added {
            effects.extend(self.edited(id));
        }
        effects
    }

    /// A Route that gives the selected Transaction's answer again.
    fn create_route(&mut self) -> Vec<Effect> {
        let Some(id) = self.selected else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let Some(selected) = entry.logs.selected().cloned() else {
            return Vec::new();
        };
        let folder = entry.folder();
        let Some(document) = entry.document_mut() else {
            return Vec::new();
        };
        let Some(transaction) = selected.transaction() else {
            return Vec::new();
        };
        let made = recorded(transaction, &document.environment);
        let (notice, file) = match made {
            Ok(route) => {
                let words = format!("Route {} created", route.title());
                // In front, if another Route answered it, so that the new one does now.
                let first = transaction.route.is_some();
                let (uuids, file) = route.add_to(&mut document.environment, first);
                document.filter.clear();
                document.refresh();
                document.select_route(&uuids.0);
                let notice = Notice {
                    words,
                    route: Some(uuids),
                };
                (notice, file)
            }
            Err(words) => (Notice { words, route: None }, None),
        };
        let added = notice.route.is_some();
        let said = notice.words.clone();
        entry.logs.notice = Some(notice);
        let mut effects: Vec<Effect> = write_file(&folder, file).into_iter().collect();
        if added {
            effects.extend(self.remember());
            effects.extend(self.edited(id));
        }
        effects.push(WindowEffect::Announce(said).into());
        effects
    }

    fn copy_as_curl(&mut self) -> Vec<Effect> {
        let Some(id) = self.selected else {
            return Vec::new();
        };
        let Some(entry) = self.environment_mut(id) else {
            return Vec::new();
        };
        let transaction = entry.logs.selected().and_then(LogRow::transaction);
        let (Some(origin), Some(transaction)) = (entry.origin(), transaction) else {
            return Vec::new();
        };
        match curl::command(transaction, &origin) {
            Ok(command) => {
                let from = entry.logs.part("curl");
                // A reason why the last thing did not work is over. A Route that was made stays.
                entry.logs.notice.take_if(|notice| notice.route.is_none());
                self.copy(from, command)
            }
            Err(words) => {
                let said = WindowEffect::Announce(words.clone()).into();
                entry.logs.notice = Some(Notice { words, route: None });
                vec![said]
            }
        }
    }

    fn go_to_route(&mut self, route: &str, response: &str) {
        let Some(document) = self.selected_mut() else {
            return;
        };
        document.set_filter(String::new());
        document.select_route(route);
        if document.route.as_deref() == Some(route) {
            let known = document
                .selected_route()
                .is_some_and(|r| r.responses.iter().any(|r| r.uuid == response));
            if known {
                document.response = Some(response.to_owned());
            }
            self.view = View::Routes;
        }
    }
}

/// The write of the file a recorded Route answers with.
fn write_file(folder: &std::path::Path, file: Option<File>) -> Option<Effect> {
    file.map(|(name, bytes)| FileEffect::WriteFile(folder.join(name), bytes).into())
}
