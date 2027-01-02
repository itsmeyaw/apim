//! Files of other programs, the settings, what is remembered, and getting Environments in and out.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "the helpers here fail the test"
)]

mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use common::{Folder, get, named, port, shop, shown, wait, window, window_beside};
use mockaw_core::Environment;
use mockaw_core::openapi::Format;
use mockaw_desktop::Window;
use mockaw_desktop::state::{
    Action, Columns, Content, Disk, DiskAction, Edit, EnvironmentId, LibraryAction,
    OpenEnvironment, Problem, SaveAction, Server, ServerAction, Setting, Settings, ThemeChoice,
    View, WatchMode,
};
use rune::Runtime;
use serde_json::{Value, json};
use ui::{click, loaded, show_route, step, type_text};

const HELLO: &str = "11111111-1111-4111-8111-111111111111";

fn send(rt: &mut Runtime<Window>, action: Action) {
    rt.update(move |window, tx| window.dispatch(action, tx));
    step(rt);
}

/// Lets the watcher and the writer run for a while.
fn pause(rt: &mut Runtime<Window>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
        thread::sleep(Duration::from_millis(10));
    }
}

fn shop_window(folder: &Folder) -> (Runtime<Window>, PathBuf) {
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let mut rt = window(folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    (rt, file)
}

fn id(window: &Window, name: &str) -> EnvironmentId {
    named(window, name).id
}

fn body(window: &Window, name: &str) -> String {
    let document = named(window, name).document().expect("an Environment");
    document.environment.routes[0].responses[0].body.clone()
}

fn has_body(name: &'static str, expected: &'static str) -> impl Fn(&Window) -> bool {
    move |window| body(window, name) == expected
}

/// The content of `file` with the body of its first Response replaced.
fn with_body(file: &Path, body: &str) -> String {
    let text = fs::read_to_string(file).expect("the file");
    let mut environment: Value = serde_json::from_str(&text).expect("JSON");
    environment["routes"][0]["responses"][0]["body"] = json!(body);
    environment.to_string()
}

fn change(file: &Path, body: &str) {
    fs::write(file, with_body(file, body)).expect("their change");
}

fn edit_name(rt: &mut Runtime<Window>, name: &str) {
    let edit = Edit::Setting(Setting::Name(name.to_owned()));
    send(rt, Action::Edit(edit));
}

/// Lets the selected Environment listen on a free port.
fn on_a_free_port(rt: &mut Runtime<Window>) {
    send(rt, Action::Edit(Edit::Setting(Setting::Port(0))));
}

#[test]
fn a_change_by_another_program_is_taken_and_the_server_follows() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    ui::show_route(&mut rt);
    let shop_id = id(&rt.state, "Shop");
    send(&mut rt, Action::Server(ServerAction::Start(shop_id)));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });

    change(&file, "theirs");
    wait(&mut rt, "the reload", has_body("Shop", "theirs"));
    assert!(shown(&rt).contains("Reloaded Shop from disk"));
    let document = named(&rt.state, "Shop").document().expect("loaded");
    assert_eq!(document.route.as_deref(), Some(HELLO));
    wait(&mut rt, "the server", |w| {
        matches!(named(w, "Shop").server, Server::Running { port }
            if get(port, "/hello").is_ok_and(|a| a.ends_with("theirs")))
    });
}

#[test]
fn files_replaced_by_renaming_or_deleted_and_made_again_are_still_watched() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);

    let beside = folder.0.join("shop.json.tmp");
    fs::write(&beside, with_body(&file, "renamed")).expect("a new file");
    fs::rename(&beside, &file).expect("renamed over");
    wait(&mut rt, "the renamed file", has_body("Shop", "renamed"));

    let content = with_body(&file, "made again");
    fs::remove_file(&file).expect("deleted");
    wait(&mut rt, "the notice", |w| {
        matches!(named(w, "Shop").disk, Some(Disk::Gone))
    });
    assert!(shown(&rt).contains("The file was deleted or moved"));
    assert!(!file.exists(), "nothing writes it again by itself");
    fs::write(&file, content).expect("made again");
    wait(&mut rt, "the new file", has_body("Shop", "made again"));
    assert!(named(&rt.state, "Shop").disk.is_none());

    change(&file, "once more");
    wait(&mut rt, "the next change", has_body("Shop", "once more"));
}

#[test]
fn many_files_changed_at_once_are_all_taken() {
    let folder = Folder::new();
    let names = ["a", "b", "c", "d", "e"];
    let files: Vec<PathBuf> = names
        .iter()
        .map(|name| folder.environment(&format!("{name}.json"), &shop(name, 0)))
        .collect();
    let paths: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let mut rt = window(&folder, &paths);
    wait(&mut rt, "the files", loaded);

    for file in &files {
        change(file, "checked out");
    }
    wait(&mut rt, "all of them", |w| {
        names.iter().all(|name| body(w, name) == "checked out")
    });
}

#[test]
fn a_file_that_can_no_longer_be_read_keeps_what_is_shown() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let good = with_body(&file, "fixed");

    fs::write(&file, "<<<<<<< conflict").expect("a broken file");
    wait(&mut rt, "the notice", |w| named(w, "Shop").disk.is_some());
    assert!(shown(&rt).contains("The file can no longer be read"));
    assert_eq!(body(&rt.state, "Shop"), "Shop");
    edit_name(&mut rt, "Mine");
    pause(&mut rt);
    pause(&mut rt);
    assert_eq!(
        fs::read_to_string(&file).expect("the file"),
        "<<<<<<< conflict"
    );

    // With edits that are not saved, the fixed file is a question, not a reload.
    fs::write(&file, good).expect("fixed");
    wait(&mut rt, "the question", |w| {
        matches!(named(w, "Mine").disk, Some(Disk::Changed(..)))
    });
    assert!(shown(&rt).contains("Another program changed the file"));
}

#[test]
fn unsaved_edits_are_kept_until_the_user_chooses() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let shop_id = id(&rt.state, "Shop");

    edit_name(&mut rt, "Mine");
    change(&file, "theirs");
    wait(&mut rt, "the question", |w| named(w, "Mine").disk.is_some());
    let theirs = fs::read_to_string(&file).expect("the file");
    pause(&mut rt);
    pause(&mut rt);
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);
    assert_eq!(body(&rt.state, "Mine"), "Shop");

    click(&mut rt, "button", "Take theirs, drop my changes");
    click(&mut rt, "button", "Confirm: Take theirs, drop my changes");
    assert_eq!(body(&rt.state, "Shop"), "theirs");
    assert!(named(&rt.state, "Shop").disk.is_none());
    assert!(!named(&rt.state, "Shop").save.dirty());

    // Or theirs is taken and mine is kept in a file of its own.
    edit_name(&mut rt, "Mine");
    change(&file, "theirs again");
    wait(&mut rt, "the question", |w| named(w, "Mine").disk.is_some());
    let copy = folder.0.join("mine.json");
    send(
        &mut rt,
        Action::Disk(shop_id, DiskAction::SaveCopy(copy.clone())),
    );
    wait(&mut rt, "the copy", |_| copy.exists());
    assert_eq!(body(&rt.state, "Shop"), "theirs again");
    let saved = Environment::open(&copy).expect("the copy").environment;
    assert_eq!(saved.name, "Mine (copy)");
    assert_eq!(saved.routes[0].responses[0].body, "theirs");
}

#[test]
fn own_saves_are_not_taken_for_changes() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    edit_name(&mut rt, "Store");
    wait(&mut rt, "the save", |w| !named(w, "Store").save.dirty());
    pause(&mut rt);
    assert!(rt.state.workspace.note.is_none());
    assert!(named(&rt.state, "Store").disk.is_none());
    let saved = Environment::open(&file).expect("the file").environment;
    assert_eq!(saved.name, "Store");
}

#[test]
fn watching_can_ask_or_be_off() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let prefer = |watch| {
        Action::Prefer(Box::new(Settings {
            watch,
            mockoon_offered: true,
            ..Settings::default()
        }))
    };

    send(&mut rt, prefer(WatchMode::Ask));
    change(&file, "asked");
    // Not `is_some`: the file may be read while it is being written.
    wait(&mut rt, "the question", |w| {
        matches!(named(w, "Shop").disk, Some(Disk::Changed(..)))
    });
    assert_eq!(body(&rt.state, "Shop"), "Shop");
    click(&mut rt, "button", "Reload");
    assert_eq!(body(&rt.state, "Shop"), "asked");

    send(&mut rt, prefer(WatchMode::Off));
    change(&file, "unseen");
    pause(&mut rt);
    assert_eq!(body(&rt.state, "Shop"), "asked");
    // The next save still does not write over it.
    edit_name(&mut rt, "Mine");
    wait(&mut rt, "the question", |w| named(w, "Mine").disk.is_some());
    let kept = Environment::open(&file).expect("the file").environment;
    assert_eq!(kept.routes[0].responses[0].body, "unseen");
}

#[test]
fn settings_are_kept_and_a_broken_settings_file_does_not_stop_the_start() {
    let data = Folder::new();
    let settings = data.0.join("settings.json");
    fs::write(&settings, "{ broken").expect("a broken file");
    let mut rt = window(&data, &[]);
    step(&mut rt);
    assert_eq!(rt.state.workspace.settings.theme, ThemeChoice::System);
    assert!(shown(&rt).contains("The default settings are used"));
    drop(rt);

    fs::write(
        &settings,
        r#"{ "theme": "purple", "fromTheFuture": 7, "maxTransactions": 0, "mockoonOffered": true }"#,
    )
    .expect("written");
    let mut rt = window(&data, &[]);
    step(&mut rt);
    assert_eq!(rt.state.workspace.settings.theme, ThemeChoice::System);
    assert_eq!(rt.state.workspace.settings.max_transactions, 1);
    let changed = Settings {
        theme: ThemeChoice::Light,
        faker_seed: Some(7),
        ..rt.state.workspace.settings.clone()
    };
    send(&mut rt, Action::Prefer(Box::new(changed.clone())));
    wait(&mut rt, "the file", |_| {
        fs::read_to_string(&settings).is_ok_and(|text| text.contains("light"))
    });
    let text = fs::read_to_string(&settings).expect("the file");
    assert!(text.contains("\"fromTheFuture\": 7"), "{text}");
    drop(rt);

    let mut rt = window(&data, &[]);
    step(&mut rt);
    assert_eq!(rt.state.workspace.settings, changed);
}

#[test]
fn server_settings_take_effect_at_the_next_start() {
    let folder = Folder::new();
    let file = folder.environment("fake.json", &shop("Fake", 0));
    change(
        &file,
        "{{faker 'number.int'}} {{getEnvVar 'MOCKAW_TEST_SEEN' 'hidden'}}",
    );
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    let fake = id(&rt.state, "Fake");
    let running = |w: &Window| matches!(named(w, "Fake").server, Server::Running { .. });
    let state = "/mockoon-admin/state";

    send(&mut rt, Action::Server(ServerAction::Start(fake)));
    wait(&mut rt, "the start", running);
    let off = get(port(&rt.state, "Fake"), state).expect("an answer");
    assert!(off.starts_with("HTTP/1.1 404"), "{off}");

    let settings = Settings {
        admin_api: true,
        faker_seed: Some(1),
        env_vars_prefix: "OTHER_".to_owned(),
        ..rt.state.workspace.settings.clone()
    };
    send(&mut rt, Action::Prefer(Box::new(settings)));
    assert!(named(&rt.state, "Fake").needs_restart);
    let mut answers = Vec::new();
    for _ in 0..2 {
        send(&mut rt, Action::Server(ServerAction::Restart(fake)));
        wait(&mut rt, "the restart", running);
        let port = port(&rt.state, "Fake");
        let guarded = get(port, state).expect("an answer");
        assert!(guarded.starts_with("HTTP/1.1 401"), "{guarded}");
        let answer = get(port, "/hello").expect("an answer");
        answers.push(answer.rsplit("\r\n\r\n").next().map(str::to_owned));
    }
    assert_eq!(answers[0], answers[1], "the same seed gives the same data");
}

/// Every file under `folder` with its content and time of change.
fn snapshot(folder: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            let modified = path.metadata().and_then(|m| m.modified()).expect("a time");
            files.push((path.clone(), fs::read(&path).expect("a file"), modified));
        }
    }
    files.sort();
    files
}

/// A folder as Mockoon keeps it, with two Environments and one that is missing.
fn mockoon(folder: &Folder) -> PathBuf {
    let root = folder.0.join("mockoon");
    let storage = root.join("storage");
    fs::create_dir_all(&storage).expect("folders");
    let environment = |file: &str, name: &str, uuid: &str| {
        let mut properties = shop(name, 3000);
        properties["uuid"] = json!(uuid);
        properties["routes"][0]["responses"][0]["bodyType"] = json!("FILE");
        properties["routes"][0]["responses"][0]["filePath"] = json!("body.txt");
        let opened = Environment::parse_or_repair(&properties.to_string()).expect("valid");
        let path = storage.join(file);
        opened.environment.save(&path).expect("saved");
        path
    };
    let first = environment("one.json", "One", "aaaaaaaa-0000-4000-8000-000000000001");
    let second = environment("two.json", "Two", "aaaaaaaa-0000-4000-8000-000000000002");
    fs::write(storage.join("body.txt"), "from a file").expect("written");
    let settings = json!({
        "environments": [
            { "uuid": "aaaaaaaa-0000-4000-8000-000000000001", "path": first },
            { "uuid": "aaaaaaaa-0000-4000-8000-000000000002", "path": second },
            { "uuid": "aaaaaaaa-0000-4000-8000-000000000003", "path": storage.join("gone.json") },
        ],
        "disabledRoutes": { "aaaaaaaa-0000-4000-8000-000000000002": [HELLO] },
    });
    fs::write(storage.join("settings.json"), settings.to_string()).expect("written");
    root
}

#[test]
fn the_first_start_offers_copies_of_mockoons_environments_and_leaves_them_alone() {
    let folder = Folder::new();
    let theirs = mockoon(&folder);
    let before = snapshot(&theirs);
    let data = Folder::new();
    let mut rt = window_beside(&data, &[&theirs], &[]);
    wait(&mut rt, "the offer", |w| {
        w.workspace.offer.as_ref().is_some_and(|o| !o.searching)
    });
    let text = shown(&rt);
    assert!(text.contains("Copy from Mockoon"));
    assert!(text.contains("its file is missing"), "{text}");

    click(&mut rt, "button", "Copy 2 Environments");
    wait(&mut rt, "the copies", |w| {
        w.workspace.environments.len() == 2 && loaded(w)
    });
    let storage = data.0.join("environments");
    for name in ["one.json", "two.json"] {
        assert!(storage.join(name).exists(), "{name}");
    }
    assert!(
        named(&rt.state, "Two")
            .document()
            .expect("loaded")
            .disabled
            .contains(HELLO)
    );
    // The copy still serves the file that stayed with Mockoon.
    let one = id(&rt.state, "One");
    send(&mut rt, Action::Select(one));
    on_a_free_port(&mut rt);
    send(&mut rt, Action::Server(ServerAction::Start(one)));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "One").server, Server::Running { .. })
    });
    let answer = get(port(&rt.state, "One"), "/hello").expect("an answer");
    assert!(answer.ends_with("from a file"), "{answer}");
    pause(&mut rt);
    assert_eq!(snapshot(&theirs), before);
    drop(rt);

    // It is asked once, and can be asked for again.
    let mut rt = window_beside(&data, &[&theirs], &[]);
    wait(&mut rt, "the files", loaded);
    pause(&mut rt);
    assert!(rt.state.workspace.offer.is_none());
    send(&mut rt, Action::Library(LibraryAction::FindMockoon(None)));
    wait(&mut rt, "the offer", |w| {
        w.workspace.offer.as_ref().is_some_and(|o| !o.searching)
    });
    // What is open already is not picked again.
    let offer = rt.state.workspace.offer.as_ref().expect("an offer");
    assert!(offer.candidates.iter().all(|c| !c.chosen));
}

#[test]
fn without_mockoon_the_first_screen_offers_a_way_to_begin() {
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    assert!(rt.state.workspace.offer.is_none());
    let text = shown(&rt);
    for way in [
        "New Environment…",
        "Open a file…",
        "Try the example",
        "Copy from Mockoon…",
    ] {
        assert!(text.contains(way), "{way}");
    }

    click(&mut rt, "button", "Try the example");
    wait(&mut rt, "the example", loaded);
    let example = named(&rt.state, "Example");
    assert!(example.repairs.is_empty(), "{:?}", example.repairs);
    let example = example.id;
    on_a_free_port(&mut rt);
    send(&mut rt, Action::Server(ServerAction::Start(example)));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Example").server, Server::Running { .. })
    });
    let port = port(&rt.state, "Example");
    let answer = get(port, "/hello/you").expect("an answer");
    assert!(answer.contains("\"hello\": \"you\""), "{answer}");
    let books = get(port, "/books").expect("an answer");
    assert!(books.contains("\"title\""), "{books}");
    let book = get(port, "/books/1").expect("an answer");
    assert!(book.starts_with("HTTP/1.1 200"), "{book}");
}

#[test]
fn an_environment_is_duplicated_exported_and_imported() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let original = fs::read(&file).expect("the file");
    let shop_id = id(&rt.state, "Shop");

    let copy = folder.0.join("copy.json");
    send(
        &mut rt,
        Action::Library(LibraryAction::Duplicate(shop_id, copy.clone())),
    );
    wait(&mut rt, "the copy", |_| copy.exists());
    let copied = Environment::open(&copy).expect("the copy").environment;
    assert_eq!(copied.name, "Shop (copy)");
    assert_ne!(copied.routes[0].uuid, HELLO);
    assert_eq!(fs::read(&file).expect("the file"), original);

    let specification = folder.0.join("shop.openapi.yaml");
    send(
        &mut rt,
        Action::Library(LibraryAction::Export(
            shop_id,
            specification.clone(),
            Format::Yaml,
        )),
    );
    wait(&mut rt, "the export", |_| specification.exists());
    wait(&mut rt, "the note", |w| {
        w.workspace
            .note
            .as_ref()
            .is_some_and(|n| n.words.starts_with("Exported"))
    });

    let into = folder.0.join("imported.json");
    send(
        &mut rt,
        Action::Library(LibraryAction::Import {
            specification: specification.display().to_string(),
            into: into.clone(),
        }),
    );
    wait(&mut rt, "the import", |w| {
        w.workspace.environments.len() == 3 && loaded(w)
    });
    let imported = Environment::open(&into).expect("imported").environment;
    assert_eq!(imported.routes[0].endpoint, "hello");
}

#[test]
fn dropped_files_are_opened() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    rt.drop_files(vec![file], Some((600.0, 300.0)));
    wait(&mut rt, "the file", loaded);
    assert_eq!(named(&rt.state, "Shop").name(), "Shop");
}

const PETS: &str = "openapi: 3.0.0\n\
    info: { title: Pets, version: '1' }\n\
    paths:\n  /pets:\n    get:\n      responses:\n        '200': { description: fine }\n";

fn drop_on(rt: &mut Runtime<Window>, files: Vec<PathBuf>) {
    rt.drop_files(files, Some((600.0, 300.0)));
    step(rt);
}

fn specification(folder: &Folder, name: &str, title: &str) -> PathBuf {
    let path = folder.0.join(name);
    fs::write(&path, PETS.replace("Pets", title)).expect("a specification");
    path
}

/// Waits for a file dialog and returns its title and the name it suggests.
fn asked(rt: &mut Runtime<Window>) -> (String, String) {
    for _ in 0..1000 {
        rt.frame(1.0 / 60.0);
        if let Some((_, options)) = rt.file_dialog() {
            let name = options.file_name.clone().unwrap_or_default();
            return (options.title.clone(), name);
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("no file dialog: {:#?}", rt.state.workspace);
}

fn asked_to_save(rt: &mut Runtime<Window>, name: &str) {
    let expected = ("Save the New Environment".to_owned(), name.to_owned());
    assert_eq!(asked(rt), expected);
}

fn answer(rt: &mut Runtime<Window>, path: Option<PathBuf>) {
    rt.resolve_file_dialog(path).expect("an open dialog");
    step(rt);
}

fn names(window: &Window) -> Vec<String> {
    let entries = window.workspace.environments.iter();
    entries.map(OpenEnvironment::name).collect()
}

#[test]
fn a_dropped_specification_is_imported_and_is_not_listed() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yaml", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    let words = "You can also drop files on this window.";
    assert!(shown(&rt).contains(words));

    drop_on(&mut rt, vec![pets.clone()]);
    asked_to_save(&mut rt, "pets.json");
    assert!(rt.state.workspace.environments.is_empty());
    let list = data.0.join("environments.json");
    wait(&mut rt, "the list without it", |_| {
        fs::read_to_string(&list).is_ok_and(|list| !list.contains("pets.yaml"))
    });

    let into = folder.0.join("pets.json");
    answer(&mut rt, Some(into.clone()));
    wait(&mut rt, "the import", loaded);
    assert_eq!(names(&rt.state), ["Pets"]);
    assert_eq!(named(&rt.state, "Pets").path, into);
    assert_eq!(fs::read_to_string(&pets).expect("the file"), PETS);
}

#[test]
fn of_several_files_environments_open_and_specifications_are_asked_about_in_turn() {
    let folder = Folder::new();
    let shop_file = folder.environment("shop.json", &shop("Shop", 0));
    // Told apart by content: neither name says what is in the file.
    let first = specification(&folder, "first.json", "First");
    let second = specification(&folder, "second.txt", "Second");
    let notes = folder.0.join("notes.yaml");
    fs::write(&notes, "just: notes").expect("a file");
    let image = folder.0.join("image.json");
    fs::write(&image, [0xff, 0xfe, 0x00]).expect("a file");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);

    drop_on(&mut rt, vec![first, shop_file, second, notes, image]);
    let (_, one) = asked(&mut rt);
    wait(&mut rt, "the files", |w| {
        w.workspace.environments.len() == 3 && loaded(w)
    });
    let said = "it is neither an Environment File nor an OpenAPI specification";
    for reason in [format!("{said}. Details: not valid JSON"), said.to_owned()] {
        let failed = rt.state.workspace.environments.iter();
        let mut failed = failed.map(|e| &e.content);
        assert!(
            failed.any(|c| matches!(c, Content::Failed(why) if why.starts_with(&reason))),
            "{reason}"
        );
    }
    click(&mut rt, "button", "notes.yaml");
    let text = shown(&rt);
    assert!(text.contains("It is neither an Environment File"), "{text}");

    // Cancelling one leaves the other.
    answer(&mut rt, None);
    let (_, two) = asked(&mut rt);
    let mut both = [one, two.clone()];
    both.sort();
    assert_eq!(both, ["first.json", "second.json"]);
    answer(&mut rt, Some(folder.0.join("imported.json")));
    wait(&mut rt, "the import", |w| {
        w.workspace.environments.len() == 4 && loaded(w)
    });
    let title = if two == "first.json" {
        "First"
    } else {
        "Second"
    };
    assert!(names(&rt.state).contains(&title.to_owned()));
    pause(&mut rt);
    assert!(rt.file_dialog().is_none());
}

#[test]
fn a_cancelled_import_leaves_the_selection_as_it_was() {
    let folder = Folder::new();
    let shop_file = folder.environment("shop.json", &shop("Shop", 0));
    let bank_file = folder.environment("bank.json", &shop("Bank", 0));
    let pets = specification(&folder, "pets.yaml", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[&shop_file, &bank_file]);
    wait(&mut rt, "the files", loaded);
    let shop_id = id(&rt.state, "Shop");
    send(&mut rt, Action::Select(shop_id));

    drop_on(&mut rt, vec![pets.clone()]);
    asked(&mut rt);
    // Dropped again while it is asked about: it is asked about once.
    drop_on(&mut rt, vec![pets.clone()]);
    pause(&mut rt);
    answer(&mut rt, None);
    pause(&mut rt);
    assert!(rt.file_dialog().is_none());
    assert_eq!(rt.state.workspace.selected, Some(shop_id));
    assert_eq!(names(&rt.state), ["Shop", "Bank"]);
    drop(rt);

    // The same when it is named on the command line.
    let mut rt = window(&data, &[&pets]);
    asked_to_save(&mut rt, "pets.json");
    answer(&mut rt, None);
    wait(&mut rt, "the files", loaded);
    assert_eq!(rt.state.workspace.selected, Some(id(&rt.state, "Shop")));
    assert_eq!(names(&rt.state), ["Shop", "Bank"]);
}

#[test]
fn open_takes_a_specification_too() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yml", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);

    click(&mut rt, "button", "Open a file…");
    let (_, options) = rt.file_dialog().expect("the Open dialog");
    let extensions = &options.filters[0].1;
    for extension in ["json", "yaml", "yml"] {
        assert!(extensions.iter().any(|e| e == extension), "{extension}");
    }
    rt.resolve_file_dialog_files(Some(vec![pets]))
        .expect("open");
    step(&mut rt);
    asked_to_save(&mut rt, "pets.json");
    assert!(rt.state.workspace.environments.is_empty());
}

#[test]
fn a_specification_waits_for_an_open_file_dialog() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yaml", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);

    click(&mut rt, "button", "Open a file…");
    drop_on(&mut rt, vec![pets]);
    wait(&mut rt, "the word", |w| w.workspace.note.is_some());
    let note = rt.state.workspace.note.as_ref().expect("a note");
    assert_eq!(
        note.words,
        "pets.yaml waits until the open file dialog is closed"
    );
    assert_eq!(asked(&mut rt).0, "Open Environment Files");
    rt.resolve_file_dialog_files(None).expect("closed");
    step(&mut rt);
    asked_to_save(&mut rt, "pets.json");
}

const NOT_USED: &str =
    "was not used, because something changed in Mockaw while the file dialog was open.";

/// Two Environments, whose Responses send a file.
fn shop_and_bank(data: &Folder, folder: &Folder) -> Runtime<Window> {
    let file = |name: &str| {
        let mut environment = shop(name, 0);
        environment["routes"][0]["responses"][0]["bodyType"] = json!("FILE");
        folder.environment(&format!("{}.json", name.to_lowercase()), &environment)
    };
    let mut rt = window(data, &[&file("Shop"), &file("Bank")]);
    wait(&mut rt, "the files", loaded);
    select(&mut rt, "Shop");
    rt
}

/// Goes to an Environment and its Route.
fn select(rt: &mut Runtime<Window>, name: &str) {
    let id = id(&rt.state, name);
    send(rt, Action::Select(id));
    show_route(rt);
}

fn from_menu_of(rt: &mut Runtime<Window>, button: &str, choice: &str) {
    click(rt, "button", button);
    click(rt, "menuitem", choice);
}

fn body_path(window: &Window, name: &str) -> String {
    let environment = &named(window, name).document().expect("loaded").environment;
    environment.routes[0].responses[0].file_path.clone()
}

#[test]
fn a_late_specification_does_not_go_into_the_dialog_of_another_environment() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yaml", "Pets");
    let data = Folder::new();
    let mut rt = shop_and_bank(&data, &folder);
    let reimport = |rt: &mut Runtime<Window>, name: &str| {
        from_menu_of(rt, &format!("Actions for {name}"), "Reimport OpenAPI…");
    };
    let others: [fn(&mut Runtime<Window>); 3] = [
        |rt| from_menu_of(rt, "Actions for Bank", "Reimport OpenAPI…"),
        |rt| from_menu_of(rt, "Import", "OpenAPI from a URL…"),
        |_| {},
    ];
    for (told, open_another) in (1..).zip(others) {
        reimport(&mut rt, "Shop");
        click(&mut rt, "button", "Choose file…");
        assert_eq!(asked(&mut rt).0, "Reimport an OpenAPI Specification");
        click(&mut rt, "button", "Cancel");
        open_another(&mut rt);
        answer(&mut rt, Some(pets.clone()));

        let text = shown(&rt);
        assert!(!text.contains("pets.yaml"), "Shop's file is used: {text}");
        let messages = &rt.state.workspace.messages;
        assert_eq!(messages.len(), told, "{messages:?}");
        assert!(messages[told - 1].ends_with(NOT_USED), "{messages:?}");
        if told < 3 {
            click(&mut rt, "button", "Cancel");
        }
    }

    reimport(&mut rt, "Shop");
    click(&mut rt, "button", "Choose file…");
    answer(&mut rt, Some(pets));
    assert!(shown(&rt).contains("pets.yaml"));
}

#[test]
fn a_late_path_is_not_put_on_what_was_selected_since() {
    let folder = Folder::new();
    let data = Folder::new();
    let mut rt = shop_and_bank(&data, &folder);
    click(&mut rt, "button", "Browse for the file path");
    select(&mut rt, "Bank");
    answer(&mut rt, Some(folder.0.join("body.txt")));
    for name in ["Shop", "Bank"] {
        assert_eq!(body_path(&rt.state, name), "", "{name}");
    }
    assert!(shown(&rt).contains(NOT_USED));

    click(&mut rt, "button", "Browse for the file path");
    answer(&mut rt, Some(folder.0.join("body.txt")));
    assert!(body_path(&rt.state, "Bank").ends_with("body.txt"));
    assert_eq!(rt.state.workspace.messages.len(), 1);

    // Also in the same Environment, and if it was not the user who changed what is shown.
    wait(&mut rt, "the save", |w| !named(w, "Bank").save.dirty());
    click(&mut rt, "button", "Browse for the file path");
    let mut other = shop("Bank", 0);
    other["routes"][0]["uuid"] = json!("22222222-2222-4222-8222-222222222222");
    folder.environment("bank.json", &other);
    wait(&mut rt, "the reload", |w| {
        let document = named(w, "Bank").document();
        document.is_some_and(|d| d.environment.routes[0].uuid.starts_with('2'))
    });
    answer(&mut rt, Some(folder.0.join("other.txt")));
    assert_eq!(body_path(&rt.state, "Bank"), "");
    assert_eq!(rt.state.workspace.messages.len(), 2);
}

#[test]
fn a_late_mockoon_folder_does_not_bring_back_a_dismissed_offer() {
    let folder = Folder::new();
    let theirs = mockoon(&folder);
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    let offered = |w: &Window| w.workspace.offer.as_ref().is_some_and(|o| !o.searching);

    click(&mut rt, "button", "Copy from Mockoon…");
    wait(&mut rt, "the offer", offered);
    click(&mut rt, "button", "Choose folder…");
    click(&mut rt, "button", "Not now");
    answer(&mut rt, Some(theirs.clone()));
    pause(&mut rt);
    assert!(rt.state.workspace.offer.is_none());
    let text = shown(&rt);
    assert!(text.contains(&format!("The folder you chose {NOT_USED}")));

    click(&mut rt, "button", "Copy from Mockoon…");
    wait(&mut rt, "the offer", offered);
    click(&mut rt, "button", "Choose folder…");
    answer(&mut rt, Some(theirs));
    wait(&mut rt, "Mockoon's Environments", |w| {
        let offer = w.workspace.offer.as_ref();
        offer.is_some_and(|o| !o.candidates.is_empty())
    });
}

#[test]
fn a_late_answer_is_taken_where_it_says_itself_what_it_is_for() {
    let folder = Folder::new();
    let data = Folder::new();
    let mut rt = shop_and_bank(&data, &folder);
    let export = folder.0.join("export.yaml");
    from_menu_of(&mut rt, "Actions for Shop", "Export as OpenAPI (YAML)…");
    select(&mut rt, "Bank");
    answer(&mut rt, Some(export.clone()));
    wait(&mut rt, "the export", |_| export.exists());
    let written = fs::read_to_string(&export).expect("the export");
    assert!(written.contains("Shop"), "{written}");

    click(&mut rt, "button", "Settings");
    click(&mut rt, "button", "Choose the folder for new Environments");
    click(&mut rt, "button", "Close");
    answer(&mut rt, Some(folder.0.clone()));
    let chosen = &rt.state.workspace.settings.storage_folder;
    assert_eq!(chosen.as_ref(), Some(&folder.0));
    assert_eq!(rt.state.workspace.messages, [""; 0]);
}

#[test]
fn a_late_file_for_an_environment_closed_since_is_not_used_and_this_is_said() {
    for choice in ["Duplicate…", "Export as OpenAPI (YAML)…"] {
        let folder = Folder::new();
        let data = Folder::new();
        let mut rt = shop_and_bank(&data, &folder);
        from_menu_of(&mut rt, "Actions for Shop", choice);
        from_menu_of(&mut rt, "Actions for Shop", "Close");
        assert_eq!(names(&rt.state), ["Bank"]);
        let chosen = folder.0.join("chosen");
        answer(&mut rt, Some(chosen.clone()));
        pause(&mut rt);
        let problem = format!("The file you chose {NOT_USED}");
        assert_eq!(rt.state.workspace.messages, [problem], "{choice}");
        assert!(!chosen.exists(), "{choice}");
        assert_eq!(names(&rt.state), ["Bank"]);
    }
}

/// A question for a file: how it is asked, its title, and the way round it.
type Question = (fn(&mut Runtime<Window>), &'static str, &'static str);

const QUESTIONS: [Question; 10] = [
    (
        |rt| from_menu_of(rt, "Add", "Open a file…"),
        "Open Environment Files",
        " You can drop files on this window.",
    ),
    (
        |rt| from_menu_of(rt, "Add", "New Environment…"),
        "New Environment",
        "",
    ),
    (
        |rt| from_menu_of(rt, "Actions for Shop", "Duplicate…"),
        "Save a Copy",
        "",
    ),
    (
        |rt| from_menu_of(rt, "Actions for Shop", "Export as OpenAPI (JSON)…"),
        "Export as OpenAPI",
        " If the mockaw command is installed, you can run `mockaw export --input environment.json \
         --output openapi.json` with your file names.",
    ),
    (
        |rt| from_menu_of(rt, "Actions for Shop", "Export as OpenAPI (YAML)…"),
        "Export as OpenAPI",
        " If the mockaw command is installed, you can run `mockaw export --input environment.json \
         --output openapi.yaml --format yaml` with your file names.",
    ),
    (
        |rt| from_menu_of(rt, "Import", "OpenAPI…"),
        "Import an OpenAPI Specification",
        " You can drop the file on this window, or import it from a URL.",
    ),
    (
        |rt| {
            from_menu_of(rt, "Import", "Copy from Mockoon…");
            click(rt, "button", "Choose folder…");
        },
        "Mockoon's Data Folder",
        "",
    ),
    (
        |rt| {
            from_menu_of(rt, "Actions for Shop", "Reimport OpenAPI…");
            click(rt, "button", "Choose file…");
        },
        "Reimport an OpenAPI Specification",
        " You can type the path or a URL.",
    ),
    (
        |rt| {
            click(rt, "button", "Settings");
            click(rt, "button", "Choose the folder for new Environments");
        },
        "Folder for New Environments",
        "",
    ),
    (
        |rt| click(rt, "button", "Browse for the file path"),
        "Choose the file path",
        " You can type the path.",
    ),
];

#[test]
fn a_cancelled_question_changes_nothing_and_one_that_cannot_be_shown_is_explained() {
    for (ask, title, way_round) in QUESTIONS {
        let folder = Folder::new();
        let data = Folder::new();
        let mut rt = shop_and_bank(&data, &folder);
        ask(&mut rt);
        assert_eq!(asked(&mut rt).0, title);
        let before = shown(&rt);
        answer(&mut rt, None);
        assert_eq!(shown(&rt), before, "{title}");
        assert!(rt.state.workspace.messages.is_empty(), "{title}");
        drop(rt);

        let mut rt = shop_and_bank(&data, &folder);
        ask(&mut rt);
        assert_eq!(asked(&mut rt).0, title);
        rt.refuse_file_dialog("no portal");
        step(&mut rt);
        let problem = format!("Cannot show the file dialog: no portal.{way_round}");
        assert_eq!(rt.state.workspace.messages, [problem], "{title}");
        assert_eq!(names(&rt.state), ["Shop", "Bank"]);
    }
}

#[test]
fn an_import_whose_question_cannot_be_shown_leaves_the_next_one_its_turn() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yaml", "Pets");
    let cars = specification(&folder, "cars.yaml", "Cars");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    drop_on(&mut rt, vec![pets]);
    asked_to_save(&mut rt, "pets.json");
    drop_on(&mut rt, vec![cars]);
    pause(&mut rt);
    rt.refuse_file_dialog("no portal");
    step(&mut rt);
    let problem = "Cannot show the file dialog: no portal. If the mockaw command is installed, \
                   you can run `mockaw import --input openapi.yaml --output environment.json` \
                   with your file names.";
    assert_eq!(rt.state.workspace.messages, [problem]);
    asked_to_save(&mut rt, "cars.json");
}

#[test]
fn a_question_while_a_file_dialog_is_open_is_no_failure() {
    let folder = Folder::new();
    let data = Folder::new();
    let mut rt = shop_and_bank(&data, &folder);
    from_menu_of(&mut rt, "Add", "Open a file…");
    click(&mut rt, "button", "Browse for the file path");
    assert_eq!(asked(&mut rt).0, "Open Environment Files");
    assert_eq!(rt.state.workspace.messages, [""; 0]);
    assert!(noted("Close the open file dialog first")(&rt.state));
}

#[test]
fn a_drag_over_a_dialog_of_the_app_is_told_that_it_has_to_wait() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.yaml", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    rt.drag_files(vec![pets.clone()], Some((600.0, 300.0)));
    step(&mut rt);
    assert!(rt.state.workspace.note.is_none());
    rt.drag_files_leave();
    step(&mut rt);

    click(&mut rt, "button", "Settings");
    step(&mut rt);
    rt.drag_files(vec![pets], Some((600.0, 300.0)));
    step(&mut rt);
    assert!(shown(&rt).contains("Close the dialog before you drop files"));
}

/// Answers one request with `status` and `body` once the sender is told to.
fn held(status: &'static str, body: &'static str) -> (String, Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("an address");
    let (release, released) = channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        let mut request = [0; 1024];
        drop(stream.read(&mut request));
        released.recv().expect("the release");
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        drop(stream.write_all(format!("{head}{body}").as_bytes()));
    });
    (format!("http://{address}/pets.yaml"), release)
}

/// A specification whose import takes until the sender is told to answer what it refers to.
fn slow_specification(folder: &Folder, status: &'static str) -> (PathBuf, Sender<()>) {
    let (url, release) = held(status, "type: string");
    let content =
        format!("content: {{ application/json: {{ schema: {{ $ref: '{url}' }} }} }}, description");
    let path = folder.0.join("openapi.yaml");
    let text = PETS
        .replace("Pets", "Slow")
        .replace("description", &content);
    fs::write(&path, text).expect("a specification");
    (path, release)
}

fn noted(words: &'static str) -> impl Fn(&Window) -> bool {
    move |window| {
        let note = window.workspace.note.as_ref();
        note.is_some_and(|note| note.words == words)
    }
}

#[test]
fn the_next_question_waits_until_the_running_import_is_done() {
    let folder = Folder::new();
    let (slow, release) = slow_specification(&folder, "200 OK");
    // Both suggest `openapi.json`.
    let other = Folder::new();
    let fast = specification(&other, "openapi.yaml", "Fast");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    drop_on(&mut rt, vec![slow]);
    asked(&mut rt);
    drop_on(&mut rt, vec![fast]);
    pause(&mut rt);

    let into = folder.0.join("openapi.json");
    answer(&mut rt, Some(into.clone()));
    pause(&mut rt);
    assert!(rt.file_dialog().is_none(), "asked while the import runs");
    wait(
        &mut rt,
        "the word",
        noted("openapi.yaml waits until the running import is done"),
    );

    release.send(()).expect("a waiting server");
    asked_to_save(&mut rt, "openapi.json");
    // The first file is there now, so the system asks before replacing it, and Mockaw refuses a
    // file that is open.
    answer(&mut rt, Some(into.clone()));
    wait(&mut rt, "the refusal", |w| !w.workspace.messages.is_empty());
    assert!(shown(&rt).contains("is already open"));
    wait(&mut rt, "the first", loaded);
    assert_eq!(names(&rt.state), ["Slow"]);
    let saved = Environment::open(&into).expect("the file").environment;
    assert_eq!(saved.name, "Slow");
}

#[test]
fn an_import_from_the_menu_waits_for_a_running_one_that_may_fail() {
    let folder = Folder::new();
    let (slow, release) = slow_specification(&folder, "500 Internal Server Error");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    drop_on(&mut rt, vec![slow]);
    asked(&mut rt);
    answer(&mut rt, Some(folder.0.join("openapi.json")));

    let (url, serve) = held("200 OK", PETS);
    serve.send(()).expect("a waiting server");
    click(&mut rt, "button", "Import");
    rt.click_by_role("menuitem", "OpenAPI from a URL…");
    step(&mut rt);
    type_text(&mut rt, &url);
    click(&mut rt, "button", "Import…");
    pause(&mut rt);
    assert!(rt.file_dialog().is_none(), "asked while the import runs");

    release.send(()).expect("a waiting server");
    asked_to_save(&mut rt, "pets.json");
    assert!(shown(&rt).contains("Cannot import"));
    answer(&mut rt, Some(folder.0.join("pets.json")));
    wait(&mut rt, "the import", |w| {
        !w.workspace.environments.is_empty() && loaded(w)
    });
    assert_eq!(names(&rt.state), ["Pets"]);
}

/// A specification with a status code that the import cannot take over.
const LOSSY: &str = "openapi: 3.0.0\n\
    info: { title: Lossy, version: '1' }\n\
    paths:\n  /pets:\n    get:\n      responses:\n        '200': { description: fine }\n        \
    2XX: { description: also fine }\n";

const LEFT_OUT: &str = "status code(s) that are not a number left out";

#[test]
fn an_import_says_what_it_left_out() {
    let folder = Folder::new();
    let lossy = folder.0.join("lossy.yaml");
    fs::write(&lossy, LOSSY).expect("a specification");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);

    drop_on(&mut rt, vec![lossy]);
    asked(&mut rt);
    answer(&mut rt, Some(folder.0.join("lossy.json")));
    wait(&mut rt, "the import", loaded);
    assert_eq!(names(&rt.state), ["Lossy"]);
    let shown = shown(&rt);
    assert!(
        shown.contains(LEFT_OUT),
        "{:#?}\n{shown}",
        rt.state.workspace
    );
}

#[test]
fn a_specification_is_not_written_over_by_its_own_import() {
    let folder = Folder::new();
    let pets = specification(&folder, "pets.json", "Pets");
    let data = Folder::new();
    let mut rt = window(&data, &[]);
    pause(&mut rt);

    drop_on(&mut rt, vec![pets.clone()]);
    asked(&mut rt);
    answer(&mut rt, Some(pets.clone()));
    wait(&mut rt, "the refusal", |w| !w.workspace.messages.is_empty());
    assert!(shown(&rt).contains("would replace the specification"));
    assert_eq!(fs::read_to_string(&pets).expect("the file"), PETS);
    assert!(rt.state.workspace.environments.is_empty());
}

#[test]
fn what_a_newer_version_remembers_stays_in_the_list() {
    let folder = Folder::new();
    let (mut rt, _) = shop_window(&folder);
    let list = folder.0.join("environments.json");
    let read = || serde_json::from_str::<Value>(&fs::read_to_string(&list).ok()?).ok();
    wait(&mut rt, "the list", |_| read().is_some());
    drop(rt);
    let mut newer = read().expect("the list");
    newer["pinned"] = json!({ "first": [1, 2] });
    fs::write(&list, newer.to_string()).expect("written");

    let mut rt = window(&folder, &[]);
    wait(&mut rt, "the file", loaded);
    send(&mut rt, Action::Show(View::Data));
    wait(&mut rt, "the save", |_| {
        read().is_some_and(|list| list["view"] == "Data")
    });
    assert_eq!(read().expect("the list")["pinned"], newer["pinned"]);
}

#[test]
fn the_selection_the_view_and_the_column_widths_are_remembered() {
    let folder = Folder::new();
    let shop_file = folder.environment("shop.json", &shop("Shop", 0));
    let mut bank = shop("Bank", 0);
    bank["uuid"] = json!("bbbbbbbb-0000-4000-8000-000000000001");
    let bank_file = folder.environment("bank.json", &bank);
    let data = Folder::new();
    let mut rt = window(&data, &[&shop_file, &bank_file]);
    wait(&mut rt, "the files", loaded);
    let bank_id = id(&rt.state, "Bank");
    send(&mut rt, Action::Select(bank_id));
    send(&mut rt, Action::Show(View::Data));
    let columns = Columns {
        environments: 300.0,
        list: 240.0,
    };
    send(&mut rt, Action::Resize(columns));
    let list = data.0.join("environments.json");
    wait(&mut rt, "the list", |_| {
        fs::read_to_string(&list).is_ok_and(|text| text.contains("240.0"))
    });
    drop(rt);

    let mut rt = window(&data, &[]);
    wait(&mut rt, "the files", loaded);
    let workspace = &rt.state.workspace;
    assert_eq!(workspace.selected, Some(id(&rt.state, "Bank")));
    assert_eq!(workspace.view, View::Data);
    assert_eq!(workspace.columns, columns);
}

#[test]
fn writing_a_deleted_file_again_does_not_replace_one_made_in_the_meantime() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let settings = Settings {
        watch: WatchMode::Off,
        ..rt.state.workspace.settings.clone()
    };
    send(&mut rt, Action::Prefer(Box::new(settings)));
    let theirs = with_body(&file, "made meanwhile");

    fs::remove_file(&file).expect("deleted");
    edit_name(&mut rt, "Mine");
    wait(&mut rt, "the notice", |w| {
        matches!(named(w, "Mine").disk, Some(Disk::Gone))
    });
    fs::write(&file, &theirs).expect("made again");
    click(&mut rt, "button", "Write the file again");
    wait(&mut rt, "the question", |w| {
        matches!(named(w, "Mine").disk, Some(Disk::Changed(..)))
    });
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);
}

#[test]
fn a_settings_file_broken_while_the_app_runs_is_not_written_over() {
    let data = Folder::new();
    let settings = data.0.join("settings.json");
    let mut rt = window(&data, &[]);
    pause(&mut rt);
    fs::write(&settings, "{ half").expect("broken by another program");

    let changed = Settings {
        theme: ThemeChoice::Dark,
        ..rt.state.workspace.settings.clone()
    };
    send(&mut rt, Action::Prefer(Box::new(changed)));
    wait(&mut rt, "the message", |w| !w.workspace.messages.is_empty());
    assert_eq!(fs::read_to_string(&settings).expect("the file"), "{ half");
}

#[test]
fn a_reload_keeps_the_shown_data_bucket() {
    let folder = Folder::new();
    let mut properties = shop("Shop", 0);
    let second = "dddddddd-0000-4000-8000-000000000002";
    properties["data"] = json!([
        { "uuid": "dddddddd-0000-4000-8000-000000000001", "id": "one1", "name": "one" },
        { "uuid": second, "id": "two2", "name": "two" },
    ]);
    let file = folder.environment("shop.json", &properties);
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    send(&mut rt, Action::SelectBucket(second.to_owned()));

    change(&file, "theirs");
    wait(&mut rt, "the reload", has_body("Shop", "theirs"));
    let document = named(&rt.state, "Shop").document().expect("loaded");
    assert_eq!(document.bucket.as_deref(), Some(second));
}

/// The write is held up in the queue: before it, the same task reads a pipe that gives nothing until
/// the test writes to it.
#[cfg(unix)]
#[test]
fn quitting_without_saving_leaves_the_queued_writes_undone() {
    use std::process::Command;

    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    stop_watching(&mut rt);
    let before = fs::read(&file).expect("the file");
    let mockoon = folder.0.join("mockoon");
    fs::create_dir(&mockoon).expect("a folder");
    let pipe = mockoon.join("settings.json");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo").success());
    let find = LibraryAction::FindMockoon(Some(mockoon));
    send(&mut rt, Action::Library(find));

    edit_name(&mut rt, "Mine");
    send(&mut rt, Action::Save(SaveAction::Quit));
    send(&mut rt, Action::Save(SaveAction::QuitWithoutSaving));
    // Written after the file, by the same task.
    let mut light = rt.state.workspace.settings.clone();
    light.theme = ThemeChoice::Light;
    send(&mut rt, Action::Prefer(Box::new(light)));
    pause(&mut rt);
    let settings = folder.0.join("settings.json");
    let written = || fs::read_to_string(&settings).is_ok_and(|text| text.contains("light"));
    assert!(!written(), "the writer is not held up");

    fs::write(&pipe, "{}").expect("fed");
    wait(&mut rt, "the writer", |_| written());
    assert_eq!(fs::read(&file).expect("the file"), before);
}

/// Nobody writes to the pipe, so who waits for it waits for ever.
#[cfg(unix)]
#[test]
fn a_pipe_in_the_place_of_a_file_holds_up_no_other_write() {
    use std::process::Command;

    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    pause(&mut rt);
    let pipe = folder.0.join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo").success());
    fs::rename(&pipe, &file).expect("in its place");
    // The watcher has it looked at.
    pause(&mut rt);

    edit_name(&mut rt, "Mine");
    let mut light = rt.state.workspace.settings.clone();
    light.theme = ThemeChoice::Light;
    send(&mut rt, Action::Prefer(Box::new(light)));
    let settings = folder.0.join("settings.json");
    // Not `wait`: the window would wait for the writer when it is dropped.
    for _ in 0..5 {
        pause(&mut rt);
    }
    let written = fs::read_to_string(&settings).is_ok_and(|text| text.contains("light"));
    if !written {
        std::mem::forget(rt);
        panic!("the writer is held up");
    }
    let problem = named(&rt.state, "Mine").save.problem.as_ref();
    assert_eq!(
        problem,
        Some(&Problem::Failed("it is not a file".to_owned()))
    );
}

#[test]
fn a_change_that_cannot_be_served_stops_the_mock_server_and_says_why() {
    let folder = Folder::new();
    let (mut rt, file) = shop_window(&folder);
    let shop_id = id(&rt.state, "Shop");
    send(&mut rt, Action::Server(ServerAction::Start(shop_id)));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let before = port(&rt.state, "Shop");
    let mut client = std::net::TcpStream::connect(("127.0.0.1", before)).expect("connects");
    let patience = Some(Duration::from_secs(5));
    client.set_read_timeout(patience).expect("a time limit");

    // Held to the end, so that the port stays in use.
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let busy = taken.local_addr().expect("an address").port();
    let mut theirs: Value = serde_json::from_str(&with_body(&file, "theirs")).expect("JSON");
    theirs["port"] = busy.into();
    fs::write(&file, theirs.to_string()).expect("their change");
    wait(&mut rt, "the failure", |w| {
        matches!(named(w, "Shop").server, Server::Failed(_))
    });

    // What was served before is not served again, as in Mockoon's app. Its port may be another
    // program's by now, so its connection tells that it is gone.
    let gone = match client.read(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
    };
    assert!(gone, "the old one still holds its connection");
    let reason = format!("Port {busy} is already in use");
    assert_eq!(
        named(&rt.state, "Shop").server,
        Server::Failed(reason.clone())
    );
    assert!(shown(&rt).contains(&reason));

    on_a_free_port(&mut rt);
    send(&mut rt, Action::Server(ServerAction::Start(shop_id)));
    wait(&mut rt, "the start", |w| {
        matches!(named(w, "Shop").server, Server::Running { .. })
    });
    let answer = get(port(&rt.state, "Shop"), "/hello").expect("an answer");
    assert!(answer.ends_with("theirs"), "{answer}");
    assert!(!shown(&rt).contains(&reason));
}

#[test]
fn a_file_that_opens_after_a_fix_is_saved_without_a_question() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let good = fs::read_to_string(&file).expect("the file");
    fs::write(&file, "{ half").expect("broken");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the failure", loaded);
    pause(&mut rt);
    fs::write(&file, good).expect("fixed");
    wait(&mut rt, "the file", |w| {
        w.workspace.environments[0].document().is_some()
    });
    pause(&mut rt);

    edit_name(&mut rt, "Mine");
    wait(&mut rt, "the save or a question", |w| {
        !named(w, "Mine").save.dirty() || named(w, "Mine").disk.is_some()
    });
    assert!(
        named(&rt.state, "Mine").disk.is_none(),
        "nothing changed it"
    );
}

#[test]
fn a_file_made_after_it_was_listed_is_not_written_over_once_changed() {
    let folder = Folder::new();
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let good = fs::read_to_string(&file).expect("the file");
    fs::remove_file(&file).expect("not there yet");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the failure", loaded);
    pause(&mut rt);
    fs::write(&file, good).expect("made");
    wait(&mut rt, "the file", |w| {
        w.workspace.environments[0].document().is_some()
    });
    pause(&mut rt);
    stop_watching(&mut rt);
    change(&file, "theirs");
    let theirs = fs::read_to_string(&file).expect("the file");

    edit_name(&mut rt, "Mine");
    wait(&mut rt, "the save or a question", |w| {
        !named(w, "Mine").save.dirty() || named(w, "Mine").disk.is_some()
    });
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);
}

/// Nobody tells the app of changes, so that only the next write can notice them.
fn stop_watching(rt: &mut Runtime<Window>) {
    let settings = Settings {
        watch: WatchMode::Off,
        ..rt.state.workspace.settings.clone()
    };
    send(rt, Action::Prefer(Box::new(settings)));
}

/// Waits until the first write of the new Environment `name` has failed.
fn first_write_fails(rt: &mut Runtime<Window>, name: &'static str) -> EnvironmentId {
    wait(rt, "the failure", |w| {
        matches!(named(w, name).save.problem, Some(Problem::Failed(_)))
    });
    id(&rt.state, name)
}

#[test]
fn a_file_made_after_the_first_write_failed_is_not_written_over() {
    let folder = Folder::new();
    let theirs = folder.environment("theirs.json", &shop("Theirs", 0));
    let theirs = fs::read_to_string(theirs).expect("the file");
    let mut rt = window(&folder, &[]);
    step(&mut rt);
    stop_watching(&mut rt);
    let file = folder.0.join("later/new.json");
    send(&mut rt, Action::Create(file.clone()));
    let new = first_write_fails(&mut rt, "New");

    fs::create_dir(folder.0.join("later")).expect("the folder");
    fs::write(&file, &theirs).expect("their file");
    send(&mut rt, Action::Save(SaveAction::Retry(new)));
    wait(&mut rt, "the save or a question", |w| {
        !named(w, "New").save.dirty() || named(w, "New").disk.is_some()
    });
    assert_eq!(fs::read_to_string(&file).expect("the file"), theirs);

    // Only the version the user was told of is written over.
    let newer = with_body(&file, "newer");
    fs::write(&file, &newer).expect("their change");
    send(&mut rt, Action::Disk(new, DiskAction::KeepMine));
    pause(&mut rt);
    assert_eq!(fs::read_to_string(&file).expect("the file"), newer);
    assert!(named(&rt.state, "New").disk.is_some());
    send(&mut rt, Action::Disk(new, DiskAction::KeepMine));
    wait(&mut rt, "the save", |w| !named(w, "New").save.dirty());
    let saved = Environment::open(&file).expect("the file").environment;
    assert_eq!(saved.name, "New");
}

#[test]
fn a_file_to_replace_that_goes_after_the_first_write_failed_is_written_again() {
    let folder = Folder::new();
    let file = folder.environment("new.json", &shop("Theirs", 0));
    let mut permissions = fs::metadata(&file).expect("the file").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).expect("read-only");
    let mut rt = window(&folder, &[]);
    step(&mut rt);
    stop_watching(&mut rt);
    send(&mut rt, Action::Create(file.clone()));
    let new = first_write_fails(&mut rt, "New");

    fs::rename(&file, folder.0.join("elsewhere.json")).expect("moved");
    send(&mut rt, Action::Save(SaveAction::Retry(new)));
    wait(&mut rt, "the save", |w| !named(w, "New").save.dirty());
    let saved = Environment::open(&file).expect("the file").environment;
    assert_eq!(saved.name, "New");
}

#[test]
fn the_dialog_of_all_repairs_does_not_come_back_by_itself() {
    let folder = Folder::new();
    let file = folder.0.join("shop.json");
    let broken = r#"{"lastMigration":33,"name":1,"port":"x","latency":"x","hostname":1,
        "endpointPrefix":1,"proxyMode":"x","cors":"x"}"#;
    fs::write(&file, broken).expect("a file");
    let fixed = fs::read_to_string(folder.environment("fixed.json", &shop("Shop", 0)));
    let fixed = fixed.expect("the file");
    let mut rt = window(&folder, &[&file]);
    wait(&mut rt, "the file", loaded);
    ui::tap(&mut rt, "show-repairs");
    assert!(rt.find_by_role("dialog", "Values replaced on open").is_ok());

    fs::write(&file, fixed).expect("their change");
    wait(&mut rt, "the reload", |w| {
        w.workspace.environments[0].repairs.is_empty()
    });
    step(&mut rt);
    fs::write(&file, broken).expect("their change");
    wait(&mut rt, "the second reload", |w| {
        !w.workspace.environments[0].repairs.is_empty()
    });
    step(&mut rt);
    assert!(
        rt.find_by_role("dialog", "Values replaced on open")
            .is_err(),
        "nobody asked for it again"
    );
}
