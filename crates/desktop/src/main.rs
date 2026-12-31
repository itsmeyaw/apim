//! The desktop app.

use std::path::PathBuf;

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
    let folder = AppDirs::new(mockaw_desktop::APP_ID).map(|dirs| dirs.data().to_path_buf());
    mockaw_desktop::app(folder, files).run();
}
