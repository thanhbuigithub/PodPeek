#![windows_subsystem = "windows"]

mod app;
mod devtools;
mod home;
mod inbox;
mod memory;
mod modes;
mod pods;
mod settings;
mod strings;
mod ui;
mod win;

use std::error::Error;
use std::path::PathBuf;

use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, default: &str| args.get(i).cloned().unwrap_or_else(|| default.into());
    let file = |i, default| PathBuf::from(arg(i, default));

    let outcome = match args.first().map(String::as_str) {
        Some("--render") => devtools::render::run(&file(1, "preview")),
        Some("--scan") => devtools::scan::run(arg(1, "20").parse().unwrap_or(20), &file(2, "scan.txt")),
        Some("--audio") => devtools::audio::run(&file(1, "audio.txt")),
        Some(modes::setup::SERVICE) => modes::service::run(),
        Some(modes::setup::INSTALL) => modes::setup::install().map_err(Box::from),
        Some(modes::setup::REMOVE) => modes::setup::remove().map_err(Box::from),
        _ => run_once(),
    };
    if let Err(error) = outcome {
        home::log(format!("PodPeek {} stopped: {error}", args.join(" ")));
        std::process::exit(1);
    }
}

/// Runs the app, unless it is already running.
fn run_once() -> Result<(), Box<dyn Error>> {
    // The same name as version 0.2, so the two never fight over the headset. A copy with its own folder is separate.
    let mut name = String::from(r"Local\PodPeek.SingleInstance");
    if let Some(folder) = home::override_folder() {
        name += &folder.to_string_lossy().replace('\\', "/");
    }
    let _instance = unsafe { CreateMutexW(None, true, &HSTRING::from(name)) }?;
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        app::run()?;
    }
    Ok(())
}
