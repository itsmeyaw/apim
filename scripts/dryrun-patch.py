# TEMPORARY (#28): makes the app drive its own update and log it, for the dry run only.
import pathlib


def sub(path, old, new):
    p = pathlib.Path(path)
    s = p.read_text(encoding="utf-8")
    assert s.count(old) == 1, (path, old)
    p.write_text(s.replace(old, new), encoding="utf-8", newline="\n")


sub("crates/desktop/src/state/update.rs",
    "    pub(super) fn update(&mut self, action: UpdateAction) -> Vec<Effect> {\n",
    """    pub(super) fn update(&mut self, action: UpdateAction) -> Vec<Effect> {
        crate::dryrun(&format!("{action:?}"));
        let checked = matches!(action, UpdateAction::Checked { .. });
        let downloaded = matches!(action, UpdateAction::Downloaded(..));
        let mut effects = self.really_update(action);
        if checked {
            effects.extend(self.really_update(UpdateAction::Download));
        }
        if downloaded {
            effects.extend(self.really_update(UpdateAction::Install));
        }
        effects
    }

    fn really_update(&mut self, action: UpdateAction) -> Vec<Effect> {
""")
sub("crates/desktop/src/lib.rs", "\npub mod state;\n", """
pub mod state;

pub fn dryrun(what: &str) {
    use std::io::Write as _;
    let line = format!("{} {} {what}\\n", env!("CARGO_PKG_VERSION"), std::process::id());
    let log = std::env::home_dir().map(|home| home.join("dryrun.log"));
    if let Some(Ok(mut log)) = log.map(|p| std::fs::OpenOptions::new().create(true).append(true).open(p)) {
        drop(log.write_all(line.as_bytes()));
    }
}
""")
sub("crates/desktop/src/main.rs", "    mockaw_server::raise_open_file_limit();\n",
    """    if option_env!("MOCKAW_BROKEN").is_some() {
        mockaw_desktop::dryrun("broken version started and exits");
        std::process::exit(1);
    }
    mockaw_server::raise_open_file_limit();
""")
sub("crates/desktop/src/update.rs", "const DAY: u64 = 24 * 60 * 60;", "const DAY: u64 = 0;")
# The feed and its files are on this machine.
for tail in ["latest/download/latest.json", "download/"]:
    sub("crates/desktop/src/update.rs",
        f'"https://github.com/itsmeyaw/mockaw/releases/{tail}";',
        '"http://127.0.0.1:8765/latest.json";' if tail.endswith("json") else '"http://127.0.0.1:8765/";')

# A release build of rune-update refuses http, and the feed of the dry run is on this machine.
with open("Cargo.toml", "a", encoding="utf-8", newline="\n") as toml:
    toml.write("\n[profile.release.package.rune-update]\ndebug-assertions = true\n")
