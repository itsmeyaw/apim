//! Temporary folders, Environment Files and a headless window, shared by the desktop tests.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{fs, thread};

use mockaw_core::Environment;
use mockaw_desktop::state::{OpenEnvironment, Server};
use mockaw_desktop::{Launch, Places, Window};
use rune::memo::MemoVerifyMode;
use rune::{Env, Runtime};
use serde_json::{Value, json};

pub const SIZE: (f32, f32) = (1100.0, 720.0);

pub struct Folder(pub PathBuf);

impl Folder {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("mockaw-desktop-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(&path).expect("a temporary folder");
        Self(path)
    }

    /// Writes a complete Environment File from the properties that matter to a test.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    pub fn environment(&self, file: &str, properties: &Value) -> PathBuf {
        let path = self.0.join(file);
        let opened = Environment::parse_or_repair(&properties.to_string()).expect("an Environment");
        opened.environment.save(&path).expect("a saved file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// An Environment on a free port with one Route, `GET /hello`, that answers its name.
pub fn shop(name: &str, port: u16) -> Value {
    json!({
        "name": name,
        "hostname": "127.0.0.1",
        "port": port,
        "routes": [{
            "uuid": "11111111-1111-4111-8111-111111111111",
            "type": "http",
            "method": "get",
            "endpoint": "hello",
            "responses": [{ "body": name, "default": true }],
        }],
    })
}

/// A window that keeps its files in `data` and was asked to open `files`.
pub fn window(data: &Folder, files: &[&Path]) -> Runtime<Window> {
    window_beside(data, &[], files)
}

/// Like [`window`], on a computer where Mockoon keeps its data in the `mockoon` folders.
pub fn window_beside(data: &Folder, mockoon: &[&Path], files: &[&Path]) -> Runtime<Window> {
    let owned = |paths: &[&Path]| paths.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>();
    let files = owned(files);
    let places = Places {
        data: Some(data.0.clone()),
        mockoon: owned(mockoon),
        update: None,
    };
    launch(
        places,
        Launch {
            files,
            start: false,
        },
    )
}

/// A window that keeps its files in `data`, started with `launch`.
pub fn launch(places: Places, launch: Launch) -> Runtime<Window> {
    let app = mockaw_desktop::app(places, move || launch);
    let mut rt = app.headless_runtime(SIZE, Env::new(true, 1.0));
    // Whatever is kept from an earlier frame is built again as well, and the test fails where that
    // gives something else.
    rt.verify_memos(MemoVerifyMode::Strict { every: 1 });
    rt.frame(0.0);
    rt
}

/// Steps frames until `done`, which lets the background's results arrive.
#[expect(clippy::panic, reason = "a test helper fails the test")]
pub fn wait(rt: &mut Runtime<Window>, what: &str, done: impl Fn(&Window) -> bool) {
    for _ in 0..1000 {
        rt.frame(1.0 / 60.0);
        if done(&rt.state) {
            // One more frame, so that the tree shows what arrived.
            rt.frame(1.0 / 60.0);
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}: {:#?}", rt.state.workspace);
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
pub fn named<'a>(window: &'a Window, name: &str) -> &'a OpenEnvironment {
    window
        .workspace
        .environments
        .iter()
        .find(|e| e.name() == name)
        .unwrap_or_else(|| panic!("no Environment named {name}"))
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
pub fn port(window: &Window, name: &str) -> u16 {
    match named(window, name).server {
        Server::Running { port } => port,
        ref other => panic!("{name} is not running: {other:?}"),
    }
}

/// All text the window shows.
pub fn shown(rt: &Runtime<Window>) -> String {
    rt.accessibility_json().to_string()
}

/// The answer to `GET path`, headers and all.
pub fn get(port: u16, path: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}
