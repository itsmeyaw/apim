//! The application state: actions in, state and effects out. No window.

use std::path::PathBuf;

use mockaw_core::Environment;
use mockaw_desktop::state::{
    Action, Edit, Effect, EnvironmentId, Install, MAX_PROBLEMS, Release, Remembered, Server, Step,
    UpdateAction, UpdateEffect, Workspace,
};

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn remembered(paths: Vec<PathBuf>) -> Remembered {
    Remembered {
        paths,
        ..Remembered::default()
    }
}

fn saved(effects: &[Effect]) -> Option<&Vec<PathBuf>> {
    effects.iter().find_map(|e| match e {
        Effect::SaveList(remembered) => Some(&remembered.paths),
        _ => None,
    })
}

/// A workspace whose list has been read and held `listed`, with every file loaded.
fn workspace(listed: &[&str]) -> Workspace {
    let mut workspace = Workspace::default();
    workspace.apply(Action::Launch(Vec::new()));
    let effects = workspace.apply(Action::ListRead {
        remembered: remembered(paths(listed)),
        problem: None,
        writable: true,
    });
    for effect in effects {
        if let Effect::Load(id, _) = effect {
            load(&mut workspace, id);
        }
    }
    workspace
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn load(workspace: &mut Workspace, id: EnvironmentId) {
    let json = r#"{"lastMigration":33,"name":"Shop","port":3000}"#;
    let opened = Environment::parse(json).expect("an Environment");
    workspace.apply(Action::Loaded(id, Ok(Box::new(opened))));
}

fn open_paths(workspace: &Workspace) -> Vec<PathBuf> {
    workspace
        .environments
        .iter()
        .map(|e| e.path.clone())
        .collect()
}

#[test]
fn files_asked_for_at_launch_come_after_the_remembered_ones_and_are_selected() {
    let mut workspace = Workspace::default();
    let effects = workspace.apply(Action::Launch(paths(&["/b", "/a"])));
    assert!(matches!(effects[..], [Effect::ReadList]));

    let effects = workspace.apply(Action::ListRead {
        remembered: remembered(paths(&["/a"])),
        problem: None,
        writable: true,
    });

    assert_eq!(open_paths(&workspace), paths(&["/a", "/b"]));
    assert_eq!(saved(&effects), Some(&paths(&["/a", "/b"])));
    // `/b` was named first.
    let selected = workspace.selected_environment().expect("a selection");
    assert_eq!(selected.path, PathBuf::from("/b"));
}

#[test]
fn nothing_is_saved_before_the_list_is_read_or_when_it_must_not_be() {
    let mut workspace = Workspace::default();
    workspace.apply(Action::Launch(Vec::new()));
    let effects = workspace.apply(Action::Open(paths(&["/b"])));
    assert_eq!(saved(&effects), None);
    let effects = workspace.apply(Action::ListRead {
        remembered: remembered(paths(&["/a"])),
        problem: None,
        writable: true,
    });
    assert_eq!(saved(&effects), Some(&paths(&["/a", "/b"])));

    let mut workspace = Workspace::default();
    workspace.apply(Action::ListRead {
        remembered: remembered(Vec::new()),
        problem: Some("unreadable".to_owned()),
        writable: false,
    });
    let effects = workspace.apply(Action::Open(paths(&["/a"])));
    assert_eq!(saved(&effects), None);
    assert_eq!(workspace.messages, ["unreadable"]);
}

#[test]
fn opening_an_open_file_selects_it() {
    let mut workspace = workspace(&["/a", "/b"]);
    let effects = workspace.apply(Action::Open(paths(&["/b"])));
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(open_paths(&workspace).len(), 2);
    let selected = workspace.selected_environment().expect("a selection");
    assert_eq!(selected.path, PathBuf::from("/b"));
}

#[test]
fn a_start_is_asked_for_once_and_closing_stops_the_server() {
    let mut workspace = workspace(&["/a", "/b"]);
    let id = workspace.environments[0].id;

    let effects = workspace.apply(Action::Start(id));
    assert!(matches!(effects[..], [Effect::Start { .. }]));
    assert!(workspace.apply(Action::Start(id)).is_empty());
    assert!(workspace.apply(Action::Restart(id)).is_empty());

    let effects = workspace.apply(Action::Started(id, Ok(3000)));
    assert!(matches!(effects[..], [Effect::Announce(_)]));
    assert_eq!(
        workspace.environments[0].server,
        Server::Running { port: 3000 }
    );

    let effects = workspace.apply(Action::Close(id));
    assert!(matches!(
        effects[..],
        [Effect::Stop(_), Effect::Forget(..), Effect::SaveList(_)]
    ));
    assert_eq!(open_paths(&workspace), paths(&["/b"]));
    assert_eq!(workspace.selected, Some(workspace.environments[0].id));
    // The late answer for the closed one is ignored.
    assert!(workspace.apply(Action::Stopped(id)).is_empty());
}

#[test]
fn server_problems_are_kept_up_to_a_limit_and_cleared_by_a_new_start() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Start(id));
    for number in 0..MAX_PROBLEMS + 5 {
        workspace.apply(Action::ServerProblem(id, number.to_string()));
    }
    assert_eq!(workspace.environments[0].problems.len(), MAX_PROBLEMS);

    workspace.apply(Action::Started(id, Err("no".to_owned())));
    workspace.apply(Action::Start(id));
    assert_eq!(workspace.environments[0].problems, [] as [String; 0]);
}

fn hands_off(effects: &[Effect]) -> bool {
    let hand_off = |e: &Effect| matches!(e, Effect::AppUpdate(UpdateEffect::HandOff));
    effects.iter().any(hand_off)
}

/// An app with a downloaded update and an edit that is not written yet, after the user agreed to
/// the restart.
fn agreed_to_update() -> (Workspace, Vec<Effect>) {
    let mut workspace = workspace(&["/a"]);
    workspace.apply(Action::Edit(Edit::AddFolder(None)));
    workspace.update.install = Some(Install::Itself);
    workspace.update.step = Step::Ready(Release {
        version: "999.0.0".to_owned(),
        notes: None,
    });
    let effects = workspace.apply(Action::AppUpdate(UpdateAction::Install));
    (workspace, effects)
}

#[test]
fn unsaved_edits_are_written_before_the_installer_starts() {
    let (mut workspace, effects) = agreed_to_update();
    assert!(!hands_off(&effects), "{effects:?}");
    let written = effects.iter().find_map(|e| match e {
        Effect::Write { id, revision, .. } => Some((*id, *revision)),
        _ => None,
    });
    let (id, revision) = written.expect("a write");

    let effects = workspace.apply(Action::Saved(id, revision, Ok(())));
    assert!(hands_off(&effects), "{effects:?}");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Quit)));

    let handed = UpdateAction::HandedOff(Ok(false));
    let effects = workspace.apply(Action::AppUpdate(handed));
    assert!(matches!(effects[..], [Effect::Quit]), "{effects:?}");
}

#[test]
fn an_app_that_is_not_to_quit_after_all_keeps_the_update_for_later() {
    let (mut workspace, _) = agreed_to_update();
    workspace.apply(Action::CancelQuit);
    assert!(matches!(workspace.update.step, Step::Ready(_)));
}

#[test]
fn the_first_check_waits_for_the_report_of_a_version_that_was_put_back() {
    let mut workspace = Workspace::default();
    workspace.update.install = Some(Install::Itself);
    let check = |e: &Effect| matches!(e, Effect::AppUpdate(UpdateEffect::Check { .. }));

    let effects = workspace.apply(Action::AppUpdate(UpdateAction::Launched));
    assert!(!effects.iter().any(check), "{effects:?}");

    let restored = UpdateAction::Restored(Some("put back".to_owned()));
    let effects = workspace.apply(Action::AppUpdate(restored));
    assert!(effects.iter().any(check), "{effects:?}");
    assert_eq!(workspace.messages, ["put back"]);
}
