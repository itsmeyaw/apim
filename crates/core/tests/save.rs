//! Saving must never leave a half written or missing file, nor write over what another program wrote.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mockaw_core::{Environment, KnownFiles, MISSING, replace_file_with};

/// An empty directory that is removed again.
struct Directory(PathBuf);

impl Directory {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if path.exists() {
            fs::remove_dir_all(&path).expect("clean");
        }
        fs::create_dir_all(&path).expect("create");
        Self(path)
    }

    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .expect("read")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("name")
            })
            .collect();
        names.sort();
        names
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn full() -> Environment {
    Environment::parse(include_str!("data/full.json"))
        .expect("opens")
        .environment
}

#[test]
fn a_saved_file_opens_as_the_same_environment() {
    let directory = Directory::new("save-new");
    let path = directory.0.join("env.json");

    full().save(&path).expect("saves");

    assert_eq!(
        fs::read_to_string(&path).expect("read"),
        include_str!("data/full.json")
    );
    assert_eq!(Environment::open(&path).expect("opens").environment, full());
    assert_eq!(directory.names(), ["env.json"]);
}

#[test]
fn a_file_is_replaced_only_when_all_of_it_was_written() {
    let directory = Directory::new("save-written");
    let path = directory.0.join("file");
    fs::write(&path, "old").expect("write");

    let failed = replace_file_with(&path, false, |out| {
        out.write_all(&vec![b'x'; 100_000])?;
        Err(io::Error::other("stopped"))
    });

    assert_eq!(
        failed.map_err(|error| error.to_string()),
        Err("stopped".to_owned())
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), "old");
    assert_eq!(directory.names(), ["file"]);

    replace_file_with(&path, false, |out| out.write_all(b"new")).expect("written");

    assert_eq!(fs::read_to_string(&path).expect("read"), "new");
    assert_eq!(directory.names(), ["file"]);
}

#[test]
fn opening_a_missing_file_says_so() {
    let error = Environment::open(Path::new("/nonexistent/env.json")).expect_err("fails");

    assert!(
        error.to_string().starts_with("cannot read the file: "),
        "{error}"
    );
}

/// Saves `content` with nothing against it. Whether it was written.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn save(known: &KnownFiles, path: &Path, content: &str) -> bool {
    let saved = known.save(path, content.as_bytes(), || Ok(true));
    saved.expect("no error")
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn text(path: &Path) -> String {
    fs::read_to_string(path).expect("read")
}

#[test]
fn a_file_is_saved_while_it_holds_what_was_last_read_or_written() {
    let directory = Directory::new("known-same");
    let path = directory.0.join("env.json");
    let known = KnownFiles::default();
    fs::write(&path, "read").expect("write");
    known.remember(&path, b"read");

    assert!(save(&known, &path, "first"));
    assert!(save(&known, &path, "second"));

    assert_eq!(text(&path), "second");
}

#[test]
fn a_file_that_changed_is_not_written_over_until_that_version_is_expected() {
    let directory = Directory::new("known-changed");
    let path = directory.0.join("env.json");
    let known = KnownFiles::default();
    known.remember(&path, b"read");
    fs::write(&path, "them").expect("write");

    assert!(!save(&known, &path, "mine"));
    assert!(!save(&known, &path, "mine"), "a refusal changes nothing");
    assert_eq!(text(&path), "them");

    known.accept(&path).expect("looked at");
    fs::write(&path, "newer").expect("write");
    assert!(!save(&known, &path, "mine"));
    assert_eq!(text(&path), "newer");

    known.accept(&path).expect("looked at");
    assert!(save(&known, &path, "mine"));
    assert_eq!(text(&path), "mine");
    assert_eq!(directory.names(), ["env.json"]);
}

#[test]
fn a_deleted_file_is_written_only_where_none_is_expected() {
    let directory = Directory::new("known-deleted");
    let path = directory.0.join("env.json");
    let known = KnownFiles::default();
    known.remember(&path, b"read");

    assert!(!save(&known, &path, "mine"));
    assert!(!path.exists());

    known.expect(&path, MISSING);
    fs::write(&path, "made again").expect("write");
    assert!(!save(&known, &path, "mine"));
    assert_eq!(text(&path), "made again");

    fs::remove_file(&path).expect("remove");
    assert!(save(&known, &path, "mine"));
    assert_eq!(text(&path), "mine");
}

#[test]
fn a_file_that_went_with_its_folder_is_gone_and_not_a_failure() {
    let directory = Directory::new("known-folder-gone");
    let path = directory.0.join("gone/env.json");
    let known = KnownFiles::default();
    known.remember(&path, b"read");

    assert!(!save(&known, &path, "mine"));
}

#[test]
fn a_file_of_which_nothing_is_known_is_not_written_over() {
    let directory = Directory::new("known-nothing");
    let path = directory.0.join("env.json");
    let known = KnownFiles::default();

    assert!(save(&known, &path, "new"));
    known.forget(&path);
    assert!(!save(&known, &path, "mine"));

    assert_eq!(text(&path), "new");
}

#[test]
fn a_file_is_looked_at_again_just_before_it_is_replaced() {
    let directory = Directory::new("known-meanwhile");
    let path = directory.0.join("env.json");
    let known = KnownFiles::default();
    fs::write(&path, "read").expect("write");
    known.remember(&path, b"read");
    let asked = Cell::new(0);

    // Another program writes, or the write is given up, while the new content is being written.
    let changed = known.save(&path, b"mine", || {
        asked.set(asked.get() + 1);
        if asked.get() == 2 {
            fs::write(&path, "them")?;
        }
        Ok(true)
    });
    assert!(!changed.expect("no error"));
    assert_eq!(text(&path), "them");

    known.accept(&path).expect("looked at");
    asked.set(0);
    let unwanted = known.save(&path, b"mine", || {
        asked.set(asked.get() + 1);
        Ok(asked.get() < 2)
    });
    assert!(!unwanted.expect("no error"));
    assert_eq!(text(&path), "them");
    assert_eq!(directory.names(), ["env.json"]);
}

#[test]
fn a_save_that_fails_leaves_what_is_known() {
    let directory = Directory::new("known-failure");
    let path = directory.0.join("later/env.json");
    let known = KnownFiles::default();
    let failed = known.save(&path, b"mine", || Ok(true));
    failed.expect_err("there is no folder");

    fs::create_dir(directory.0.join("later")).expect("create");
    fs::write(&path, "them").expect("write");

    assert!(!save(&known, &path, "mine"));
    assert_eq!(text(&path), "them");
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    #[test]
    fn overwriting_keeps_the_permissions() {
        let directory = Directory::new("save-permissions");
        let path = directory.0.join("env.json");
        fs::write(&path, "old").expect("write");
        chmod(&path, 0o640);

        full().save(&path).expect("saves");

        assert_eq!(mode(&path), 0o640);
        assert_eq!(
            fs::read_to_string(&path).expect("read"),
            include_str!("data/full.json")
        );
    }

    #[test]
    fn a_symbolic_link_stays_a_link_and_its_target_is_written() {
        let directory = Directory::new("save-link");
        let link = directory.0.join("link.json");
        symlink("target.json", &link).expect("link");

        // Once while the target does not exist yet, once over it.
        for _ in 0..2 {
            full().save(&link).expect("saves");

            assert!(fs::symlink_metadata(&link).expect("metadata").is_symlink());
            assert_eq!(
                fs::read_to_string(directory.0.join("target.json")).expect("read"),
                include_str!("data/full.json")
            );
        }
        assert_eq!(directory.names(), ["link.json", "target.json"]);
    }

    #[test]
    fn a_failed_save_leaves_the_old_file_alone() {
        let directory = Directory::new("save-failure");
        let path = directory.0.join("env.json");
        fs::write(&path, "old").expect("write");
        // The temporary file cannot be created, as with a full disk.
        chmod(&directory.0, 0o500);

        let result = full().save(&path);
        chmod(&directory.0, 0o700);

        result.expect_err("fails");
        assert_eq!(fs::read_to_string(&path).expect("read"), "old");
        assert_eq!(directory.names(), ["env.json"]);
    }

    #[test]
    fn a_read_only_file_is_not_replaced() {
        let directory = Directory::new("save-read-only");
        let path = directory.0.join("env.json");
        fs::write(&path, "old").expect("write");
        chmod(&path, 0o444);

        let error = full().save(&path).expect_err("refused");

        assert_eq!(error.to_string(), "the file is read-only");
        assert_eq!(fs::read_to_string(&path).expect("read"), "old");
    }

    #[test]
    fn a_file_that_grew_too_large_to_read_is_refused_without_reading_it() {
        let directory = Directory::new("known-grown");
        let path = directory.0.join("env.json");
        let known = KnownFiles::default();
        known.remember(&path, b"read");
        let file = fs::File::create(&path).expect("create");
        // Takes no room on the disk.
        file.set_len(1 << 40).expect("grown");

        assert!(!save(&known, &path, "mine"));
        assert_eq!(fs::metadata(&path).expect("metadata").len(), 1 << 40);
        assert_eq!(directory.names(), ["env.json"]);
    }

    #[test]
    fn a_folder_in_the_place_of_a_file_is_an_error() {
        let directory = Directory::new("known-folder");
        let path = directory.0.join("env.json");
        let known = KnownFiles::default();
        known.remember(&path, b"read");
        fs::create_dir(&path).expect("create");

        let error = known.save(&path, b"mine", || Ok(true));
        error.expect_err("what is there cannot be shown");
        known.accept(&path).expect_err("nor be replaced");
    }

    /// Nobody writes to the pipe, so who waits for it waits for ever.
    #[test]
    fn a_pipe_that_takes_the_place_of_the_file_holds_up_no_look() {
        let directory = Directory::new("known-pipe");
        let [path, pipe, kept, next] =
            ["env.json", "pipe", "kept", "next"].map(|name| directory.0.join(name));
        fs::write(&path, "read").expect("write");
        fs::hard_link(&path, &kept).expect("link");
        let made = Command::new("mkfifo").arg(&pipe).status();
        assert!(made.expect("mkfifo").success());
        let over = Arc::new(AtomicBool::new(false));
        let (ended, place) = (Arc::clone(&over), path.clone());
        let swapping = thread::spawn(move || {
            while !ended.load(Ordering::Relaxed) {
                for from in [&pipe, &kept] {
                    fs::hard_link(from, &next).expect("link");
                    fs::rename(&next, &place).expect("rename");
                }
            }
        });

        let (done, looked) = channel();
        thread::spawn(move || {
            let known = KnownFiles::default();
            let looks = (0..20_000).filter(|_| known.accept(&path).is_ok());
            done.send(looks.count())
        });
        let looks = looked.recv_timeout(Duration::from_secs(30));
        over.store(true, Ordering::Relaxed);
        assert!(looks.expect("a look waits for the pipe") > 0);
        swapping.join().expect("swapped");
    }

    #[test]
    fn a_link_is_saved_through_while_what_it_leads_to_is_what_was_read() {
        let directory = Directory::new("known-link");
        let (link, first) = (
            directory.0.join("link.json"),
            directory.0.join("first.json"),
        );
        fs::write(&first, "first").expect("write");
        fs::write(directory.0.join("second.json"), "second").expect("write");
        symlink("first.json", &link).expect("link");
        let known = KnownFiles::default();
        known.remember(&link, b"first");

        assert!(save(&known, &link, "mine"));
        assert!(fs::symlink_metadata(&link).expect("metadata").is_symlink());
        assert_eq!(text(&first), "mine");

        fs::remove_file(&link).expect("remove");
        symlink("second.json", &link).expect("link");
        assert!(!save(&known, &link, "mine again"));
        assert_eq!(text(&link), "second");

        // Who reads the file under its own name knows nothing of what the link's reader wrote.
        known.remember(&first, b"first");
        assert!(!save(&known, &first, "theirs"));
        assert_eq!(text(&first), "mine");
    }
}
