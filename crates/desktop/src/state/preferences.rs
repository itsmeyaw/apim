//! The user's settings for the app, and what follows from changing them.

use std::path::PathBuf;

use mockaw_server::{AdminApi, MAX_TRANSACTIONS, Options};

use super::{Effect, Workspace};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

/// What happens when another program changes an open Environment File.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchMode {
    /// Takes the new content when there are no unsaved edits, else asks.
    #[default]
    Auto,
    Ask,
    /// Files are not watched: a change is noticed when the app next saves.
    Off,
}

impl WatchMode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Ask, Self::Off];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ask => "ask",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is its own switch in the settings dialog"
)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub watch: WatchMode,
    /// Where copies, the example and new Environments go. `None` is the app's own folder.
    pub storage_folder: Option<PathBuf>,
    pub faker_seed: Option<u64>,
    /// How many Transactions each Mock Server keeps.
    pub max_transactions: usize,
    /// Templates read only the environment variables whose name starts with this.
    pub env_vars_prefix: String,
    /// Off by default: it lets anyone with the token read variables and change what is served.
    pub admin_api: bool,
    /// Off by default, as in Mockoon, so that targets with self-signed certificates work.
    pub proxy_verify_tls: bool,
    pub random_latency: bool,
    /// Looks for a new version at the start and once a day. The request says nothing of the user.
    pub check_for_updates: bool,
    /// Whether the first start has looked for Mockoon's Environments.
    pub mockoon_offered: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            watch: WatchMode::default(),
            storage_folder: None,
            faker_seed: None,
            max_transactions: MAX_TRANSACTIONS,
            env_vars_prefix: "MOCKOON_".to_owned(),
            admin_api: false,
            proxy_verify_tls: false,
            random_latency: false,
            check_for_updates: true,
            mockoon_offered: false,
        }
    }
}

impl Settings {
    /// The parts a Mock Server reads when it starts.
    fn served(&self) -> (Option<u64>, &str, [bool; 3]) {
        (
            self.faker_seed,
            &self.env_vars_prefix,
            [self.admin_api, self.proxy_verify_tls, self.random_latency],
        )
    }
}

impl Workspace {
    /// The state at the start of the app.
    pub fn configured(
        settings: Settings,
        app_folder: Option<PathBuf>,
        admin_token: Option<String>,
        problem: Option<String>,
    ) -> Self {
        Self {
            settings,
            app_folder,
            admin_token,
            messages: problem.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Where new Environment Files go unless the user picks another place.
    pub fn storage_folder(&self) -> Option<PathBuf> {
        let own = || Some(self.app_folder.as_ref()?.join("environments"));
        self.settings.storage_folder.clone().or_else(own)
    }

    /// The options of a Mock Server for an Environment File in `folder`.
    pub(super) fn server_options(&self, folder: PathBuf, disabled_routes: Vec<String>) -> Options {
        let settings = &self.settings;
        let admin_api = settings.admin_api.then(|| AdminApi {
            token: self.admin_token.clone(),
            ..AdminApi::default()
        });
        Options {
            folder,
            disabled_routes,
            random_latency: settings.random_latency,
            admin_api,
            max_transactions: settings.max_transactions,
            proxy_verify_tls: settings.proxy_verify_tls,
            env_vars_prefix: settings.env_vars_prefix.clone(),
            faker_seed: settings.faker_seed,
            ..Options::default()
        }
    }

    pub(super) fn prefer(&mut self, settings: Settings) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.settings, settings);
        let new = &self.settings;
        if old == *new {
            return Vec::new();
        }
        let mut effects = vec![Effect::SaveSettings(Box::new(new.clone()))];
        if old.theme != new.theme {
            effects.push(Effect::Theme(new.theme));
        }
        if (old.watch == WatchMode::Off) != (new.watch == WatchMode::Off) {
            effects.push(Effect::Watching(new.watch != WatchMode::Off));
        }
        if new.check_for_updates && !old.check_for_updates {
            effects.extend(self.check_automatically());
        }
        let new = &self.settings;
        if old.served() != new.served() {
            for entry in &mut self.environments {
                entry.needs_restart |= entry.serving();
            }
        }
        // At once: a running Mock Server shares the list that is cut.
        let limit = new.max_transactions;
        if old.max_transactions != limit {
            for entry in &mut self.environments {
                entry.logs.keep(limit);
            }
            self.refresh_logs();
        }
        effects
    }
}
