//! Messages that stay until dismissed.

use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, Callout};

use crate::Window;
use crate::state::{Action, OpenEnvironment, Problem, Server};
use crate::theme::Theme;
use crate::views::send;
use crate::views::widgets::{Confirm, confirm};

/// Longer lists are cut, so that the notice leaves room for the rest of the window.
const SHOWN: usize = 4;

fn lines(all: &[String]) -> String {
    let mut shown: Vec<&str> = all.iter().take(SHOWN).map(String::as_str).collect();
    let more = format!("and {} more", all.len().saturating_sub(SHOWN));
    if all.len() > SHOWN {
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
    callout
        .banner()
        .closable()
        .on_close_tx(send(dismiss))
        .build(&theme.kit)
        .key(key)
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
    let k = &theme.kit;
    let id = environment.id;
    let (callout, action) = match environment.save.problem.as_ref()? {
        Problem::Failed(reason) => {
            let callout = Callout::danger()
                .title("The changes are not saved")
                .description(format!(
                    "{reason}. They are kept here, and tried again with the next change."
                ));
            let retry = Button::new("Try saving again")
                .variant(ButtonVariant::Neutral)
                .on_press(send(move || Action::RetrySave(id)))
                .build(k)
                .key("retry-save");
            (callout, retry)
        }
        Problem::Changed => {
            let callout = Callout::danger()
                .title("The file was changed by another program")
                .description(
                    "Nothing more is written to it, so that neither is lost. Overwrite it to keep \
                     what you see here.",
                );
            let button = Confirm {
                key: format!("overwrite-{id:?}"),
                label: Some("Overwrite the file"),
                name: "Overwrite the file",
            };
            let overwrite = confirm(window, button, move || Action::Overwrite(id), k);
            (callout, overwrite)
        }
    };
    let notice = col()
        .key("not-saved")
        .w_full()
        .child(callout.banner().build(k))
        .child(row().w_full().px(16.0).py(6.0).child(action));
    Some(notice)
}

pub(super) fn environment(
    window: &Window,
    environment: &OpenEnvironment,
    theme: &Theme,
) -> Vec<El> {
    let id = environment.id;
    let mut notices: Vec<El> = not_saved(window, environment, theme).into_iter().collect();
    if let Server::Failed(reason) = &environment.server {
        let callout = Callout::danger()
            .title("The Mock Server did not start")
            .description(reason.clone())
            .banner();
        notices.push(callout.build(&theme.kit).key("start-failed"));
    }
    if !environment.problems.is_empty() {
        let callout = Callout::warning()
            .title("The Mock Server reported problems")
            .description(lines(&environment.problems));
        let dismiss = move || Action::DismissProblems(id);
        notices.push(dismissable(callout, "problems", dismiss, theme));
    }
    if !environment.repairs.is_empty() {
        let callout = Callout::warning()
            .title("Invalid values were replaced on open. The file has not been changed.")
            .description(lines(&environment.repairs));
        let dismiss = move || Action::DismissRepairs(id);
        notices.push(dismissable(callout, "repairs", dismiss, theme));
        if environment.repairs.len() > SHOWN {
            let show = Button::new("Show all repairs")
                .variant(ButtonVariant::Neutral)
                .on_press(|window: &mut Window| window.repairs_open = true)
                .build(&theme.kit)
                .key("show-repairs");
            notices.push(row().w_full().px(16.0).py(6.0).child(show));
        }
    }
    notices
}
