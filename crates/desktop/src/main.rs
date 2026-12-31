//! The desktop app.

use std::path::PathBuf;

use mockaw_desktop::{Places, mockoon_folders};
use rune::dirs::AppDirs;

/// The files named on the command line, without the options the system or Rune adds.
fn files() -> Vec<PathBuf> {
    rune::extra_args()
        .iter()
        .filter(|argument| !argument.starts_with('-'))
        .map(|file| std::path::absolute(file).unwrap_or_else(|_| PathBuf::from(file)))
        .collect()
}

fn main() {
    mockaw_server::raise_open_file_limit();
    let places = Places {
        data: AppDirs::new(mockaw_desktop::APP_ID).map(|dirs| dirs.data().to_path_buf()),
        mockoon: mockoon_folders(std::env::consts::OS, |name| std::env::var_os(name)),
    };
    mockaw_desktop::app(places, files).run();
}
