use std::fs;

use crate::win::audio::{endpoints, Endpoint};

/// `--audio [file]`: lists Bluetooth audio endpoints and whether the app can control them. Changes nothing.
pub fn run(file: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut trace = Vec::new();
    let mut lines: Vec<String> = endpoints(&mut trace).iter().map(describe).collect();
    if lines.is_empty() {
        lines.push("No Bluetooth audio endpoints found.".into());
    }
    lines.push(String::new());
    lines.extend(trace);
    fs::write(file, lines.join("\n") + "\n")?;
    Ok(())
}

fn describe(endpoint: &Endpoint) -> String {
    format!(
        "{}  {}  {}  {}  {}",
        if endpoint.is_output { "Output" } else { "Input " },
        if endpoint.is_active { "active  " } else { "inactive" },
        if endpoint.is_stereo { "A2DP" } else { "HFP " },
        if endpoint.can_connect { "controllable" } else { "NOT controllable" },
        endpoint.name
    )
}
