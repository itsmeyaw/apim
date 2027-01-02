//! `mockaw start`: the flags of Mockoon's `start` command.

use std::fs;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mockaw_core::Environment;
use mockaw_server::{
    AdminApi, MAX_TRANSACTIONS, MockServer, OpenedFile, Options, STOP_LIMIT, Transactions,
};
use tokio::time::{MissedTickBehavior, interval};

use crate::log::{Console, Log};
use crate::{data, openapi, validate};

/// Start one or more mock APIs.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a command line switch of its own"
)]
#[derive(clap::Args)]
#[command(after_help = "Examples:\n  mockaw start --data ~/data.json\n  \
    mockaw start --data ~/data1.json ~/data2.json --port 3000 3001 --hostname 127.0.0.1 \
    192.168.1.1\n  mockaw start --data https://file-server/data.json\n  \
    mockaw start --data ~/data.json --watch\n\nWith the Admin API token, \
    GET /mockoon-admin/logs lists the requests, oldest first, 10 a page (?page=2&limit=100).")]
pub(crate) struct Args {
    /// Path(s) or URL(s) to your Environment File(s) or `OpenAPI` File(s)
    #[arg(short, long, value_name = "FILE", required = true, num_args = 1..)]
    data: Vec<String>,
    /// Override the port(s), in the order of the files; 0 picks a free port, named by the "Server
    /// started on port" log line
    #[arg(short, long, num_args = 1..)]
    port: Vec<u16>,
    /// Override the listening hostname(s), in the order of the files
    #[arg(short = 'l', long, num_args = 1..)]
    hostname: Vec<String>,
    /// Repair a file that seems too old or invalid without asking
    #[arg(short, long)]
    repair: bool,
    /// Do not follow `$ref` references to other files or URLs
    #[arg(long)]
    disable_external_refs: bool,
    /// Only log to stdout
    // The Docker image passes it already, and a script may pass it again.
    #[arg(short = 'X', long, overrides_with = "disable_log_to_file")]
    disable_log_to_file: bool,
    /// Log each request and response in full, with their bodies
    #[arg(short = 't', long)]
    log_transaction: bool,
    /// Turn off the Admin API at `/mockoon-admin`
    #[arg(long)]
    disable_admin_api: bool,
    /// Admin API bearer token(s): one for all files, or one for each. Generated and logged if
    /// not given; also read from `MOCKAW_ADMIN_API_TOKEN`
    #[arg(long, value_name = "TOKEN", num_args = 1.., value_delimiter = ',')]
    admin_api_token: Vec<String>,
    /// Origin(s) whose pages may call the Admin API, `*` for all; also read from
    /// `MOCKAW_ADMIN_API_CORS_ORIGIN`
    #[arg(long, value_name = "ORIGIN", num_args = 1.., value_delimiter = ',')]
    admin_api_cors_origin: Vec<String>,
    /// How many Transactions to keep for the Admin API
    #[arg(long, value_name = "NUMBER", default_value_t = MAX_TRANSACTIONS)]
    max_transaction_logs: usize,
    /// How many Callbacks may lead to one another before they stop; 0 sends none
    #[arg(long, value_name = "NUMBER", default_value_t = Options::default().max_callback_depth)]
    max_callback_depth: u32,
    /// Serve plain HTTP even when an Environment enables TLS
    #[arg(long)]
    disable_tls: bool,
    /// Disable Routes by UUID, or a part of the Route path or Folder name; `*` disables all
    #[arg(short = 'e', long, value_name = "ROUTE", num_args = 1..)]
    disable_routes: Vec<String>,
    /// Wait a random time up to each latency
    #[arg(long)]
    enable_random_latency: bool,
    /// Add Route metadata headers to responses
    #[arg(long)]
    enable_route_metadata_headers: bool,
    /// Largest request body, in bytes or as `10MB`; 0 for no limit
    #[arg(long, value_name = "SIZE", default_value = "100MB", value_parser = byte_size)]
    max_request_body_size: u64,
    /// Templates read only the environment variables whose name starts with this
    #[arg(short = 'x', long, value_name = "PREFIX", default_value_t = Options::default().env_vars_prefix)]
    env_vars_prefix: String,
    /// What the `baseUrl` Helper gives instead of the server's address, in the order of the files
    #[arg(long, value_name = "URL", num_args = 1..)]
    public_base_url: Vec<String>,
    /// Locale of the fake data, as Mockoon names them. Only `en` is available; the others give
    /// English and a warning
    #[arg(short = 'c', long, value_name = "LOCALE", value_parser = locale,
          default_value_t = Options::default().faker_locale)]
    faker_locale: String,
    /// Number that makes random values, and the RANDOM response mode, repeat after every start
    #[arg(
        short = 's',
        long,
        value_name = "NUMBER",
        allow_negative_numbers = true
    )]
    faker_seed: Option<i64>,
    /// Restart a server when its local file changes
    #[arg(short, long)]
    watch: bool,
    /// Override the Environment's Proxy Mode setting
    #[arg(long, value_enum)]
    proxy: Option<Switch>,
    /// Check the certificate of an HTTPS proxy host
    #[arg(long)]
    proxy_verify_tls: bool,
    /// How often to look for changes, in milliseconds
    #[arg(long, value_name = "MS", default_value_t = 2000,
          value_parser = clap::value_parser!(u64).range(1..))]
    polling_interval: u64,
    /// Bearer token for data URLs; also read from `MOCKAW_TOKEN`
    #[arg(short = 'k', long)]
    token: Option<String>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Switch {
    Enabled,
    Disabled,
}

/// The locales Mockoon accepts.
const LOCALES: &str = "af_ZA ar az cs_CZ da de de_AT de_CH dv el en en_AU en_AU_ocker en_BORK \
    en_CA en_GB en_GH en_IE en_IN en_NG en_US en_ZA eo es es_MX fa fi fr fr_BE fr_CA fr_CH fr_LU \
    he hr hu hy id_ID it ja ka_GE ko lv mk nb_NO ne nl nl_BE pl pt_BR pt_PT ro ro_MD ru sk \
    sr_RS_latin sv tr uk ur vi yo_NG zh_CN zh_TW zu_ZA";

fn locale(text: &str) -> Result<String, String> {
    if LOCALES.split_whitespace().any(|locale| locale == text) {
        return Ok(text.to_owned());
    }
    Err("Invalid Faker.js locale. See documentation for supported locales".to_owned())
}

/// Mockoon's byte sizes: `1024`, `100MB`, `1.5 kb`.
fn byte_size(text: &str) -> Result<u64, String> {
    let invalid = || format!("`{text}` is not a size such as 1024, 100MB or 1.5kb");
    let lower = text.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Ok(0);
    }
    if let Ok(bytes) = lower.parse() {
        return Ok(bytes);
    }
    let digits = lower.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (number, unit) = lower.split_at(digits.ok_or_else(invalid)?);
    let power = ["b", "kb", "mb", "gb", "tb"]
        .iter()
        .position(|&known| known == unit.trim_start())
        .and_then(|power| i32::try_from(power).ok())
        .ok_or_else(invalid)?;
    if !number.starts_with(|c: char| c.is_ascii_digit()) || number.ends_with('.') {
        return Err(invalid());
    }
    let number: f64 = number
        .parse()
        .map_err(|error| format!("{}: {error}", invalid()))?;
    // Saturates, and a fraction of a byte is cut off.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`as` saturates and the number is not negative"
    )]
    let bytes = (number * 1024_f64.powi(power)) as u64;
    Ok(bytes)
}

/// The values of a flag, or else of the first of these environment variables that is set, which
/// hold them separated by commas.
fn list(flag: &[String], variables: [&str; 2]) -> Vec<String> {
    let from_environment = || {
        let value = variables
            .into_iter()
            .find_map(|name| std::env::var(name).ok());
        value.map_or_else(Vec::new, |value| {
            value.split(',').map(str::to_owned).collect()
        })
    };
    let values = if flag.is_empty() {
        from_environment()
    } else {
        flag.to_vec()
    };
    let values = values.iter().map(|value| value.trim().to_owned());
    values.filter(|value| !value.is_empty()).collect()
}

/// The time and size of a file, to see that it changed.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(file: &str) -> Stamp {
    let metadata = fs::metadata(file).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Mockoon asks before repairing a file that has no version.
fn confirm(json: &str) -> bool {
    let name = serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|file| Some(format!("\"{}\"", file.get("name")?.as_str()?)));
    let name = name.unwrap_or_else(|| "This environment".to_owned());
    let mut out = io::stdout().lock();
    let asked = write!(
        out,
        "? {name} does not seem to be a valid Mockoon environment or is too old. \
         Let mockaw attempt to repair it? (y/n) "
    )
    .and_then(|()| out.flush());
    let mut answer = String::new();
    asked.is_ok()
        && io::stdin().read_line(&mut answer).is_ok()
        && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// What a server keeps when it is started again.
struct Kept {
    /// The one given, or else the one generated at the first start.
    admin_token: Option<String>,
    transactions: Arc<Transactions>,
}

/// One of the files being served.
struct Served {
    index: usize,
    stamp: Stamp,
    log: Arc<Log>,
    /// What is served: the last content of the file that could be.
    environment: Environment,
    kept: Kept,
    /// `None` if a change took the server down and it could not be started again.
    server: Option<MockServer>,
}

impl Args {
    /// The Admin API tokens: none, one for all files or one for each.
    fn admin_tokens(&self) -> Result<Vec<String>, String> {
        let names = ["MOCKAW_ADMIN_API_TOKEN", "MOCKOON_ADMIN_API_TOKEN"];
        let tokens = list(&self.admin_api_token, names);
        let files = self.data.len();
        if tokens.len() > 1 && tokens.len() != files {
            return Err(format!(
                "The number of provided API tokens ({}) must be 1 or match the number of \
                 environments ({files}).",
                tokens.len()
            ));
        }
        Ok(tokens)
    }

    fn admin_api(&self, index: usize) -> Result<Option<AdminApi>, String> {
        let tokens = self.admin_tokens()?;
        let names = [
            "MOCKAW_ADMIN_API_CORS_ORIGIN",
            "MOCKOON_ADMIN_API_CORS_ORIGIN",
        ];
        Ok((!self.disable_admin_api).then(|| AdminApi {
            token: tokens.get(index).or_else(|| tokens.first()).cloned(),
            cors_origins: list(&self.admin_api_cors_origin, names),
        }))
    }

    fn token(&self) -> Option<String> {
        let from_environment = || {
            ["MOCKAW_TOKEN", "MOCKOON_PRO_TOKEN"]
                .into_iter()
                .find_map(|name| std::env::var(name).ok())
        };
        let token = self.token.clone().or_else(from_environment)?;
        let token = token.trim();
        (!token.is_empty()).then(|| token.to_owned())
    }

    /// The Environment of the file at `index`, with the file's text if it is an Environment File.
    async fn load(
        &self,
        index: usize,
        may_ask: bool,
    ) -> Result<(Environment, Option<String>), String> {
        let repair = |json: &str| {
            if self.repair || !may_ask {
                return Ok(self.repair);
            }
            // Nobody may be there to answer, and an open pipe would be waited on for ever.
            if !io::stdin().is_terminal() {
                return Err(format!(
                    "{} does not seem to be a valid Mockoon environment or is too old. \
                     Add --repair to let mockaw attempt to repair it.",
                    self.data[index]
                ));
            }
            Ok(confirm(json))
        };
        let OpenedFile {
            mut environment,
            specification,
            text,
            ..
        } = openapi::load(
            &self.data[index],
            self.token().as_deref(),
            !self.disable_external_refs,
            repair,
        )
        .await?;
        if let Some(&port) = self.port.get(index) {
            environment.port = port;
        }
        if let Some(hostname) = self.hostname.get(index) {
            environment.hostname.clone_from(hostname);
        }
        if let Some(proxy) = self.proxy {
            environment.proxy_mode = matches!(proxy, Switch::Enabled);
        }
        Ok((environment, (!specification).then_some(text)))
    }

    /// `stamp` is that of the file before `environment` was read from it.
    async fn serve(
        &self,
        index: usize,
        environment: Environment,
        stamp: Stamp,
    ) -> Result<Served, String> {
        let log = Arc::new(Log::new(
            &environment,
            !self.disable_log_to_file,
            self.log_transaction,
            Console::Stdout,
        ));
        let mut kept = Kept {
            admin_token: None,
            transactions: Arc::new(Transactions::new(self.max_transaction_logs)),
        };
        let server = self.start(index, environment.clone(), &log, &kept).await?;
        kept.admin_token = server.admin_token().map(str::to_owned);
        Ok(Served {
            index,
            stamp,
            log,
            environment,
            kept,
            server: Some(server),
        })
    }

    /// Starts a server for the file at `index`. A failure is logged too.
    async fn start(
        &self,
        index: usize,
        environment: Environment,
        log: &Arc<Log>,
        kept: &Kept,
    ) -> Result<MockServer, String> {
        let file = &self.data[index];
        let mut admin_api = self.admin_api(index)?;
        if let Some(admin) = &mut admin_api {
            admin.token = admin.token.take().or_else(|| kept.admin_token.clone());
        }
        let folder = (!data::is_url(file))
            .then(|| Path::new(file).parent())
            .flatten()
            .filter(|folder| !folder.as_os_str().is_empty());
        let options = Options {
            folder: folder.map_or_else(|| PathBuf::from("."), Path::to_path_buf),
            disabled_routes: self.disable_routes.clone(),
            random_latency: self.enable_random_latency,
            route_metadata_headers: self.enable_route_metadata_headers,
            max_request_body_size: self.max_request_body_size,
            admin_api,
            disable_tls: self.disable_tls,
            proxy_verify_tls: self.proxy_verify_tls,
            env_vars_prefix: self.env_vars_prefix.clone(),
            public_base_url: self.public_base_url.get(index).cloned(),
            faker_seed: self.faker_seed.map(i64::cast_unsigned),
            faker_locale: self.faker_locale.clone(),
            max_callback_depth: self.max_callback_depth,
            ..Options::default()
        };
        let events = Arc::clone(log);
        let report = move |event| events.event(event);
        let transactions = Arc::clone(&kept.transactions);
        let server = MockServer::start_with(environment, options, report, transactions);
        let server = server.await.map_err(|error| {
            log.error(&error.to_string());
            error.to_string()
        })?;
        self.started(&server, log)?;
        Ok(server)
    }

    /// Mockoon's lines for a server that has started.
    fn started(&self, server: &MockServer, log: &Log) -> Result<(), String> {
        log.info(&format!(
            "Server started on port {}",
            server.address().port()
        ));
        let generated = self.admin_tokens()?.is_empty();
        if let Some(token) = server.admin_token().filter(|_| generated) {
            log.warn(&format!("Admin API token (auto-generated): {token}"));
        }
        Ok(())
    }

    /// Serves the file again if it changed. A file that cannot be read or served leaves what is
    /// served as it is.
    async fn reload(&self, mut served: Served) -> Served {
        let changed = stamp(&self.data[served.index]);
        if changed.is_none() || changed == served.stamp {
            return served;
        }
        served.stamp = changed;
        match self.load(served.index, false).await {
            Ok((environment, _)) => self.replace(&mut served, environment).await,
            Err(message) => served.log.error(&message),
        }
        served
    }

    /// Restarts with `environment`, or with the one before if that fails: nobody may be looking at
    /// the log, and the clients still need answers. The desktop app stays down instead, as
    /// Mockoon's does: its window says why, and would otherwise show an Environment that is not
    /// the one being served.
    async fn replace(&self, served: &mut Served, environment: Environment) {
        if let Some(server) = served.server.take() {
            served.log.info("Server stopped");
            server.stop(STOP_LIMIT).await;
        }
        let (index, log, kept) = (served.index, &served.log, &served.kept);
        if let Ok(server) = self.start(index, environment.clone(), log, kept).await {
            served.environment = environment;
            served.server = Some(server);
        } else {
            // That failure is logged, and so is one of starting what was served before.
            let before = served.environment.clone();
            served.server = self.start(index, before, log, kept).await.ok();
        }
    }
}

/// Resolves when the user or the system asks the process to end. Listening starts now.
#[cfg(unix)]
pub(crate) fn stop_requested() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

#[cfg(not(unix))]
pub(crate) fn stop_requested() -> io::Result<impl Future<Output = ()>> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        interrupt.recv().await;
    })
}

pub(crate) async fn run(args: &Args) -> Result<(), String> {
    // A wrong number of tokens is told before anything is loaded.
    args.admin_tokens()?;
    let mut environments = Vec::with_capacity(args.data.len());
    let mut written = Vec::new();
    for index in 0..args.data.len() {
        // Before the file is read, so that an edit from then on is seen as a change.
        let stamp = stamp(&args.data[index]);
        let (environment, text) = args.load(index, true).await?;
        environments.push((environment, stamp));
        written.extend(text.map(|text| (args.data[index].clone(), text)));
    }
    // Only now, so that Ctrl+C still ends a question or a download above.
    let stopped = stop_requested().map_err(|error| format!("cannot handle signals: {error}"))?;
    let mut stopped = std::pin::pin!(stopped);
    let mut servers = Vec::with_capacity(environments.len());
    for (index, (environment, stamp)) in environments.into_iter().enumerate() {
        servers.push(args.serve(index, environment, stamp).await?);
    }
    validate::warn_of_problems(written);
    let mut poll = interval(Duration::from_millis(args.polling_interval));
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = &mut stopped => break,
            _ = poll.tick(), if args.watch => {
                let mut reloaded = Vec::with_capacity(servers.len());
                for served in servers {
                    let watched = !data::is_url(&args.data[served.index]);
                    reloaded.push(if watched { args.reload(served).await } else { served });
                }
                servers = reloaded;
            }
        }
    }
    for served in servers {
        if let Some(server) = served.server {
            server.stop(STOP_LIMIT).await;
            served.log.info("Server stopped");
        }
    }
    Ok(())
}
