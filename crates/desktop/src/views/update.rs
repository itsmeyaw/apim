//! Updates of the app: the button beside the version, the dialog and its setting.

use rune::{El, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Progress,
};

use crate::Window;
use crate::state::{Action, Install, Release, Step, Update, UpdateAction};
use crate::theme::{Theme, space};
use crate::update::RELEASES;
use crate::views::preferences::set;
use crate::views::widgets::{self, NARROW, copy_line, explained, lucide};
use crate::views::{hint, scrolling_within, section, send};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn press(action: fn() -> UpdateAction) -> impl Fn(&mut Window, &mut Tx) + 'static {
    send(move || Action::AppUpdate(action()))
}

fn button(
    label: &str,
    key: &str,
    variant: ButtonVariant,
    action: fn() -> UpdateAction,
    k: &Kit,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press(press(action))
        .build(k)
        .key(key)
}

/// The button beside the version that opens the dialog while an update waits, after what is to be
/// said of it in words.
pub(super) fn waiting(update: &Update, theme: &Theme) -> Vec<El> {
    let Some(said) = update.said() else {
        return Vec::new();
    };
    let k = &theme.kit;
    let show = press(|| UpdateAction::Show);
    // The line has 3 points above and below the button. They can be pressed too, and hold the ring.
    let ring = k.c.border_focus;
    let reach = |button: El| {
        let button = button.key("update-show").hit_slop(3.0);
        button.focus_ring(2.0, 1.0, ring)
    };
    if matches!(update.step, Step::Ready(_)) {
        let restart = Button::new("Restart to update")
            .icon(&lucide::ROTATE_CW)
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .help(said)
            .on_press(show)
            .build(k);
        return vec![reach(restart)];
    }
    let progress = match &update.step {
        Step::Downloading(_, Some(percent)) => Some(format!("{percent}%")),
        Step::Downloading(_, None) => Some("Downloading…".to_owned()),
        Step::Installing(_) => Some("Installing…".to_owned()),
        _ => None,
    };
    let button = IconButton::new(&lucide::DOWNLOAD)
        .variant(IconButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .help(said)
        .on_press(show)
        .build(k);
    let progress = progress.map(|words| {
        text(words)
            .key("update-share")
            .font(k.ty.small)
            .color(k.c.text_muted)
    });
    progress.into_iter().chain([reach(button)]).collect()
}

/// Who updates a copy that the app must not replace, and the command or address for that.
fn how(install: Install, version: &str) -> (String, String) {
    match install {
        Install::Homebrew => (
            "Mockaw was installed with Homebrew. To update it, quit Mockaw and run:".to_owned(),
            "brew upgrade --cask mockaw".to_owned(),
        ),
        Install::Scoop => (
            "Mockaw was installed with Scoop. To update it, quit Mockaw and run:".to_owned(),
            "scoop update mockaw".to_owned(),
        ),
        Install::Deb => (
            format!(
                "Mockaw was installed from a .deb package. Download the new one from {RELEASES}, \
                 then run this in its folder:"
            ),
            format!("sudo apt install ./mockaw-desktop_{version}_amd64.deb"),
        ),
        Install::Unwritable => (
            "Mockaw cannot update itself in this folder. Move it to one you can write to, such as \
             Applications, and open it from there. Or download the new version from:"
                .to_owned(),
            RELEASES.to_owned(),
        ),
        Install::Manual | Install::Itself => (
            "Download the new version and replace this one:".to_owned(),
            RELEASES.to_owned(),
        ),
    }
}

fn words(words: impl Into<String>, k: &Kit) -> El {
    text(words.into())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .wrap()
        .selectable(true)
        .w_full()
}

/// A line to select or copy.
fn copyable(window: &Window, line: String, k: &Kit) -> [El; 2] {
    let shown = text(line.clone())
        .key("update-command")
        .font(k.ty.mono)
        .color(k.c.text_base)
        .selectable(true)
        .wrap()
        .w_full();
    let copy = copy_line(window, "Copy", line, k).key("update-copy");
    [shown, row().child(copy)]
}

/// `notes` with a dot before what Markdown lists.
fn listed(notes: &str) -> String {
    let lines = notes.lines().map(|line| {
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        item.map_or_else(|| line.to_owned(), |item| format!("•  {item}"))
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn notes(release: &Release, k: &Kit) -> Option<El> {
    let notes = release.notes.as_ref()?;
    Some(scrolling_within(
        col()
            .key("update-notes")
            .max_h(220.0)
            .child(words(listed(notes), k)),
        k,
    ))
}

/// What a restart takes away, to be agreed to.
fn question(window: &Window, k: &Kit) -> Vec<El> {
    let mut lines = Vec::new();
    let workspace = &window.workspace;
    let running: Vec<String> = workspace
        .environments
        .iter()
        .filter(|e| e.server.is_up())
        .map(crate::state::OpenEnvironment::name)
        .collect();
    if !running.is_empty() {
        let names = running.join(", ");
        lines.push(words(format!("These Mock Servers will stop: {names}."), k));
    }
    if workspace.unsaved().next().is_some() {
        lines.push(words("Your unsaved changes are saved first.", k));
    }
    lines
}

/// What the dialog says under its title, what else it shows, and the buttons under that.
type Content = (String, Vec<El>, Vec<El>);

fn close(label: &str, k: &Kit) -> El {
    let variant = ButtonVariant::Neutral;
    button(label, "update-close", variant, || UpdateAction::Close, k).autofocus()
}

fn main_button(label: &str, key: &str, action: fn() -> UpdateAction, k: &Kit) -> El {
    button(label, key, ButtonVariant::Submit, action, k)
}

fn no_key(window: &Window, k: &Kit) -> Content {
    let why = "This build of Mockaw cannot check for updates. Download new versions from:";
    let body = copyable(window, RELEASES.to_owned(), k);
    (why.to_owned(), body.into(), vec![close("Close", k)])
}

fn available(window: &Window, release: &Release, install: Install, theme: &Theme) -> Content {
    let k = &theme.kit;
    let version = &release.version;
    let news = format!("Mockaw {version} is available. This is Mockaw {VERSION}.");
    let mut body: Vec<El> = notes(release, k).into_iter().collect();
    if install == Install::Itself {
        body.push(hint("Mockaw asks before it restarts.", theme));
        let download = || UpdateAction::Download;
        let download = main_button("Download update", "update-download", download, k);
        return (news, body, vec![close("Later", k), download]);
    }
    let (why, line) = how(install, version);
    body.push(words(why, k));
    body.extend(copyable(window, line, k));
    (news, body, vec![close("Close", k)])
}

fn downloading(release: &Release, percent: Option<u8>, k: &Kit) -> Content {
    let label = format!("Downloading Mockaw {}", release.version);
    let share = percent.map(|percent| f32::from(percent) / 100.0);
    // The bar shows its name, so no line says it again.
    let said = String::new();
    let bar = Progress::new(share)
        .label(label)
        .show_value()
        .build(k)
        .key("update-progress");
    let variant = ButtonVariant::Neutral;
    let cancel = || UpdateAction::Cancel;
    let cancel = button("Cancel download", "update-cancel", variant, cancel, k);
    (said, vec![bar], vec![cancel, close("Hide", k)])
}

fn content(window: &Window, theme: &Theme) -> Content {
    let k = &theme.kit;
    let update = &window.workspace.update;
    let Some(install) = update.install else {
        return no_key(window, k);
    };
    let only = |said: String, label| (said, Vec::new(), vec![close(label, k)]);
    match &update.step {
        Step::Idle | Step::Checking => only("Checking for updates…".to_owned(), "Close"),
        Step::Current => only(format!("Mockaw {VERSION} is the latest version."), "Close"),
        Step::Failed(reason) => {
            let again = || UpdateAction::Ask;
            let again = main_button("Check again", "update-again", again, k);
            (reason.clone(), Vec::new(), vec![close("Close", k), again])
        }
        Step::Available(release) => available(window, release, install, theme),
        Step::Downloading(release, percent) => downloading(release, *percent, k),
        Step::Ready(release) => {
            let install = || UpdateAction::Install;
            let install = main_button("Install and restart", "update-install", install, k);
            let version = &release.version;
            let said = format!("Mockaw {version} is downloaded. Installing it restarts Mockaw.");
            (said, question(window, k), vec![close("Later", k), install])
        }
        Step::Installing(release) => {
            only(format!("Installing Mockaw {}…", release.version), "Hide")
        }
    }
}

pub(super) fn dialog(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    if !window.workspace.update.open {
        return;
    }
    let (said, body, buttons) = content(window, theme);
    let footer = row()
        .w_full()
        .gap(space::NEAR)
        .justify_end()
        .children(buttons);
    let update = Dialog::new("update", "Software Update")
        .width(NARROW)
        .body_padded(!body.is_empty())
        .open(true)
        .on_close_tx(press(|| UpdateAction::Close))
        .child(
            col()
                .key("update-body")
                .w_full()
                .gap(space::APART)
                .children(body),
        )
        .footer(footer);
    let update = if said.is_empty() {
        update
    } else {
        update.description(said)
    };
    widgets::dialog(update, theme, layer);
}

pub(super) fn setting(window: &Window, theme: &Theme) -> El {
    let settings = &window.workspace.settings;
    if window.workspace.update.install.is_none() {
        let about = "This build of Mockaw cannot check for updates.";
        return section("Updates", Some(about), Vec::new(), theme);
    }
    let words = (
        "Check for updates automatically",
        "Mockaw asks GitHub for the latest release when it starts and once a day. It sends nothing \
         about you or your work.",
    );
    let check = explained(
        words,
        "check-updates",
        settings.check_for_updates,
        set(settings, |s, on| s.check_for_updates = on),
        theme,
    );
    section("Updates", None, vec![check], theme)
}
