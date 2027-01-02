//! How terminals find the `mockaw` command.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;

use std::io;

use common::Folder;
use mockaw_desktop::terminal::{add_entry, add_once, forget_added, remove_entry};

const BIN: &str = r"C:\Users\ann\AppData\Local\Programs\Mockaw\bin";

#[test]
fn the_folder_is_added_after_the_other_entries_which_stay_as_they_are() {
    let tools = r"%USERPROFILE%\tools;C:\Program Files\x";
    for (path, added) in [
        (String::new(), BIN.to_owned()),
        (tools.to_owned(), format!("{tools};{BIN}")),
        // A Path that ends in `;` still does.
        (format!("{tools};"), format!("{tools};{BIN};")),
        (";".to_owned(), format!(";{BIN};")),
    ] {
        assert_eq!(add_entry(&path, BIN), Some(added), "{path}");
    }
}

#[test]
fn a_folder_that_is_there_is_not_added_again() {
    for path in [
        BIN.to_owned(),
        format!(r"C:\a;{BIN};C:\b"),
        BIN.to_uppercase(),
        format!(r"{BIN}\"),
        format!("\"{BIN}\""),
        format!("\"{}\\\"", BIN.to_lowercase()),
    ] {
        assert_eq!(add_entry(&path, BIN), None, "{path}");
    }
}

#[test]
fn the_folder_is_taken_out_wherever_it_is_and_nothing_else_is() {
    for (path, left) in [
        (BIN.to_owned(), String::new()),
        (format!(r"{BIN};%A%\x;C:\b"), r"%A%\x;C:\b".to_owned()),
        (format!(r"%A%\x;{BIN};C:\b"), r"%A%\x;C:\b".to_owned()),
        (format!(r"%A%\x;C:\b;{BIN}"), r"%A%\x;C:\b".to_owned()),
        // What another wrote stays: empty entries, quotes and a `;` between quotes.
        (format!(r#";"C:\a;b";;{BIN};"#), r#";"C:\a;b";;"#.to_owned()),
        (format!("\"{}\\\";C:\\b", BIN.to_uppercase()), r"C:\b".to_owned()),
    ] {
        assert_eq!(remove_entry(&path, BIN), Some(left), "{path}");
    }
    assert_eq!(remove_entry(r"C:\a;C:\b", BIN), None);
    assert_eq!(remove_entry("", BIN), None);
}

#[test]
fn adding_and_taking_out_gives_the_path_as_it_was() {
    for path in ["", ";", r"C:\a", r"C:\a;", r"%A%\x;;C:\b"] {
        let added = add_entry(path, BIN).expect("not there yet");
        assert_eq!(remove_entry(&added, BIN).as_deref(), Some(path), "{path}");
    }
}

#[test]
fn the_folder_is_added_once_and_again_only_after_it_was_forgotten() {
    let folder = Folder::new();
    let data = folder.0.join("data");
    let mut calls = 0;
    let mut start = |fails: bool| {
        add_once(&data, || {
            calls += 1;
            if fails {
                return Err(io::Error::other("refused"));
            }
            Ok(())
        })
    };
    // Tried again at the next start after it did not work, and never once it did.
    assert!(start(true).is_err());
    start(false).expect("added");
    start(false).expect("nothing to do");
    forget_added(&data).expect("forgotten");
    forget_added(&data).expect("nothing to forget");
    start(false).expect("added again");
    assert_eq!(calls, 3);
}

/// The registry, under a key of its own, and an update of a folder whose command runs.
#[cfg(windows)]
mod windows {
    use std::borrow::Cow;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use mockaw_desktop::terminal::windows::edit_path;
    use mockaw_desktop::terminal::{add_entry, remove_entry};
    use rune_update::windows::receipt::ApplyLog;
    use rune_update::windows::supervisor::publish_with_retry_for;
    use winreg::enums::{HKEY_CURRENT_USER, RegType};
    use winreg::{RegKey, RegValue};

    use super::BIN;
    use super::common::Folder;

    /// A key that stands for `Environment`, removed when dropped.
    struct Scratch(String, RegKey);

    impl Scratch {
        #[expect(clippy::expect_used, reason = "a test helper fails the test")]
        fn new(name: &str) -> Self {
            let path = format!(r"Software\MockawTest-{}-{name}", std::process::id());
            let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(&path)
                .expect("a key");
            Self(path, key)
        }

        #[expect(clippy::expect_used, reason = "a test helper fails the test")]
        fn set(&self, text: &str, vtype: RegType) {
            let units = text.encode_utf16().chain([0]);
            let bytes = Cow::Owned(units.flat_map(u16::to_le_bytes).collect());
            self.1
                .set_raw_value("Path", &RegValue { bytes, vtype })
                .expect("a value");
        }

        #[expect(clippy::expect_used, reason = "a test helper fails the test")]
        fn value(&self) -> (Vec<u8>, RegType) {
            let value = self.1.get_raw_value("Path").expect("a value");
            (value.bytes.into_owned(), value.vtype)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0));
        }
    }

    #[test]
    fn path_keeps_its_other_entries_byte_for_byte_and_its_type() {
        let key = Scratch::new("type");
        for vtype in [RegType::REG_EXPAND_SZ, RegType::REG_SZ] {
            key.set(r"%USERPROFILE%\tools;C:\b;", vtype.clone());
            let before = key.value();
            edit_path(&key.0, |path| add_entry(path, BIN)).expect("added");
            let (added, after) = key.value();
            assert_eq!(after, vtype);
            assert!(added.starts_with(&before.0[..before.0.len() - 2]));
            edit_path(&key.0, |path| remove_entry(path, BIN)).expect("taken out");
            assert_eq!(key.value(), before);
        }
    }

    #[test]
    fn a_path_is_made_where_there_is_none() {
        let key = Scratch::new("none");
        edit_path(&key.0, |path| add_entry(path, BIN)).expect("added");
        assert_eq!(key.value().1, RegType::REG_EXPAND_SZ);
    }

    #[test]
    fn a_path_that_is_not_a_text_is_left_as_it_is() {
        let key = Scratch::new("other");
        key.set(r"C:\a", RegType::REG_MULTI_SZ);
        let before = key.value();
        assert!(edit_path(&key.0, |path| add_entry(path, BIN)).is_err());
        assert_eq!(key.value(), before);
    }

    /// An install folder with an app and a command of these contents.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn install(root: &Path, app: &str, command: &Path) {
        fs::create_dir_all(root.join("bin")).expect("a folder");
        fs::write(root.join("mockaw-desktop.exe"), app).expect("an app");
        fs::copy(command, root.join(r"bin\mockaw.exe")).expect("a command");
    }

    /// What the helper of an update does, while a program of the install folder runs from it.
    #[test]
    fn an_update_is_placed_while_the_command_runs_from_the_install_folder() {
        let folder = Folder::new();
        let [root, staged, old] = ["App", "staged", "old"].map(|name| folder.0.join(name));
        let system = std::env::var_os("SystemRoot").expect("a Windows folder");
        let system = Path::new(&system).join("System32");
        // `cmd` waiting for its input stands for a running `mockaw start`.
        install(&root, "old", &system.join("cmd.exe"));
        install(&staged, "new", &system.join("whoami.exe"));
        let new = fs::read(staged.join(r"bin\mockaw.exe")).expect("the new command");
        let mut running = Command::new(root.join(r"bin\mockaw.exe"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("a running command");
        let log = ApplyLog::new(&folder.0);
        let exe = Some("mockaw-desktop.exe");

        let placed = publish_with_retry_for(&root, &staged, &old, exe, None, &log);
        let still_runs = running.try_wait().expect("its state").is_none();
        running.kill().expect("stopped");
        running.wait().expect("ended");

        assert!(placed.is_ok(), "{:?}", placed.map(drop));
        assert!(still_runs);
        assert_eq!(fs::read(root.join(r"bin\mockaw.exe")).ok(), Some(new));
        assert_eq!(
            fs::read_to_string(root.join("mockaw-desktop.exe")).ok().as_deref(),
            Some("new")
        );
    }
}
