//! The folder with settings, the log and remembered battery values: `%APPDATA%\PodPeek`.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::System::SystemInformation::GetLocalTime;

const LOG_LIMIT: u64 = 1_000_000;

/// `PODPEEK_HOME` points a second copy at its own folder, so it can be tried out next to the installed app.
pub fn override_folder() -> Option<PathBuf> {
    std::env::var_os("PODPEEK_HOME").filter(|value| !value.is_empty()).map(PathBuf::from)
}

pub fn folder() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let folder = override_folder()
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("PodPeek"));
        let _ = fs::create_dir_all(&folder);
        folder
    })
}

/// Appends a line to `log.txt`. Logging never fails loudly.
pub fn log(message: impl AsRef<str>) {
    static FILE: Mutex<Option<File>> = Mutex::new(None);
    if cfg!(test) {
        return;
    }
    let Ok(mut file) = FILE.lock() else { return };

    if file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > LOG_LIMIT) {
        *file = None;
        let _ = fs::remove_file(folder().join("log.txt"));
    }
    if file.is_none() {
        *file = OpenOptions::new().create(true).append(true).open(folder().join("log.txt")).ok();
    }
    if let Some(file) = file.as_mut() {
        let t = unsafe { GetLocalTime() };
        let _ = writeln!(
            file,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  {}",
            t.wYear,
            t.wMonth,
            t.wDay,
            t.wHour,
            t.wMinute,
            t.wSecond,
            t.wMilliseconds,
            message.as_ref()
        );
    }
}
