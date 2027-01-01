//! Messages that stay until dismissed.

use std::collections::HashSet;

use rune::{El, Tx};
use rune_kit::{Button, ButtonVariant, Callout};

use crate::Window;
use crate::motion;
use crate::state::{Action, Disk, DiskAction, EnvironmentId, OpenEnvironment, Problem, View};
use crate::theme::Theme;
use crate::views::environments::failure;
use crate::views::widgets::{Confirm, confirm, lucide};
use crate::views::{library, send};

/// Longer lists are cut, so that the notice leaves room for the rest of the window.
const SHOWN: usize = 4;

fn lines(all: &[String]) -> String {
    let mut told = HashSet::new();
    // The same words say nothing a second time.
    let mut shown: Vec<&str> = all.iter().map(String::as_str).collect();
    shown.retain(|line| told.insert(*line));
    let cut = shown.len().saturating_sub(SHOWN);
    let more = format!("and {cut} more");
    shown.truncate(SHOWN);
    if cut > 0 {
        shown.push(&more);
    }
    shown.join("\n")
}

fn dismissable(
    callout: Callout,
    key: &str,
    dismiss: impl Fn() -> Action + 'static,
    theme: &Theme,
) -> El {
    let notice = callout
        .banner()
        .closable()
        .on_close_tx(send(dismiss))
        .build(&theme.kit)
        .key(key);
    motion::notice(notice)
}

/// Problems that belong to no Environment.
pub(super) fn messages(window: &Window, theme: &Theme) -> Option<El> {
    let workspace = &window.workspace;
    (!workspace.messages.is_empty()).then(|| {
        let callout = Callout::danger().description(lines(&workspace.messages));
        dismissable(callout, "messages", || Action::DismissMessages, theme)
    })
}

/// Why the file does not hold the latest edits, and what can be done about it.
fn not_saved(window: &Window, environment: &OpenEnvironment, theme: &Theme) -> Option<El> {
    if let Some(disk) = &environment.disk {
        return Some(on_disk(window, environment, disk, theme));
    }
    let k = &theme.kit;
    let id = environment.id;
    let Problem::Failed(reason) = environment.save.problem.as_ref()? else {
        // What the file holds instead is being read.
        return None;
    };
    let callout = Callout::danger()
        .title("Your changes are not saved")
        .description(format!(
            "{reason}. Mockaw keeps them and tries again at the next change."
        ));
    let retry = Button::new("Try saving again")
        .variant(ButtonVariant::Neutral)
        .on_press(send(move || Action::RetrySave(id)))
        .build(k)
        .key("retry-save");
    Some(notice(callout, vec![retry], theme))
}

fn notice(callout: Callout, actions: Vec<El>, theme: &Theme) -> El {
    let callout = actions.into_iter().fold(callout, Callout::action);
    motion::notice(callout.banner().build(&theme.kit).key("not-saved"))
}

fn show_repairs(theme: &Theme) -> El {
    Button::new("Show all repairs")
        .variant(ButtonVariant::Neutral)
        .on_press(|window: &mut Window| window.repairs_open = true)
        .build(&theme.kit)
        .key("show-repairs")
}

/// Opens the settings of the Environment with the cursor where its port is typed.
fn change_port(theme: &Theme) -> El {
    Button::new("Change the port")
        .variant(ButtonVariant::Neutral)
        .on_press(|window: &mut Window, tx: &mut Tx| {
            window.dispatch(Action::Show(View::Settings), tx);
            tx.focus_when_shown("port", true);
        })
        .build(&theme.kit)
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
    if twice {
        let button = Confirm {
            key: format!("{key}-{id:?}"),
            label: Some((label, None)),
            name: label,
        };
        confirm(window, button, press, &theme.kit)
    } else {
        Button::new(label)
            .variant(ButtonVariant::Neutral)
            .on_press(send(press))
            .build(&theme.kit)
            .key(key)
    }
}

/// The choices when the file holds something else than what was last read or written.
fn on_disk(window: &Window, environment: &OpenEnvironment, disk: &Disk, theme: &Theme) -> El {
    let k = &theme.kit;
    let id = environment.id;
    let unsaved = environment.save.dirty();
    let button = |key, label, action, twice| choice(window, id, (key, label, twice), action, theme);
    let copy = Button::new("Save mine as a copy…")
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, tx: &mut Tx| {
            library::choose_copy(window, id, true, tx);
        })
        .build(k)
        .key("save-copy");
    let kept = if unsaved {
        "You have unsaved changes. Mockaw does not write to the file until you choose."
    } else {
        "Mockaw does not write to the file until you choose."
    };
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
            let title = "Another program changed the file";
            (title, kept.to_owned(), vec![theirs, mine])
        }
        Disk::Invalid(_, reason) => {
            let label = "Overwrite it with this version";
            let mine = button("keep-mine", label, || DiskAction::KeepMine, true);
            let words =
                format!("You see the last version that could be read. {kept} The error: {reason}.");
            ("The file can no longer be read", words, vec![mine])
        }
        Disk::Gone => {
            let label = "Write the file again";
            let again = button("keep-mine", label, || DiskAction::KeepMine, false);
            let words = "Mockaw keeps what you see until you close the Environment.".to_owned();
            ("The file was deleted or moved", words, vec![again])
        }
    };
    if unsaved || !matches!(disk, Disk::Changed(..)) {
        actions.push(copy);
    }
    let callout = Callout::danger().title(title).description(words);
    notice(callout, actions, theme)
}

pub(super) fn environment(
    window: &Window,
    environment: &OpenEnvironment,
    theme: &Theme,
) -> Vec<El> {
    let id = environment.id;
    let mut notices: Vec<El> = not_saved(window, environment, theme).into_iter().collect();
    if let Some(reason) = failure(environment) {
        let mut callout = Callout::danger()
            .title("The Mock Server did not start")
            .description(reason.clone())
            .banner();
        // Both of the server's errors about the port begin like this.
        if reason.starts_with("Port ") {
            callout = callout.action(change_port(theme));
        }
        let notice = callout.build(&theme.kit).key("start-failed");
        notices.push(motion::notice(notice));
    }
    if !environment.problems.is_empty() {
        let callout = Callout::warning()
            .icon(&lucide::TRIANGLE_ALERT)
            .title("The Mock Server reported problems")
            .description(lines(&environment.problems));
        let dismiss = move || Action::DismissProblems(id);
        notices.push(dismissable(callout, "problems", dismiss, theme));
    }
    if !environment.repairs.is_empty() {
        let mut callout = Callout::warning()
            .icon(&lucide::TRIANGLE_ALERT)
            .title("Invalid values were replaced on open. The file has not been changed.")
            .description(lines(&environment.repairs));
        if environment.repairs.len() > SHOWN {
            callout = callout.action(show_repairs(theme));
        }
        let dismiss = move || Action::DismissRepairs(id);
        notices.push(dismissable(callout, "repairs", dismiss, theme));
    }
    notices
}
