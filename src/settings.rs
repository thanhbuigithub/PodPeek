use std::path::PathBuf;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::home::{self, log};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Placement {
    #[default]
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Language {
    /// Vietnamese when Windows is in Vietnamese, English otherwise.
    #[default]
    System,
    English,
    Vietnamese,
}

/// User settings in `settings.json`. The names and values are the ones PodPeek 0.1 and 0.2 wrote.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    /// Name of the paired headset in Windows. Empty: the first one that looks like AirPods or Beats.
    pub device_name: Option<String>,
    /// Signal strength in dBm from which a headset counts as "near the PC". Closer is higher.
    pub rssi_threshold: i16,
    pub popup_on_lid_open: bool,
    pub auto_connect_on_lid_open: bool,
    pub auto_switch_output: bool,
    pub pause_on_ear_removal: bool,
    pub placement: Placement,
    pub theme: Theme,
    pub language: Language,
    /// How long a card that opened by itself stays up. 0 = until closed.
    pub auto_hide_seconds: u32,
    /// Connect / disconnect from anywhere. Empty to disable.
    pub hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            device_name: None,
            rssi_threshold: -60,
            popup_on_lid_open: true,
            auto_connect_on_lid_open: false,
            auto_switch_output: true,
            pause_on_ear_removal: false,
            placement: Placement::BottomCenter,
            theme: Theme::System,
            language: Language::System,
            auto_hide_seconds: 8,
            hotkey: "Ctrl+Alt+A".into(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        home::folder().join("settings.json")
    }

    pub fn load() -> Settings {
        match fs::read_to_string(Settings::path()) {
            Ok(text) => Settings::parse(&text).unwrap_or_else(|error| {
                log(format!("Could not read settings.json, using defaults: {error}"));
                Settings::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let fresh = Settings::default();
                fresh.save();
                fresh
            }
            Err(error) => {
                log(format!("Could not open settings.json, using defaults: {error}"));
                Settings::default()
            }
        }
    }

    fn parse(text: &str) -> serde_json::Result<Settings> {
        serde_json::from_str(&plain_json(text))
    }

    pub fn save(&self) {
        let json = serde_json::to_string_pretty(self).expect("settings are plain data");
        if let Err(error) = fs::write(Settings::path(), json) {
            log(format!("Could not save settings.json: {error}"));
        }
    }
}

/// People edit the file by hand, so `//` and `/* */` comments and trailing commas are allowed.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.trim_start_matches('\u{feff}');
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            let end = string_end(rest);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |i| &rest[i..]);
        } else if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |i| &rest[i + 2..]);
        } else {
            if matches!(c, '}' | ']') && out.trim_end().ends_with(',') {
                out.truncate(out.trim_end().len() - 1);
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Byte length of the string literal at the start of `text`, quotes included.
fn string_end(text: &str) -> usize {
    let mut escaped = false;
    for (i, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return i + 1,
            _ => {}
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_file_written_by_version_0_2() {
        let settings = Settings::parse(
            "{\r\n  \"DeviceName\": \"AirPods\",\r\n  \"RssiThreshold\": -60,\r\n  \"PopupOnLidOpen\": true,\r\n  \"AutoConnectOnLidOpen\": true,\r\n  \"AutoSwitchOutput\": true,\r\n  \"PauseOnEarRemoval\": false,\r\n  \"Placement\": \"BottomRight\",\r\n  \"Theme\": \"Dark\",\r\n  \"Language\": \"Vietnamese\",\r\n  \"AutoHideSeconds\": 8,\r\n  \"Hotkey\": \"Ctrl+Alt+A\"\r\n}",
        )
        .unwrap();
        assert_eq!(
            settings,
            Settings {
                device_name: Some("AirPods".into()),
                auto_connect_on_lid_open: true,
                placement: Placement::BottomRight,
                theme: Theme::Dark,
                language: Language::Vietnamese,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn allows_comments_trailing_commas_and_missing_keys() {
        let settings = Settings::parse(
            "\u{feff}{ // mine\n \"DeviceName\": \"a // \\\" b\", /* closer */ \"RssiThreshold\": -50,\n }",
        )
        .unwrap();
        assert_eq!(settings.device_name.as_deref(), Some("a // \" b"));
        assert_eq!(settings.rssi_threshold, -50);
        assert_eq!(settings.hotkey, "Ctrl+Alt+A");
    }

    #[test]
    fn rejects_a_broken_file() {
        assert!(Settings::parse("{ \"Theme\": \"Purple\" }").is_err());
        assert!(Settings::parse("{ \"Theme\": ").is_err());
    }
}
