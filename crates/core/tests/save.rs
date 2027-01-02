//! Saving must never leave a half written or missing file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mockaw_core::{Environment, replace_file_with};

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

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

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
}
