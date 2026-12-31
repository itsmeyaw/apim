//! Messages that stay until dismissed.

use rune::El;
use rune_kit::Callout;

use crate::state::{Action, OpenEnvironment, Server, Workspace};
use crate::theme::Theme;
use crate::views::send;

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
pub(super) fn messages(workspace: &Workspace, theme: &Theme) -> Option<El> {
    (!workspace.messages.is_empty()).then(|| {
        let callout = Callout::danger().description(lines(&workspace.messages));
        dismissable(callout, "messages", || Action::DismissMessages, theme)
    })
}

pub(super) fn environment(environment: &OpenEnvironment, theme: &Theme) -> Vec<El> {
    let id = environment.id;
    let mut notices = Vec::new();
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
    }
    notices
}
