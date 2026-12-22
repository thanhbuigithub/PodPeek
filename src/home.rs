//! The folder with settings, the log and remembered battery values: `%APPDATA%\PodPeek`. The listening modes service
//! has its own.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::System::SystemInformation::GetLocalTime;

const LOG_LIMIT: u64 = 1_000_000;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();
static LOG: Mutex<Option<File>> = Mutex::new(None);

/// `PODPEEK_HOME` points a second copy at its own folder, so it can be tried out next to the installed app.
pub fn override_folder() -> Option<PathBuf> {
    std::env::var_os("PODPEEK_HOME").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Makes this process use `folder`. Has no effect once the folder is in use.
pub fn use_folder(folder: PathBuf) {
    let _ = fs::create_dir_all(&folder);
    let _ = FOLDER.set(folder);
}

pub fn folder() -> &'static Path {
    FOLDER.get_or_init(|| {
        let folder = override_folder()
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("PodPeek"));
        let _ = fs::create_dir_all(&folder);
        folder
    })
}

/// Lets go of `log.txt`, so that the folder can be deleted.
pub fn close_log() {
    if let Ok(mut file) = LOG.lock() {
        *file = None;
    }
}

/// Appends a line to `log.txt`. Logging never fails loudly.
pub fn log(message: impl AsRef<str>) {
    if cfg!(test) {
        return;
    }
    let Ok(mut file) = LOG.lock() else { return };

    if file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > LOG_LIMIT) {
        *file = None;
        let _ = fs::remove_file(folder().join("log.txt"));
    }
    if file.is_none() {
        *file = OpenOptions::new().create(true).append(true).open(folder().join("log.txt")).ok();
    }
    if let Some(file) = file.as_mut() {
        let t = unsafe { GetLocalTime() };
        let date = format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
        let time = format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
        // In one piece, because the service and its setup can write at the same time.
        let _ = file.write_all(format!("{date} {time}  {}\n", message.as_ref()).as_bytes());
    }
}
