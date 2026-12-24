#![windows_subsystem = "windows"]

fn main() {
    #[cfg(windows)]
    snapclip::win::run();
    #[cfg(not(windows))]
    eprintln!("SnapClip for Windows only runs on Windows. See ../README.md for macOS.");
}
