//! Reading files inside allowed folders while another program changes them.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use mockaw_core::openapi::referenced_file;
use mockaw_core::{file_within, read_real_file};

/// An allowed folder `in` with the file `in/sub/file`, and the same file with a secret outside.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folders(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("folders-{name}"));
    drop(fs::remove_dir_all(&root));
    for (folder, content) in [("in/sub", "allowed"), ("out/sub", "secret")] {
        fs::create_dir_all(root.join(folder)).expect("creates");
        fs::write(root.join(folder).join("file"), content).expect("writes");
    }
    fs::canonicalize(root).expect("is there")
}

#[test]
fn a_file_is_read_up_to_a_size() {
    let file = folders("size").join("in/sub/file");

    assert_eq!(
        read_real_file(&file, 7).expect("reads"),
        Some(b"allowed".to_vec())
    );
    assert_eq!(read_real_file(&file, 6).expect("reads"), None);
}

#[test]
fn what_took_the_place_of_a_checked_file_is_not_read() {
    let root = folders("replaced");
    let allowed = [root.join("in")];
    let file = file_within(&allowed, &root.join("in/sub/file")).expect("allowed");

    // A link to a file outside, and then a folder that is one.
    fs::remove_file(&file).expect("removes");
    symlink(root.join("out/sub/file"), &file).expect("links");
    assert!(read_real_file(&file, 100).is_err());
    fs::remove_dir_all(root.join("in/sub")).expect("removes");
    symlink(root.join("out/sub"), root.join("in/sub")).expect("links");
    assert!(read_real_file(&file, 100).is_err());
    // Nor is the folder now that of a specification that was in the one before.
    let error = referenced_file(&root.join("in/sub"), None, "file").expect_err("not allowed");
    assert_eq!(
        error.to_string(),
        "it is outside the folder of the specification"
    );

    // Opening a pipe would wait for a writer.
    let pipe = root.join("in/pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo").success());
    let error = read_real_file(&pipe, 100).expect_err("not read");
    assert_eq!(error.to_string(), "it is not a file");
}

/// Its name differs in case only, which is another folder on a file system that minds case.
#[cfg(target_os = "linux")]
#[test]
fn a_link_to_a_twin_of_the_allowed_folder_is_not_followed() {
    let root = folders("twin");
    let (allowed, twin) = (root.join("allowed"), root.join("Allowed"));
    fs::rename(root.join("in"), &allowed).expect("renames");
    if twin.exists() {
        return; // Case is ignored here, so there can be no twin.
    }
    fs::rename(root.join("out"), &twin).expect("renames");
    let file = allowed.join("sub/file");
    let file = file_within(std::slice::from_ref(&allowed), &file).expect("allowed");

    fs::remove_dir_all(allowed.join("sub")).expect("removes");
    symlink(twin.join("sub"), allowed.join("sub")).expect("links");

    let error = read_real_file(&file, 100).expect_err("not read");
    assert_eq!(error.to_string(), "another file took its place");
}

/// Opening a socket fails, and opening a terminal where there is none: neither is tried.
#[cfg(target_os = "linux")]
#[test]
fn what_is_no_file_is_not_opened() {
    // Not in the folder of the tests, as the path of a socket has to be short.
    let folder = fs::canonicalize(std::env::temp_dir()).expect("is there");
    let socket = folder.join(format!("mockaw-{}", std::process::id()));
    let _listener = std::os::unix::net::UnixListener::bind(&socket).expect("binds");

    for path in [&socket, Path::new("/dev/tty")] {
        let error = read_real_file(path, 100).expect_err("not read");
        assert_eq!(error.to_string(), "it is not a file", "{}", path.display());
    }
    fs::remove_file(socket).expect("removes");
}

#[test]
fn a_file_without_read_permission_gives_the_usual_error() {
    use std::os::unix::fs::PermissionsExt as _;

    let file = folders("permission").join("in/sub/file");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).expect("sets");

    // None for root, who may read it.
    let usual = fs::read(&file).err().map(|error| error.to_string());
    let error = read_real_file(&file, 100).err();
    assert_eq!(error.map(|error| error.to_string()), usual);
}

/// Elsewhere the check takes more than one look, which such a program can hit.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_that_is_swapped_all_the_time_never_leads_outside() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let root = folders("swapped");
    let (allowed, sub) = ([root.join("in")], root.join("in/sub"));
    let (kept, link) = (root.join("in/kept"), root.join("in/link"));
    symlink(root.join("out/sub"), &link).expect("links");
    let over = AtomicBool::new(false);
    let mut read = 0;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                for (from, to) in [(&sub, &kept), (&link, &sub), (&sub, &link), (&kept, &sub)] {
                    fs::rename(from, to).expect("renames");
                }
            }
        });
        let secrets = (0..20_000).filter(|_| {
            let file = file_within(&allowed, &sub.join("file"));
            let content = file.and_then(|file| read_real_file(&file, 100).ok());
            read += usize::from(content.is_some());
            content
                .flatten()
                .is_some_and(|content| content == b"secret")
        });
        let secrets = secrets.count();
        over.store(true, Ordering::Relaxed);
        assert_eq!(secrets, 0);
    });
    assert!(read > 0);
}
