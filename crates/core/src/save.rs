//! Writing a file so that a crash or a full disk leaves either the old or the new content.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// The file to write: where a symbolic link points, so that the link stays a link.
fn link_target(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(target) => Ok(target),
        // A new file, or a link to a file that does not exist yet.
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::read_link(path) {
            Ok(target) => Ok(path.parent().unwrap_or(Path::new("")).join(target)),
            Err(_) => Ok(path.to_owned()),
        },
        Err(error) => Err(error),
    }
}

fn permissions_of(path: &Path) -> io::Result<Option<Permissions>> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(metadata.permissions())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_new(
    path: &Path,
    permissions: Option<Permissions>,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // The file can hold a TLS passphrase: do not show it to others while it is being written.
    #[cfg(unix)]
    if permissions.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(path)?;
    let mut buffered = BufWriter::new(&mut file);
    write(&mut buffered)?;
    buffered.flush()?;
    drop(buffered);
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.sync_all()
}

/// Makes the rename itself survive a power cut. The new content is already in place, so a file
/// system that cannot sync a directory is not a failed save.
fn sync_directory(file: &Path) {
    if cfg!(unix) {
        let parent = file.parent().filter(|p| !p.as_os_str().is_empty());
        let directory = File::open(parent.unwrap_or(Path::new(".")));
        drop(directory.and_then(|directory| directory.sync_all()));
    }
}

/// Replaces `path` with `content`: writes a temporary file beside it, then renames that over it. A
/// symbolic link stays one, permissions are kept and a read-only file is refused.
pub fn replace_file(path: &Path, content: &[u8]) -> io::Result<()> {
    replace_file_if(path, content, || Ok(true)).map(drop)
}

/// Like [`replace_file`], for content that is written as it is made, so that it need not be held at
/// once. The file is replaced only after `write` succeeds. `private` for content that only its owner
/// may read: on Windows such a file gets the access its folder gives, as any other.
pub fn replace_file_with(
    path: &Path,
    private: bool,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    replace(path, private, write, || Ok(true)).map(drop)
}

/// Like [`replace_file`], but asks `still` when only the rename is left to do, so that a file which
/// another program changed in the meantime can be left alone. `false` if `still` said no. What
/// changes between its answer and the rename is lost.
pub(crate) fn replace_file_if(
    path: &Path,
    content: &[u8],
    still: impl FnOnce() -> io::Result<bool>,
) -> io::Result<bool> {
    replace(path, false, |out| out.write_all(content), still)
}

fn replace(
    path: &Path,
    private: bool,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    still: impl FnOnce() -> io::Result<bool>,
) -> io::Result<bool> {
    let target = link_target(path)?;
    let permissions = permissions_of(&target)?;
    // Renaming over a read-only file would succeed, but its owner asked for it not to change.
    if permissions.as_ref().is_some_and(Permissions::readonly) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    #[cfg(unix)]
    let permissions = if private {
        Some(std::os::unix::fs::PermissionsExt::from_mode(0o600))
    } else {
        permissions
    };
    #[cfg(not(unix))]
    let _ = private;
    let temporary = target.with_file_name(format!(".mockaw-{}.tmp", uuid::Uuid::new_v4()));
    let written = write_new(&temporary, permissions, write)
        .and_then(|()| still())
        .and_then(|wanted| {
            if wanted {
                fs::rename(&temporary, &target)?;
            }
            Ok(wanted)
        });
    if !matches!(written, Ok(true)) {
        // The first error is the one to report, and the temporary file may never have existed.
        drop(fs::remove_file(&temporary));
    }
    if written? {
        sync_directory(&target);
        return Ok(true);
    }
    Ok(false)
}
