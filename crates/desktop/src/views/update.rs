//! Updates of the app: the button beside the version, the dialog and its setting.

use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Progress,
    glyphs,
};

use crate::Window;
use crate::state::{Action, Install, Release, Server, Step, Update, UpdateAction};
use crate::theme::{Theme, space};
use crate::update::RELEASES;
use crate::views::preferences::set;
use crate::views::widgets::{explained, lucide};
use crate::views::{section, send};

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
            .variant(ButtonVariant::Contrast)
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
fn copyable(line: String, k: &Kit) -> [El; 2] {
    let shown = text(line.clone())
        .key("update-command")
        .font(k.ty.mono)
        .color(k.c.text_base)
        .selectable(true)
        .wrap()
        .w_full();
    let copy = Button::new("Copy")
        .icon(&glyphs::COPY)
        .variant(ButtonVariant::Neutral)
        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(line.clone()))
        .build(k)
        .key("update-copy");
    [shown, row().child(copy)]
}

fn notes(release: &Release, k: &Kit) -> Option<El> {
    let notes = release.notes.as_ref()?;
    Some(
        col()
            .key("update-notes")
            .w_full()
            .max_h(220.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(words(notes.clone(), k)),
    )
}

/// What a restart takes away, to be agreed to.
fn question(window: &Window, version: &str, k: &Kit) -> Vec<El> {
    let mut lines = vec![words(
        format!("Mockaw {version} is downloaded. Installing it restarts Mockaw."),
        k,
    )];
    let workspace = &window.workspace;
    let running: Vec<String> = workspace
        .environments
        .iter()
        .filter(|e| matches!(e.server, Server::Running { .. }))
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

/// What the dialog says and the buttons under it.
type Content = (Vec<El>, Vec<El>);

fn close(label: &str, k: &Kit) -> El {
    let variant = ButtonVariant::Neutral;
    button(label, "update-close", variant, || UpdateAction::Close, k)
}

fn main_button(label: &str, key: &str, action: fn() -> UpdateAction, k: &Kit) -> El {
    button(label, key, ButtonVariant::Contrast, action, k)
}

fn no_key(k: &Kit) -> Content {
    let why = "This build of Mockaw cannot check for updates. Download new versions from:";
    let mut body = vec![words(why, k)];
    body.extend(copyable(RELEASES.to_owned(), k));
    (body, vec![close("Close", k)])
}

fn available(release: &Release, install: Install, k: &Kit) -> Content {
    let version = &release.version;
    let news = format!("Mockaw {version} is available. This is Mockaw {VERSION}.");
    let mut body = vec![words(news, k)];
    body.extend(notes(release, k));
    if install == Install::Itself {
        body.push(words("Mockaw asks before it restarts.", k));
        let download = || UpdateAction::Download;
        let download = main_button("Download update", "update-download", download, k);
        return (body, vec![close("Later", k), download]);
    }
    let (why, line) = how(install, version);
    body.push(words(why, k));
    body.extend(copyable(line, k));
    (body, vec![close("Close", k)])
}

fn downloading(release: &Release, percent: Option<u8>, k: &Kit) -> Content {
    let label = format!("Downloading Mockaw {}", release.version);
    let share = percent.map(|percent| f32::from(percent) / 100.0);
    // The bar shows its name, so no line says it again.
    let bar = Progress::new(share)
        .label(label)
        .show_value()
        .build(k)
        .key("update-progress");
    let variant = ButtonVariant::Neutral;
    let cancel = || UpdateAction::Cancel;
    let cancel = button("Cancel download", "update-cancel", variant, cancel, k);
    (vec![bar], vec![cancel, close("Hide", k)])
}

fn content(window: &Window, k: &Kit) -> Content {
    let update = &window.workspace.update;
    let Some(install) = update.install else {
        return no_key(k);
    };
    let said = |line: String| vec![words(line, k)];
    match &update.step {
        Step::Idle | Step::Checking => (
            said("Checking for updates…".to_owned()),
            vec![close("Close", k)],
        ),
        Step::Current => (
            said(format!("Mockaw {VERSION} is the latest version.")),
            vec![close("Close", k)],
        ),
        Step::Failed(reason) => {
            let again = || UpdateAction::Ask;
            let again = main_button("Check again", "update-again", again, k);
            (said(reason.clone()), vec![close("Close", k), again])
        }
        Step::Available(release) => available(release, install, k),
        Step::Downloading(release, percent) => downloading(release, *percent, k),
        Step::Ready(release) => {
            let install = || UpdateAction::Install;
            let install = main_button("Install and restart", "update-install", install, k);
            let body = question(window, &release.version, k);
            (body, vec![close("Later", k), install])
        }
        Step::Installing(release) => (
            said(format!("Installing Mockaw {}…", release.version)),
            vec![close("Hide", k)],
        ),
    }
}

pub(super) fn dialog(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    if !window.workspace.update.open {
        return;
    }
    let k = &theme.kit;
    let (body, buttons) = content(window, k);
    let footer = row()
        .w_full()
        .gap(space::NEAR)
        .justify_end()
        .children(buttons);
    Dialog::new("update", "Software Update")
        .width(480.0)
        .fit()
        .body_padded(true)
        .open(true)
        .on_close_tx(press(|| UpdateAction::Close))
        .child(
            col()
                .key("update-body")
                .w_full()
                .gap(space::FIELD)
                .children(body),
        )
        .footer(footer)
        .build(&theme.dialog(), layer);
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
