#![windows_subsystem = "windows"]

mod devtools;
mod home;
mod pods;
mod settings;
mod strings;
mod win;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, default: &str| args.get(i).cloned().unwrap_or_else(|| default.into());

    let outcome = match args.first().map(String::as_str) {
        Some("--scan") => devtools::scan::run(arg(1, "20").parse().unwrap_or(20), &PathBuf::from(arg(2, "scan.txt"))),
        Some("--audio") => devtools::audio::run(&PathBuf::from(arg(1, "audio.txt"))),
        _ => Ok(()),
    };
    if let Err(error) = outcome {
        home::log(format!("{} failed: {error}", args.join(" ")));
        std::process::exit(1);
    }
}
