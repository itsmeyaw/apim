//! The application state: actions in, state and effects out. No window.

use std::path::PathBuf;

use mockaw_core::{Environment, Opened};
use mockaw_desktop::state::{
    Action, BackgroundEffect, DiskAction, Dismiss, Edit, Effect, EnvironmentId, FileEffect,
    ImportStep, Install, Job, LibraryAction, MAX_PROBLEMS, OnDisk, Release, Remembered, Report,
    SaveAction, Server, ServerAction, ServerEffect, Setting, Settings, Step, UpdateAction,
    UpdateEffect, WatchMode, WindowEffect, Workspace,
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

/// What is saved to be remembered.
fn list_of(effects: &[Effect]) -> Option<&Remembered> {
    effects.iter().find_map(|e| match e {
        Effect::Background(BackgroundEffect::File(FileEffect::SaveList(remembered))) => {
            Some(&**remembered)
        }
        _ => None,
    })
}

fn saved(effects: &[Effect]) -> Option<&Vec<PathBuf>> {
    list_of(effects).map(|remembered| &remembered.paths)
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
        if let Effect::Background(BackgroundEffect::Load(id, _)) = effect {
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
    assert!(matches!(
        effects[..],
        [Effect::Background(BackgroundEffect::ReadList)]
    ));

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
fn opening_an_open_file_selects_it_and_remembers_that() {
    let mut workspace = workspace(&["/a", "/b"]);
    let effects = workspace.apply(Action::Open(paths(&["/b"])));
    assert_eq!(effects.len(), 1, "{effects:?}");
    let remembered = list_of(&effects).expect("the list is saved");
    assert_eq!(remembered.selected, Some(PathBuf::from("/b")));
    assert_eq!(open_paths(&workspace).len(), 2);
    let selected = workspace.selected_environment().expect("a selection");
    assert_eq!(selected.path, PathBuf::from("/b"));

    let effects = workspace.apply(Action::Open(paths(&["/b"])));
    assert!(effects.is_empty(), "{effects:?}");
}

#[test]
fn a_start_is_asked_for_once_and_closing_stops_the_server() {
    let mut workspace = workspace(&["/a", "/b"]);
    let id = workspace.environments[0].id;

    let effects = workspace.apply(Action::Server(ServerAction::Start(id)));
    assert!(matches!(
        effects[..],
        [Effect::Background(BackgroundEffect::Server(
            _,
            ServerEffect::Start { .. }
        ))]
    ));
    assert!(
        workspace
            .apply(Action::Server(ServerAction::Start(id)))
            .is_empty()
    );
    assert!(
        workspace
            .apply(Action::Server(ServerAction::Restart(id)))
            .is_empty()
    );

    let effects = workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    assert!(matches!(
        effects[..],
        [Effect::Window(WindowEffect::Announce(_))]
    ));
    assert_eq!(
        workspace.environments[0].server,
        Server::Running { port: 3000 }
    );

    let effects = workspace.apply(Action::Save(SaveAction::Close(id)));
    assert!(matches!(
        effects[..],
        [
            Effect::Background(BackgroundEffect::Server(_, ServerEffect::Stop)),
            Effect::Background(BackgroundEffect::Forget(..)),
            Effect::Background(BackgroundEffect::File(FileEffect::SaveList(_)))
        ]
    ));
    assert_eq!(open_paths(&workspace), paths(&["/b"]));
    assert_eq!(workspace.selected, Some(workspace.environments[0].id));
    // The late answer for the closed one is ignored.
    assert!(
        workspace
            .apply(Action::Server(ServerAction::Stopped(id)))
            .is_empty()
    );
}

#[test]
fn server_problems_are_kept_up_to_a_limit_and_cleared_by_a_new_start() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    for number in 0..MAX_PROBLEMS + 5 {
        workspace.apply(Action::ServerProblem(id, number.to_string()));
    }
    assert_eq!(workspace.environments[0].problems.len(), MAX_PROBLEMS);

    workspace.apply(Action::Server(ServerAction::Started(
        id,
        Err("no".to_owned()),
    )));
    workspace.apply(Action::Server(ServerAction::Start(id)));
    assert_eq!(workspace.environments[0].problems, [] as [String; 0]);
}

#[test]
fn a_problem_is_listed_once_and_the_limit_counts_those_listed_now() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    let report = |text: &str| Action::ServerProblem(id, text.to_owned());
    assert!(workspace.changes_the_window(&report("a")));
    workspace.apply(report("a"));
    // The same again is nothing new, so nothing is drawn for it.
    assert!(!workspace.changes_the_window(&report("a")));
    workspace.apply(report("a"));
    assert_eq!(workspace.environments[0].problems, ["a"]);

    for number in 1..MAX_PROBLEMS {
        workspace.apply(report(&number.to_string()));
    }
    // The oldest makes room for a new one.
    assert!(workspace.changes_the_window(&report("b")));
    workspace.apply(report("b"));
    let problems = &workspace.environments[0].problems;
    assert_eq!(problems.len(), MAX_PROBLEMS);
    assert!(!problems.contains(&"a".to_owned()));
    assert_eq!(problems.last().map(String::as_str), Some("b"));

    workspace.apply(Action::Dismiss(Dismiss::Problems(id)));
    assert!(workspace.changes_the_window(&report("a")));
    workspace.apply(report("a"));
    workspace.apply(report("b"));
    assert_eq!(workspace.environments[0].problems, ["a", "b"]);
}

fn hands_off(effects: &[Effect]) -> bool {
    let hand_off = |e: &Effect| {
        matches!(
            e,
            Effect::Background(BackgroundEffect::AppUpdate(UpdateEffect::HandOff))
        )
    };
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
        Effect::Background(BackgroundEffect::File(FileEffect::Write { id, revision, .. })) => {
            Some((*id, *revision))
        }
        _ => None,
    });
    let (id, revision) = written.expect("a write");

    let effects = workspace.apply(Action::Save(SaveAction::Saved(id, revision, Ok(()))));
    assert!(hands_off(&effects), "{effects:?}");
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::Window(WindowEffect::Quit)))
    );

    let handed = UpdateAction::HandedOff(Ok(false));
    let effects = workspace.apply(Action::AppUpdate(handed));
    assert!(
        matches!(effects[..], [Effect::Window(WindowEffect::Quit)]),
        "{effects:?}"
    );
}

#[test]
fn an_app_that_is_not_to_quit_after_all_keeps_the_update_for_later() {
    let (mut workspace, _) = agreed_to_update();
    workspace.apply(Action::Save(SaveAction::CancelQuit));
    assert!(matches!(workspace.update.step, Step::Ready(_)));
}

#[test]
fn the_first_check_waits_for_the_report_of_a_version_that_was_put_back() {
    let mut workspace = Workspace::default();
    workspace.update.install = Some(Install::Itself);
    let check = |e: &Effect| {
        matches!(
            e,
            Effect::Background(BackgroundEffect::AppUpdate(UpdateEffect::Check { .. }))
        )
    };

    let effects = workspace.apply(Action::AppUpdate(UpdateAction::Launched));
    assert!(!effects.iter().any(check), "{effects:?}");

    let restored = UpdateAction::Restored(Some("put back".to_owned()));
    let effects = workspace.apply(Action::AppUpdate(restored));
    assert!(effects.iter().any(check), "{effects:?}");
    assert_eq!(workspace.messages, ["put back"]);
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn search_of(effects: &[Effect]) -> Job {
    let search = effects.iter().find_map(|e| match e {
        Effect::Background(BackgroundEffect::File(FileEffect::Job(Job::FindMockoon {
            folder,
            asked,
            search,
        }))) => Some(Job::FindMockoon {
            folder: folder.clone(),
            asked: *asked,
            search: *search,
        }),
        _ => None,
    });
    search.expect("a search")
}

/// What `search` finds: nothing.
#[expect(clippy::panic, reason = "a test helper fails the test")]
fn nothing_found(search: &Job) -> Action {
    let &Job::FindMockoon { asked, search, .. } = search else {
        panic!("not a search");
    };
    let report = Report::Mockoon {
        candidates: Vec::new(),
        asked,
        search,
    };
    Action::Library(LibraryAction::Done(report))
}

#[test]
fn a_late_search_for_mockoon_does_not_touch_a_newer_one() {
    let mut workspace = Workspace::default();
    workspace.apply(Action::Launch(Vec::new()));
    let effects = workspace.apply(Action::ListRead {
        remembered: remembered(Vec::new()),
        problem: None,
        writable: true,
    });
    let first_start = search_of(&effects);
    let find = || Action::Library(LibraryAction::FindMockoon(None));
    let asked = search_of(&workspace.apply(find()));

    workspace.apply(nothing_found(&first_start));
    assert!(workspace.offer.as_ref().is_some_and(|o| o.searching));

    // As after "Choose folder…" while a search runs.
    let chosen = search_of(&workspace.apply(find()));
    workspace.apply(nothing_found(&asked));
    assert!(workspace.offer.as_ref().is_some_and(|o| o.searching));

    workspace.apply(nothing_found(&chosen));
    assert!(workspace.offer.as_ref().is_some_and(|o| !o.searching));
}

#[test]
fn closing_without_saving_takes_back_the_queued_writes() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    let effects = workspace.apply(Action::Save(SaveAction::Discard(id)));
    assert!(
        matches!(
            effects[..],
            [Effect::Background(BackgroundEffect::Abandon(left)), ..] if left == id
        ),
        "{effects:?}"
    );
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn shop_on(port: u16) -> Box<Opened> {
    let json = format!(r#"{{"lastMigration":33,"name":"Shop","port":{port}}}"#);
    Box::new(Environment::parse(&json).expect("an Environment"))
}

fn set_port(workspace: &mut Workspace, port: u16) {
    workspace.apply(Action::Edit(Edit::Setting(Setting::Port(port))));
}

#[test]
fn a_restart_is_needed_only_while_the_server_listens_differently() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));

    set_port(&mut workspace, 3001);
    assert!(workspace.environments[0].needs_restart);
    set_port(&mut workspace, 3000);
    assert!(!workspace.environments[0].needs_restart);

    let mut settings = workspace.settings.clone();
    settings.random_latency = true;
    workspace.apply(Action::Prefer(Box::new(settings.clone())));
    assert!(workspace.environments[0].needs_restart);
    settings.random_latency = false;
    workspace.apply(Action::Prefer(Box::new(settings)));
    assert!(!workspace.environments[0].needs_restart);
}

#[test]
fn what_asked_for_a_restart_stays_until_the_restart_is_over() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    set_port(&mut workspace, 3001);

    workspace.apply(Action::Server(ServerAction::Restart(id)));
    assert!(workspace.environments[0].needs_restart);
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3001))));
    assert!(!workspace.environments[0].needs_restart);
}

#[test]
fn a_file_changed_while_its_server_starts_asks_for_a_restart() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    let changed = OnDisk::Changed((1, 1), Ok(shop_on(3001)));
    workspace.apply(Action::Disk(id, DiskAction::Found(changed)));
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    assert!(workspace.environments[0].needs_restart);
}

#[test]
fn a_change_found_after_watching_was_turned_off_is_left_for_the_next_save() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    let settings = Settings {
        watch: WatchMode::Off,
        ..Settings::default()
    };
    workspace.apply(Action::Prefer(Box::new(settings)));
    let port = |workspace: &Workspace| {
        let document = workspace.environments[0].document();
        document.map(|document| document.environment.port)
    };
    let before = port(&workspace);
    let changed = || OnDisk::Changed((1, 1), Ok(shop_on(3001)));

    workspace.apply(Action::Disk(id, DiskAction::Found(changed())));
    assert_eq!(port(&workspace), before);
    assert!(workspace.environments[0].disk.is_none());

    workspace.apply(Action::Edit(Edit::Setting(Setting::Name("Mine".into()))));
    workspace.apply(Action::Disk(id, DiskAction::Found(changed())));
    assert!(workspace.environments[0].disk.is_some());
}

#[test]
fn environments_with_the_same_uuid_are_remembered_apart() {
    let json = r#"{"lastMigration":33,"name":"Shop","uuid":"22222222-2222-4222-8222-222222222222","port":3000,"routes":[
        {"uuid":"r1","type":"http","method":"get","endpoint":"a","responses":[]}],
        "rootChildren":[{"type":"route","uuid":"r1"}]}"#;
    let mut workspace = workspace(&[]);
    workspace.apply(Action::Open(paths(&["/a", "/b"])));
    let ids: Vec<EnvironmentId> = workspace.environments.iter().map(|e| e.id).collect();
    for &id in &ids {
        let opened = Environment::parse_or_repair(json).expect("an Environment");
        workspace.apply(Action::Loaded(id, Ok(Box::new(opened))));
    }
    workspace.apply(Action::Select(ids[0]));
    let route = "r1".to_owned();

    let effects = workspace.apply(Action::Edit(Edit::ToggleRoute(route.clone())));
    let list = effects.iter().find_map(|e| match e {
        Effect::Background(BackgroundEffect::File(FileEffect::SaveList(remembered))) => {
            Some(remembered)
        }
        _ => None,
    });
    let list = list.expect("the list is saved");
    let same = workspace.environments.iter();
    let uuids: Vec<&str> = same
        .filter_map(|e| Some(e.document()?.environment.uuid.as_str()))
        .collect();
    assert_eq!(uuids[0], uuids[1], "the two files share their UUID");
    let off = list.disabled_routes.values().flatten();
    assert_eq!(off.collect::<Vec<_>>(), [&route]);
}

#[test]
fn a_change_on_disk_during_the_load_is_looked_at_again() {
    let mut workspace = workspace(&[]);
    let effects = workspace.apply(Action::Open(paths(&["/a"])));
    let id = workspace.environments[0].id;
    assert!(matches!(
        effects[..],
        [Effect::Background(BackgroundEffect::Load(..)), ..]
    ));

    let changed = OnDisk::Changed((1, 1), Ok(shop_on(3001)));
    workspace.apply(Action::Disk(id, DiskAction::Found(changed)));
    let effects = workspace.apply(Action::Loaded(id, Ok(shop_on(3000))));
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Background(BackgroundEffect::File(FileEffect::Check(checked, _)))
                if *checked == id
        )),
        "{effects:?}"
    );
}

#[test]
fn a_value_asked_for_is_not_put_on_what_was_selected_since() {
    let mut workspace = workspace(&["/a", "/b"]);
    let path = || Action::Edit(Edit::Setting(Setting::Name("Chosen".to_owned())));
    let asked_for = workspace.selection();
    let other = workspace.environments[1].id;
    workspace.apply(Action::Select(other));
    let effects = workspace.apply(Action::Chosen(Box::new(asked_for), Box::new(path())));
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(workspace.environments[1].name(), "Shop");
    assert_eq!(workspace.messages.len(), 1);

    let asked_for = workspace.selection();
    workspace.apply(Action::Chosen(Box::new(asked_for), Box::new(path())));
    assert_eq!(workspace.environments[1].name(), "Chosen");
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn give_up(effects: Vec<Effect>) -> Action {
    let found = effects.into_iter().find_map(|effect| match effect {
        Effect::Background(BackgroundEffect::Later(_, action)) => match *action {
            Action::Library(LibraryAction::Queue(ImportStep::GiveUp(_))) => Some(*action),
            _ => None,
        },
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no time limit"))
}

#[test]
fn an_import_that_never_reports_holds_up_the_queue_only_for_a_while() {
    let mut workspace = Workspace::default();
    let step = |step| Action::Library(LibraryAction::Queue(step));
    let asks = |effects: &[Effect], about: &str| {
        effects
            .iter()
            .any(|e| matches!(e, Effect::Window(WindowEffect::AskDestination(s)) if s == about))
    };
    let effects = workspace.apply(step(ImportStep::Ask("/a.yaml".to_owned())));
    assert!(asks(&effects, "/a.yaml"), "{effects:?}");
    workspace.apply(step(ImportStep::Ask("/b.yaml".to_owned())));

    let into = Some(PathBuf::from("/x.json"));
    let effects = workspace.apply(step(ImportStep::Answered(into.clone())));
    assert!(!asks(&effects, "/b.yaml"), "{effects:?}");

    let effects = workspace.apply(give_up(effects));
    assert!(asks(&effects, "/b.yaml"), "{effects:?}");
    // The first may still write its file, which is therefore not given to the second.
    let effects = workspace.apply(step(ImportStep::Answered(into)));
    assert!(
        !effects.iter().any(|e| matches!(
            e,
            Effect::Background(BackgroundEffect::File(FileEffect::Job(_)))
        )),
        "{effects:?}"
    );
    let message = workspace.messages.last().map(String::as_str);
    assert!(message.is_some_and(|m| m.contains("another import is still writing /x.json")));
}

#[test]
fn a_restart_that_takes_long_is_said_to_be_one() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));

    // What is to follow a restart after two seconds.
    let restart = |workspace: &mut Workspace| {
        let effects = workspace
            .apply(Action::Server(ServerAction::Restart(id)))
            .into_iter();
        let mut later = effects.filter_map(|effect| match effect {
            Effect::Background(BackgroundEffect::Later(delay, action)) => match *action {
                Action::Server(ServerAction::RestartSlow(of, starts)) if of == id => {
                    Some((delay.as_secs(), starts))
                }
                _ => None,
            },
            _ => None,
        });
        let (seconds, starts) = later.next().expect("a timer");
        assert_eq!(seconds, 2);
        starts
    };
    let slow = |workspace: &Workspace| match workspace.environments[0].server {
        Server::Restarting { slow, .. } => Some(slow),
        _ => None,
    };
    let first = restart(&mut workspace);
    assert_eq!(slow(&workspace), Some(false));
    workspace.apply(Action::Server(ServerAction::RestartSlow(id, first)));
    assert_eq!(slow(&workspace), Some(true));

    // One that is over is not.
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    workspace.apply(Action::Server(ServerAction::RestartSlow(id, first)));
    assert_eq!(
        workspace.environments[0].server,
        Server::Running { port: 3000 }
    );

    // The next one has just begun when the two seconds of the first are over.
    let second = restart(&mut workspace);
    workspace.apply(Action::Server(ServerAction::RestartSlow(id, first)));
    assert_eq!(slow(&workspace), Some(false));
    workspace.apply(Action::Server(ServerAction::RestartSlow(id, second)));
    assert_eq!(slow(&workspace), Some(true));
}

/// Does what the timers among `effects` are for, as if their time was over.
fn run_out(workspace: &mut Workspace, effects: Vec<Effect>) -> Vec<Effect> {
    let timers = effects.into_iter().filter_map(|effect| match effect {
        Effect::Background(BackgroundEffect::Later(_, action)) => Some(*action),
        _ => None,
    });
    timers.flat_map(|action| workspace.apply(action)).collect()
}

/// Whether the Mock Server of `id` is given the Environment as it is now.
fn updates(effects: &[Effect], id: EnvironmentId) -> bool {
    effects.iter().any(|e| {
        matches!(
            e,
            Effect::Background(BackgroundEffect::Server(of, ServerEffect::Update { .. }))
                if *of == id
        )
    })
}

#[test]
fn a_running_server_gets_an_edit_made_before_keep_mine() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    workspace.apply(Action::Server(ServerAction::Start(id)));
    workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    let edit = Edit::Setting(Setting::Name("Mine".to_owned()));
    let mut effects = workspace.apply(Action::Edit(edit));
    let changed = OnDisk::Changed((1, 1), Ok(shop_on(3000)));
    effects.extend(workspace.apply(Action::Disk(id, DiskAction::Found(changed))));
    effects.extend(workspace.apply(Action::Disk(id, DiskAction::KeepMine)));

    let after = run_out(&mut workspace, effects);

    assert!(updates(&after, id), "{after:?}");
}

#[test]
fn keep_mine_writes_also_what_was_saved_before() {
    let mut workspace = workspace(&["/a"]);
    let id = workspace.environments[0].id;
    let settings = Settings {
        watch: WatchMode::Ask,
        ..Settings::default()
    };
    workspace.apply(Action::Prefer(Box::new(settings)));
    let changed = OnDisk::Changed((1, 1), Ok(shop_on(3001)));
    workspace.apply(Action::Disk(id, DiskAction::Found(changed)));

    let effects = workspace.apply(Action::Disk(id, DiskAction::KeepMine));

    let port = effects.iter().find_map(|e| match e {
        Effect::Background(BackgroundEffect::File(FileEffect::Write { environment, .. })) => {
            Some(environment.port)
        }
        _ => None,
    });
    assert_eq!(port, Some(3000), "{effects:?}");
}

const FOLDER: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const INSIDE: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const ROUTE: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

/// An Environment with a Folder that holds a Route, and behind it another Route.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn with_folder() -> Box<Opened> {
    let json = format!(
        r#"{{"lastMigration":33,"name":"Shop","port":3000,
        "folders":[{{"uuid":"{FOLDER}","name":"F","children":[{{"type":"route","uuid":"{INSIDE}"}}]}}],
        "routes":[
            {{"uuid":"{INSIDE}","type":"http","method":"get","endpoint":"a","responses":[]}},
            {{"uuid":"{ROUTE}","type":"http","method":"get","endpoint":"a","responses":[]}}],
        "rootChildren":[{{"type":"folder","uuid":"{FOLDER}"}},{{"type":"route","uuid":"{ROUTE}"}}]}}"#
    );
    Box::new(Environment::parse_or_repair(&json).expect("an Environment"))
}

/// Two Environments whose Mock Servers run. The first is selected and shows its second Route; its
/// Folder is closed.
fn two_running() -> Workspace {
    let mut workspace = workspace(&["/a", "/b"]);
    let ids: Vec<EnvironmentId> = workspace.environments.iter().map(|e| e.id).collect();
    for id in ids {
        workspace.apply(Action::Loaded(id, Ok(with_folder())));
        workspace.apply(Action::Server(ServerAction::Start(id)));
        workspace.apply(Action::Server(ServerAction::Started(id, Ok(3000))));
    }
    workspace.apply(Action::SelectRoute(ROUTE.to_owned()));
    workspace.apply(Action::ToggleFolder(FOLDER.to_owned()));
    workspace
}

#[test]
fn a_folder_is_remembered_only_if_it_opens_or_closes() {
    let mut workspace = two_running();
    workspace.apply(Action::SelectRoute(INSIDE.to_owned()));
    let closed = |effects: &[Effect]| list_of(effects).map(|r| r.collapsed_folders.len());
    let toggle = || Action::ToggleFolder(FOLDER.to_owned());
    assert_eq!(closed(&workspace.apply(toggle())), Some(1));
    // The Route is shown already: only its Folder opens.
    let effects = workspace.apply(Action::SelectRoute(INSIDE.to_owned()));
    assert_eq!(closed(&effects), Some(0), "{effects:?}");

    // With a filter all Folders are open.
    workspace.apply(Action::Filter("a".to_owned()));
    let effects = workspace.apply(toggle());
    assert!(effects.is_empty(), "{effects:?}");
}

#[test]
fn a_folder_that_a_moved_route_opens_is_remembered() {
    let mut workspace = two_running();
    let effects = workspace.apply(Action::Edit(Edit::MoveIn(ROUTE.to_owned())));
    let remembered = list_of(&effects).expect("the list is saved");
    assert!(remembered.collapsed_folders.is_empty(), "{effects:?}");
}
