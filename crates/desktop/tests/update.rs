//! Updates of the app: how a copy was installed, and what the user sees when a signed update feed
//! is served on this computer. The keys are made while the tests run.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;
#[expect(dead_code, reason = "shared with the other tests")]
mod ui;

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::{fs, thread};

use common::{Folder, launch, shop, shown, wait};
use mockaw_desktop::state::{Install, Release, Server as MockServer, Step};
use mockaw_desktop::update::{DOWNLOADS, Machine, Source, install_of};
use mockaw_desktop::{Launch, Places, Window};
use rune::{Key, Mods, Runtime};
use rune_update::packaging::manifest::{
    Ed25519Keypair, ManifestBuildInput, TargetArtifactInput, build_and_sign_manifest,
    generate_keypair, sha256_checksum,
};
use ui::{click, press, step, type_text};

const TARGET: &str = if cfg!(target_os = "macos") {
    "darwin-aarch64"
} else if cfg!(windows) {
    "windows-x64-zst"
} else {
    "linux-x64-appimage"
};

/// The button while the version of [`NEWER`] waits.
const WAITS: &str = "Update to 999.0.0";

const PAYLOAD: &str = if cfg!(target_os = "linux") {
    "mockaw.AppImage"
} else {
    "mockaw.tar.zst"
};

/// What a server answers for one path: the body, and how much of it is sent.
type Answers = Arc<Mutex<HashMap<String, (Vec<u8>, usize)>>>;

struct Server {
    url: String,
    answers: Answers,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let (answers, asked) = (Answers::default(), Arc::new(Mutex::new(Vec::new())));
        let (served, log) = (Arc::clone(&answers), Arc::clone(&asked));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                drop(reader.read_line(&mut request));
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
                    header.clear();
                }
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let held = served.lock().unwrap_or_else(PoisonError::into_inner);
                let answer = held.get(&path).cloned();
                drop(held);
                log.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(path);
                let (status, body, sent) = match answer {
                    Some((body, sent)) => ("200 OK", body, sent),
                    None => ("404 Not UpdateFound", Vec::new(), 0),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let mut stream = &stream;
                drop(stream.write_all(reply.as_bytes()));
                drop(stream.write_all(body.get(..sent).unwrap_or(&body)));
            }
        });
        Self {
            url,
            answers,
            asked,
        }
    }

    fn put(&self, path: &str, body: Vec<u8>, sent: usize) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.insert(path.to_owned(), (body, sent));
    }

    fn asked_only_for(&self, path: &str) -> bool {
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.iter().all(|asked| asked == path)
    }

    fn asked(&self) -> usize {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// What a test changes about an otherwise good release.
#[derive(Clone, Copy)]
struct Offer<'a> {
    version: &'a str,
    target: &'a str,
    sequence: u64,
    notes: &'a str,
    /// Where the feed says the file is. Empty is where the server has it.
    url: &'a str,
}

const NEWER: Offer<'static> = Offer {
    version: "999.0.0",
    target: TARGET,
    sequence: 999_000_000,
    notes: "Faster starts.",
    url: "",
};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn publish(server: &Server, key: &Ed25519Keypair, offer: Offer<'_>, payload: &[u8]) {
    let here = format!("{}/{PAYLOAD}", server.url);
    let input = ManifestBuildInput {
        app: "mockaw".to_owned(),
        artifact: "desktop".to_owned(),
        channel: "stable".to_owned(),
        sequence: offer.sequence,
        version: offer.version.to_owned(),
        rollout_percent: 100,
        required: false,
        notes: Some(offer.notes.to_owned()),
        targets: vec![TargetArtifactInput {
            target_key: offer.target.to_owned(),
            url: if offer.url.is_empty() {
                here
            } else {
                offer.url.to_owned()
            },
            size: payload.len() as u64,
            checksum: sha256_checksum(payload),
            patches: Vec::new(),
        }],
    };
    let manifest = build_and_sign_manifest(&input, Some(key.secret_key())).expect("a manifest");
    let manifest = manifest.into_bytes();
    let all = manifest.len();
    server.put("/latest.json", manifest, all);
    server.put(&format!("/{PAYLOAD}"), payload.to_vec(), payload.len());
}

/// An installed copy that may replace itself, as this system lays one out.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn installed(folder: &Folder) -> PathBuf {
    // The test that runs itself again is told where the AppImage is.
    if let Some(file) = std::env::var_os("APPIMAGE") {
        return PathBuf::from(file);
    }
    let exe = if cfg!(target_os = "macos") {
        let contents = folder.0.join("Applications/Mockaw.app/Contents");
        fs::create_dir_all(&contents).expect("a folder");
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>\
             <key>CFBundleIdentifier</key><string>id.itsmeyaw.mockaw</string>\
             <key>CFBundleShortVersionString</key><string>{}</string>\
             <key>CFBundleExecutable</key><string>mockaw-desktop</string></dict></plist>",
            env!("CARGO_PKG_VERSION")
        );
        fs::write(contents.join("Info.plist"), plist).expect("a plist");
        contents.join("MacOS/mockaw-desktop")
    } else {
        folder.0.join("Mockaw/mockaw-desktop.exe")
    };
    fs::create_dir_all(exe.parent().expect("a parent")).expect("a folder");
    fs::write(&exe, "the installed version").expect("a program");
    exe
}

/// A copy installed in `folder` that gets updates from `server`.
fn source(folder: &Folder, server: &Server, key: &Ed25519Keypair, install: Install) -> Source {
    Source {
        public_key: key.public_key,
        feed: format!("{}/latest.json", server.url),
        payloads: format!("{}/", server.url),
        install,
        exe: installed(folder),
        downloads: Some(folder.0.join("data/downloads")),
    }
}

/// A window of such a copy.
fn window(
    folder: &Folder,
    server: &Server,
    key: &Ed25519Keypair,
    install: Install,
    files: &[&Path],
) -> Runtime<Window> {
    open(folder, source(folder, server, key, install), files)
}

fn open(folder: &Folder, source: Source, files: &[&Path]) -> Runtime<Window> {
    let places = Places {
        data: Some(folder.0.join("data")),
        mockoon: Vec::new(),
        update: Some(source),
    };
    let files = files.iter().map(|f| f.to_path_buf()).collect();
    let mut rt = launch(
        places,
        Launch {
            files,
            start: false,
        },
    );
    step(&mut rt);
    rt
}

fn settled(window: &Window) -> bool {
    !matches!(
        window.workspace.update.step,
        Step::Checking | Step::Downloading(..)
    )
}

/// Through the palette, because macOS has the menu item in its own menu bar.
fn ask(rt: &mut Runtime<Window>) {
    let cmd = Mods {
        cmd: true,
        ..Mods::NONE
    };
    press(rt, Key::Command('p'), cmd);
    type_text(rt, "check for updates");
    press(rt, Key::Enter, Mods::NONE);
}

fn check_now(rt: &mut Runtime<Window>) {
    ask(rt);
    wait(rt, "the check", settled);
}

fn available(window: &Window) -> bool {
    matches!(window.workspace.update.step, Step::Available(_))
}

fn failure(rt: &Runtime<Window>) -> &str {
    match &rt.state.workspace.update.step {
        Step::Failed(reason) => reason,
        _ => "",
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn key() -> Ed25519Keypair {
    generate_keypair().expect("a key")
}

#[test]
fn a_build_without_a_key_says_that_it_cannot_check() {
    let folder = Folder::new();
    let mut rt = common::window(&folder, &[]);
    step(&mut rt);
    ask(&mut rt);
    assert!(shown(&rt).contains("This build of Mockaw cannot check for updates."));
}

#[test]
fn a_new_version_is_told_of_at_the_start_with_its_notes() {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    publish(&server, &key, NEWER, b"new");
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "the check at start", available);
    let said = |rt: &mut Runtime<Window>| {
        let said = rt.take_announcements().into_iter();
        said.filter(|said| said.0 == "Mockaw 999.0.0 is available")
            .count()
    };
    assert_eq!(said(&mut rt), 1);
    assert!(!rt.state.workspace.update.open);

    click(&mut rt, "button", WAITS);
    let dialog = shown(&rt);
    assert!(dialog.contains("Faster starts."), "{dialog}");
    assert!(dialog.contains("Download update"), "{dialog}");
    // The button alone downloads nothing.
    assert_eq!(server.asked(), 1);

    // It still waits, and is not told of again, when a later check fails.
    click(&mut rt, "button", "Later");
    server.put("/latest.json", b"broken".to_vec(), 6);
    check_now(&mut rt);
    assert!(failure(&rt).starts_with("Cannot check for updates:"));
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.update(|_, tx| tx.focus("update-show", true));
    step(&mut rt);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert!(rt.state.workspace.update.open && available(&rt.state));
    assert_eq!(said(&mut rt), 0);
}

#[test]
fn the_app_asks_by_itself_at_most_once_a_day_and_not_when_that_is_off() {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    publish(&server, &key, NEWER, b"new");
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "the check at start", available);
    drop(rt);

    // A second start the same day still knows of it without asking.
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "what was found before", available);
    assert_eq!(server.asked(), 1);
    drop(rt);

    let data = folder.0.join("data");
    fs::write(data.join("settings.json"), r#"{"checkForUpdates": false}"#).expect("settings");
    fs::remove_file(data.join("update-check.json")).expect("the last check");
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    for _ in 0..30 {
        step(&mut rt);
        thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(rt.state.workspace.update.step, Step::Idle);
    assert_eq!(server.asked(), 1);
    // Asking by hand still works.
    check_now(&mut rt);
    assert!(available(&rt.state));
}

#[test]
fn a_broken_feed_is_silent_at_the_start_and_named_when_the_user_asks() {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "the check at start", |_| server.asked() == 1);
    for _ in 0..10 {
        step(&mut rt);
    }
    assert_eq!(rt.state.workspace.update.step, Step::Idle);
    assert_eq!(rt.state.workspace.messages, [] as [String; 0]);

    check_now(&mut rt);
    assert!(shown(&rt).contains("Cannot check for updates:"));
}

#[test]
fn an_install_of_another_tool_only_shows_how_to_update() {
    let cases = [
        (Install::Homebrew, "brew upgrade --cask mockaw"),
        (Install::Scoop, "scoop update mockaw"),
        (
            Install::Deb,
            "sudo apt install ./mockaw-desktop_999.0.0_amd64.deb",
        ),
        (Install::Manual, mockaw_desktop::update::RELEASES),
        (Install::Unwritable, mockaw_desktop::update::RELEASES),
    ];
    for (install, command) in cases {
        let (folder, server, key) = (Folder::new(), Server::new(), key());
        publish(&server, &key, NEWER, b"new");
        let mut rt = window(&folder, &server, &key, install, &[]);
        wait(&mut rt, "the check at start", available);
        click(&mut rt, "button", WAITS);
        let dialog = shown(&rt);
        assert!(dialog.contains(command), "{install:?}: {dialog}");
        assert!(!dialog.contains("Download update"), "{install:?}");
        assert!(!dialog.contains("Install and restart"), "{install:?}");
        if install == Install::Deb {
            assert!(
                dialog.contains(mockaw_desktop::update::RELEASES),
                "{dialog}"
            );
        }
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn bytes_of(exe: &Path) -> Vec<u8> {
    fs::read(exe).expect("the program")
}

/// Checks against a release that must be refused, and returns why.
fn refusal(offer: Offer<'_>, signed_by_another: bool) -> String {
    let (folder, server, trusted) = (Folder::new(), Server::new(), key());
    let other = key();
    let signer = if signed_by_another { &other } else { &trusted };
    publish(&server, signer, offer, b"new");
    let mut rt = window(&folder, &server, &trusted, Install::Itself, &[]);
    check_now(&mut rt);
    assert_eq!(bytes_of(&installed(&folder)), b"the installed version");
    assert!(!shown(&rt).contains("Download update"));
    failure(&rt).to_owned()
}

#[test]
fn an_update_with_a_bad_signature_is_refused() {
    let reason = refusal(NEWER, true);
    assert!(reason.starts_with("Cannot check for updates:"), "{reason}");
    assert!(reason.contains("signature"), "{reason}");
}

#[test]
fn an_older_version_is_refused() {
    let older = Offer {
        version: "0.0.1",
        ..NEWER
    };
    let reason = refusal(older, false);
    assert!(reason.contains("older than this one"), "{reason}");
}

#[test]
fn a_release_for_another_system_is_refused() {
    let other = Offer {
        target: "plan9-mips",
        ..NEWER
    };
    let reason = refusal(other, false);
    assert!(reason.contains("no download for this system"), "{reason}");
}

/// Checks a signed feed that names `url`, as the app that ships would. Returns why it is refused,
/// or nothing if the version is offered.
fn checked_as_shipped(url: &str) -> String {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    publish(&server, &key, Offer { url, ..NEWER }, b"new");
    let mut source = source(&folder, &server, &key, Install::Itself);
    DOWNLOADS.clone_into(&mut source.payloads);
    let mut rt = open(&folder, source, &[]);
    check_now(&mut rt);
    assert!(server.asked_only_for("/latest.json"));
    assert_eq!(available(&rt.state), failure(&rt).is_empty(), "{url}");
    failure(&rt).to_owned()
}

#[test]
fn a_download_from_outside_the_projects_releases_is_refused() {
    let ours = "https://github.com/itsmeyaw/mockaw/releases/download/";
    assert_eq!(DOWNLOADS, ours);
    assert_eq!(checked_as_shipped(&format!("{ours}v999.0.0/{PAYLOAD}")), "");

    let elsewhere = [
        "https://github.com/someone/mockaw/releases/download/v999.0.0/x",
        "https://github.com.example.com/itsmeyaw/mockaw/releases/download/v999.0.0/x",
        "https://example.com/x",
        "http://github.com/itsmeyaw/mockaw/releases/download/v999.0.0/x",
        "https://github.com/itsmeyaw/mockaw/releases/download/../../../../someone/x",
        "https://github.com/itsmeyaw/mockaw/releases/download/%2e%2e/%2e%2e/x",
        "",
    ];
    for url in elsewhere {
        let reason = checked_as_shipped(url);
        assert!(
            reason.starts_with("Cannot check for updates:"),
            "{url}: {reason}"
        );
    }
}

#[test]
fn release_notes_are_shown_as_plain_text_and_cut_when_long() {
    let markup = "[more](https://example.com) <a href=\"https://example.com\">here</a>";
    let long = format!("{markup} {}", "y".repeat(10_000));
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    publish(
        &server,
        &key,
        Offer {
            notes: &long,
            ..NEWER
        },
        b"new",
    );
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "the check at start", available);
    click(&mut rt, "button", WAITS);

    assert!(shown(&rt).contains("[more](https://example.com) <a href="));
    assert!(!rt.elements().iter().any(|e| e.role == "link"));
    let Step::Available(release) = &rt.state.workspace.update.step else {
        unreachable!("it was available");
    };
    let notes = release.notes.as_deref().unwrap_or_default();
    assert_eq!(notes.chars().count(), 4001);
    assert!(notes.ends_with("y…"));
}

/// Downloads a release whose file is not what the signed feed says, and returns why it was
/// refused. `send` bytes of `body` arrive.
fn refused_download(body: &[u8], send: usize) -> String {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    publish(&server, &key, NEWER, b"the new version, in full");
    server.put(&format!("/{PAYLOAD}"), body.to_vec(), send);
    let exe = installed(&folder);
    let before = bytes_of(&exe);
    let mut rt = window(&folder, &server, &key, Install::Itself, &[]);
    wait(&mut rt, "the check at start", available);
    click(&mut rt, "button", WAITS);
    click(&mut rt, "button", "Download update");
    wait(&mut rt, "the download", settled);
    assert_eq!(bytes_of(&exe), before);
    assert!(!shown(&rt).contains("Install and restart"));
    failure(&rt).to_owned()
}

#[test]
fn a_download_with_a_wrong_checksum_or_cut_short_is_refused() {
    // Only an AppImage that is running can replace itself on Linux, and it says which file it is
    // with a variable. A test cannot set one for itself, so it runs again with it.
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_none() {
        let folder = Folder::new();
        let file = folder.0.join("Mockaw.AppImage");
        fs::write(&file, "the installed version").expect("an AppImage");
        let test = std::env::current_exe().expect("this test");
        let done = std::process::Command::new(test)
            .args([
                "--exact",
                "a_download_with_a_wrong_checksum_or_cut_short_is_refused",
                "--nocapture",
            ])
            .env("APPIMAGE", &file)
            .output()
            .expect("the test again");
        assert!(done.status.success(), "{done:?}");
        return;
    }
    let same_length = b"the bad version, in full";
    let reason = refused_download(same_length, same_length.len());
    assert!(
        reason.starts_with("The update was not installed:"),
        "{reason}"
    );
    assert!(reason.contains("checksum"), "{reason}");

    let reason = refused_download(b"the new version, in full", 7);
    assert!(
        reason.starts_with("The update was not installed:"),
        "{reason}"
    );
}

#[test]
fn the_question_before_the_restart_names_what_stops() {
    let (folder, server, key) = (Folder::new(), Server::new(), key());
    let file = folder.environment("shop.json", &shop("Shop", 0));
    let mut rt = window(&folder, &server, &key, Install::Itself, &[&file]);
    wait(&mut rt, "the file", ui::loaded);
    step(&mut rt);
    click(&mut rt, "button", "Start");
    wait(&mut rt, "the start", |w| {
        matches!(common::named(w, "Shop").server, MockServer::Running { .. })
    });
    rt.state.workspace.update.step = Step::Ready(Release {
        version: "999.0.0".to_owned(),
        notes: None,
    });
    check_now(&mut rt);
    let dialog = shown(&rt);
    assert!(
        dialog.contains("These Mock Servers will stop: Shop."),
        "{dialog}"
    );
    assert!(dialog.contains("Install and restart"), "{dialog}");

    // One that is about to run stops too. One that does not run has nothing to lose.
    for (server, stops) in [(MockServer::Starting, true), (MockServer::Stopped, false)] {
        rt.update(|window, _| window.workspace.environments[0].server = server);
        step(&mut rt);
        assert_eq!(shown(&rt).contains("will stop: Shop."), stops);
    }
}

#[test]
fn how_a_copy_was_installed_is_told_from_where_it_is() {
    let folder = Folder::new();
    let root = &folder.0;
    let made = |path: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        fs::write(&path, "program").expect("a program");
        path
    };
    let brew = root.join("brew");
    fs::create_dir_all(brew.join("Caskroom/mockaw/1.0.0")).expect("a cask");
    let without = root.join("no-brew");

    let of = |os: &str, exe: &Path, appimage: Option<&Path>, homebrew: &Path, setup: bool| {
        install_of(Machine {
            os,
            exe,
            appimage,
            homebrew: &[homebrew],
            installed_by_setup: setup,
        })
    };
    let mac = "Applications/Mockaw.app/Contents/MacOS/mockaw-desktop";
    let app = made(mac);
    assert_eq!(of("macos", &app, None, &without, false), Install::Itself);
    assert_eq!(of("macos", &app, None, &brew, false), Install::Homebrew);
    let elsewhere = made("Tools/Mockaw.app/Contents/MacOS/mockaw-desktop");
    assert_eq!(of("macos", &elsewhere, None, &brew, false), Install::Itself);
    let translocated = made("AppTranslocation/x/d/Mockaw.app/Contents/MacOS/mockaw-desktop");
    let found = of("macos", &translocated, None, &without, false);
    assert_eq!(found, Install::Unwritable);

    let scoop = made("scoop/apps/mockaw/1.0.0/mockaw-desktop.exe");
    let zip = made("Mockaw-1.0.0-windows-x64/mockaw-desktop.exe");
    assert_eq!(of("windows", &scoop, None, &without, false), Install::Scoop);
    assert_eq!(of("windows", &zip, None, &without, false), Install::Manual);
    assert_eq!(of("windows", &zip, None, &without, true), Install::Itself);

    let deb = Path::new("/usr/bin/mockaw-desktop");
    assert_eq!(of("linux", deb, None, &without, false), Install::Deb);
    let image = made("Downloads/Mockaw.AppImage");
    let mounted = Path::new("/tmp/.mount_Mockaw/usr/bin/mockaw-desktop");
    let found = of("linux", mounted, Some(&image), &without, false);
    assert_eq!(found, Install::Itself);
    let found = of("linux", &zip, None, &without, false);
    assert_eq!(found, Install::Manual);

    // A disk image is read-only, and so is a folder of another user.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let locked = made("Volumes/Mockaw/Mockaw.app/Contents/MacOS/mockaw-desktop");
        let image = made("locked/Mockaw.AppImage");
        let folders = [root.join("Volumes/Mockaw"), root.join("locked")];
        for folder in &folders {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).expect("read-only");
        }
        let app = of("macos", &locked, None, &without, false);
        let appimage = of("linux", mounted, Some(&image), &without, false);
        for folder in &folders {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).expect("writable");
        }
        assert_eq!(app, Install::Unwritable);
        assert_eq!(appimage, Install::Unwritable);
    }
}
