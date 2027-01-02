//! Messages that stay until dismissed.

use std::collections::HashSet;

use rune::{El, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, StateColors,
};

use crate::motion;
use crate::state::{
    Action, Disk, DiskAction, Dismiss, EnvironmentId, MAX_PROBLEMS, OpenEnvironment, Problem,
    SaveAction, Told, View,
};
use crate::theme::{Theme, size, space};
use crate::views::environments::failure;
use crate::views::widgets::{Confirm, confirm, lucide};
use crate::views::{library, send};
use crate::{Listing, Place, Window};

/// So many of a longer list leave room for the rest of the panel; all of it is in a dialog.
const SHOWN: usize = 3;

/// `all` without what was said before. The same words say nothing a second time.
pub(super) fn unrepeated(all: &[String]) -> Vec<&String> {
    let mut told = HashSet::new();
    all.iter().filter(|line| told.insert(*line)).collect()
}

/// A band inside the panel that says what is wrong.
struct Notice {
    key: &'static str,
    colors: StateColors,
    words: String,
    /// The message that `words` stands for. With it, `words` are cut to one line.
    full: Option<String>,
    /// What else there is to say, under the words.
    more: Vec<El>,
    actions: Vec<El>,
}

impl Notice {
    fn danger(key: &'static str, words: impl Into<String>, theme: &Theme) -> Self {
        Self {
            key,
            colors: theme.kit.c.danger,
            words: words.into(),
            full: None,
            more: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn warning(key: &'static str, words: impl Into<String>, theme: &Theme) -> Self {
        Self {
            colors: theme.kit.c.warning,
            ..Self::danger(key, words, theme)
        }
    }

    /// One action is beside the words, and so are all of them beside a single line. Else they are
    /// under all that is said.
    fn build(self, dismiss: Option<El>, theme: &Theme) -> El {
        let k = &theme.kit;
        let words = text(self.words)
            .font(k.ty.ui)
            .color(self.colors.fg)
            .selectable(true)
            .w_full();
        let single = self.full.is_some();
        let words = match self.full {
            Some(full) => words.truncate().help(full.clone()).description(full),
            None => words.wrap(),
        };
        let (beside, below) = if single || self.actions.len() == 1 {
            (self.actions, None)
        } else {
            let some = !self.actions.is_empty();
            let below = row()
                .key("actions")
                .pt(space::TIGHT)
                .gap(space::NEAR)
                .flex_wrap()
                .children(self.actions);
            (Vec::new(), some.then_some(below))
        };
        // In the middle of the line that the buttons beside them make higher.
        let high = !beside.is_empty() || dismiss.is_some();
        let above = if high {
            (size::SMALL - k.ty.ui.line_height) / 2.0
        } else {
            0.0
        };
        let line = row()
            .w_full()
            .gap(space::NEAR)
            .items_start()
            .child(col().grow(1.0).min_w(0.0).pt(above).child(words))
            .children(beside)
            .children(dismiss);
        let notice = col()
            .key(self.key)
            .role("note")
            .w_full()
            .padding(space::NEAR)
            .gap(space::TIGHT)
            .radius(k.radius.md)
            .fill(self.colors.bg)
            .child(line)
            .children(self.more)
            .children(below);
        motion::notice(notice)
    }
}

/// What goes on under the words of a notice.
fn about(words: String, theme: &Theme) -> El {
    text(words)
        .font(theme.kit.ty.caption())
        .color(theme.kit.c.text_base)
        .wrap()
        .selectable(true)
        .w_full()
}

fn dismiss(action: impl Fn() -> Action + 'static, theme: &Theme) -> El {
    IconButton::new(&lucide::X)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .help("Dismiss")
        .on_press(send(action))
        .build(&theme.kit)
        .key("close")
}

/// The kit whose buttons are as high as those in a row.
fn small(k: &Kit) -> Kit {
    let mut k = k.clone();
    if let Some(buttons) = &mut k.metrics.button {
        buttons.regular = buttons.small;
    }
    k
}

/// Problems that belong to no Environment.
pub(super) fn messages(window: &Window, theme: &Theme) -> Option<El> {
    let all = unrepeated(&window.workspace.messages);
    (!all.is_empty()).then(|| {
        let shown: Vec<&str> = all.iter().take(SHOWN).map(|line| line.as_str()).collect();
        let button = ("show-messages", "Show all messages");
        let notice = Notice {
            more: and_more(all.len(), Listing::Messages, button, theme)
                .into_iter()
                .collect(),
            ..Notice::danger("messages", shown.join("\n"), theme)
        };
        notice.build(
            Some(dismiss(|| Action::Dismiss(Dismiss::Messages), theme)),
            theme,
        )
    })
}

/// Why the file does not hold the latest edits, and what can be done about it.
fn not_saved(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    if let Some(disk) = &environment.disk {
        return Some(on_disk(window, environment, disk, theme));
    }
    let id = environment.id;
    let Problem::Failed(reason) = environment.save.problem.as_ref()? else {
        // What the file holds instead is being read.
        return None;
    };
    let retry = Button::new("Try saving again")
        .variant(ButtonVariant::Neutral)
        .on_press(send(move || Action::Save(SaveAction::Retry(id))))
        .build(&small(&theme.kit))
        .key("retry-save");
    let words = format!("{reason}. Mockaw keeps them and tries again at the next change.");
    let notice = Notice {
        more: vec![about(words, theme)],
        actions: vec![retry],
        ..Notice::danger("not-saved", "Your changes are not saved.", theme)
    };
    Some(notice.build(None, theme))
}

fn show(listing: Listing, (key, label): (&'static str, &str), theme: &Theme) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window| window.listing = Some(listing))
        .build(&small(&theme.kit))
        .key(key)
}

/// What the Mock Server of `environment` reported and its Logs, if they are shown, do not list.
pub(super) fn problems<'a>(window: &Window, environment: &'a OpenEnvironment) -> Vec<&'a String> {
    if window.place() == Place::Logs {
        environment.problems_not_in_logs()
    } else {
        environment.problems.iter().collect()
    }
}

/// The newest problem of the Mock Server in one line, and the ways to the others.
fn reported(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    let problems = problems(window, environment);
    let (newest, others) = problems.split_last()?;
    let told = Told::problem(newest);
    let more = (!others.is_empty()).then(|| {
        // Older ones may have made room for these.
        let full = problems.len() >= MAX_PROBLEMS;
        let label = format!("Show {}{} more", others.len(), if full { "+" } else { "" });
        show(
            Listing::Problems(environment.id),
            ("show-problems", &label),
            theme,
        )
    });
    let requests = window.place() != Place::Logs && !environment.logs.store.list().is_empty();
    let logs = requests.then(|| {
        Button::new("Show Logs")
            .variant(ButtonVariant::Neutral)
            .on_press(send(|| Action::Show(View::Logs)))
            .build(&small(&theme.kit))
            .key("show-logs")
    });
    let notice = Notice {
        full: Some(told.full),
        actions: more.into_iter().chain(logs).collect(),
        ..Notice::warning("problems", one_line(&told.words), theme)
    };
    let id = environment.id;
    let dismiss = dismiss(move || Action::Dismiss(Dismiss::Problems(id)), theme);
    Some(notice.build(Some(dismiss), theme))
}

/// What is said of an error in a Template can have more lines.
fn one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Opens the settings of the Environment with the cursor where its port is typed.
fn change_port(theme: &Theme) -> El {
    Button::new("Change the port")
        .variant(ButtonVariant::Neutral)
        .on_press(|window: &mut Window, tx: &mut Tx| {
            window.dispatch(Action::Show(View::Settings), tx);
            tx.focus_when_shown("port", true);
        })
        .build(&small(&theme.kit))
        .key("change-port")
}

/// A button that decides what becomes of a file. With `twice`, something is lost, so it asks
/// again.
fn choice(
    window: &Window,
    id: EnvironmentId,
    (key, label, twice): (&str, &str, bool),
    action: fn() -> DiskAction,
    theme: &Theme,
) -> El {
    let press = move || Action::Disk(id, action());
    let k = &small(&theme.kit);
    if twice {
        let button = Confirm {
            key: format!("{key}-{id:?}"),
            label: Some((label, None)),
            name: label,
        };
        confirm(window, button, press, k)
    } else {
        Button::new(label)
            .variant(ButtonVariant::Neutral)
            .on_press(send(press))
            .build(k)
            .key(key)
    }
}

/// The choices when the file holds something else than what was last read or written.
fn on_disk(window: &Window, environment: &OpenEnvironment, disk: &Disk, theme: &Theme) -> El {
    let id = environment.id;
    let unsaved = environment.save.dirty();
    let button = |key, label, action, twice| choice(window, id, (key, label, twice), action, theme);
    let copy = Button::new("Save mine as a copy…")
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            library::choose_copy(window, id, true, tx);
        })
        .build(&small(&theme.kit))
        .key("save-copy");
    let kept = "Mockaw does not write to the file until you choose.";
    let (title, words, mut actions) = match disk {
        Disk::Changed(..) => {
            let theirs = if unsaved {
                let label = "Take theirs, drop my changes";
                button("take-theirs", label, || DiskAction::TakeTheirs, true)
            } else {
                button("take-theirs", "Reload", || DiskAction::TakeTheirs, false)
            };
            let label = "Keep mine, overwrite the file";
            let mine = button("keep-mine", label, || DiskAction::KeepMine, true);
            let title = if unsaved {
                "Another program changed the file, and you have unsaved changes."
            } else {
                "Another program changed the file."
            };
            (title, kept.to_owned(), vec![theirs, mine])
        }
        Disk::Invalid(_, reason) => {
            let label = "Overwrite it with this version";
            let mine = button("keep-mine", label, || DiskAction::KeepMine, true);
            let words =
                format!("You see the last version that could be read. {kept} The error: {reason}.");
            ("The file can no longer be read.", words, vec![mine])
        }
        Disk::Gone => {
            let label = "Write the file again";
            let again = button("keep-mine", label, || DiskAction::KeepMine, false);
            let words = "Mockaw keeps what you see until you close the Environment.".to_owned();
            ("The file was deleted or moved.", words, vec![again])
        }
    };
    if unsaved || !matches!(disk, Disk::Changed(..)) {
        actions.push(copy);
    }
    let notice = Notice {
        more: vec![about(words, theme)],
        actions,
        ..Notice::danger("not-saved", title, theme)
    };
    notice.build(None, theme)
}

/// How many of `count` are not shown, and the button for all of them.
fn and_more(
    count: usize,
    listing: Listing,
    button: (&'static str, &str),
    theme: &Theme,
) -> Option<El> {
    let cut = count.checked_sub(SHOWN).filter(|&cut| cut > 0)?;
    let words = text(format!("and {cut} more"))
        .font(theme.kit.ty.caption())
        .color(theme.kit.c.text_base);
    let line = row().key("more").gap(space::NEAR).items_center();
    Some(line.child(words).child(show(listing, button, theme)))
}

/// The first values that were replaced, one under the other, and the way to the others.
fn repaired(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let repairs = &environment.repairs;
    let shown = repairs.iter().take(SHOWN).map(|told| {
        let full = told.full.clone();
        about(told.words.clone(), theme)
            .help(full.clone())
            .description(full)
    });
    let button = ("show-repairs", "Show all repairs");
    let listing = Listing::Repairs(environment.id);
    let more = and_more(repairs.len(), listing, button, theme);
    shown.chain(more).collect()
}

/// What an import did not take over from its specification.
fn left_out(environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    let (id, all) = (environment.id, &environment.left_out);
    let shown = all.iter().take(SHOWN);
    let shown = shown.map(|words| about(words.clone(), theme));
    let button = ("show-left-out", "Show all that was left out");
    let more = and_more(all.len(), Listing::LeftOut(id), button, theme);
    let words = "The import left out parts of the specification.";
    let notice = Notice {
        more: shown.chain(more).collect(),
        ..Notice::warning("left-out", words, theme)
    };
    let dismiss = dismiss(move || Action::Dismiss(Dismiss::LeftOut(id)), theme);
    (!all.is_empty()).then(|| notice.build(Some(dismiss), theme))
}

pub(super) fn environment(
    window: &Window,
    environment: &OpenEnvironment,
    theme: &Theme,
) -> Vec<El> {
    let id = environment.id;
    let mut notices: Vec<El> = not_saved(window, environment, theme).into_iter().collect();
    if let Some(reason) = failure(environment) {
        // Both of the server's errors about the port begin like this.
        let port = reason.starts_with("Port ");
        let notice = Notice {
            actions: port.then(|| change_port(theme)).into_iter().collect(),
            ..Notice::danger("start-failed", reason, theme)
        };
        notices.push(notice.build(None, theme));
    }
    notices.extend(reported(window, environment, theme));
    if !environment.repairs.is_empty() {
        let words = "Invalid values were replaced on open. The file has not been changed.";
        let notice = Notice {
            more: repaired(environment, theme),
            ..Notice::warning("repairs", words, theme)
        };
        let dismiss = dismiss(move || Action::Dismiss(Dismiss::Repairs(id)), theme);
        notices.push(notice.build(Some(dismiss), theme));
    }
    notices.extend(left_out(environment, theme));
    notices
}
