//! Remembers the battery of the headset in `battery.json`, so it survives a restart.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::home::{self, log};
use crate::pods::{Charge, Reading};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Memory {
    /// Bluetooth address of the headset the values belong to.
    pub address: u64,
    pub charge: Charge<Option<Reading>>,
}

impl Memory {
    fn path() -> PathBuf {
        home::folder().join("battery.json")
    }

    pub fn load() -> Option<Memory> {
        let text = fs::read_to_string(Memory::path()).ok()?;
        serde_json::from_str(&text).inspect_err(|error| log(format!("Could not read battery.json: {error}"))).ok()
    }

    pub fn save(&self) {
        let json = serde_json::to_string(self).expect("battery values are plain data");
        if let Err(error) = fs::write(Memory::path(), json) {
            log(format!("Could not save battery.json: {error}"));
        }
    }

    /// Is the difference worth a write? AirPods repeat the same values about once a second.
    pub fn is_news(&self, saved: Option<&Memory>) -> bool {
        const REFRESH: Duration = Duration::from_secs(5 * 60);
        let Some(saved) = saved.filter(|saved| saved.address == self.address) else { return true };
        let changed = |new: &Option<Reading>, old: &Option<Reading>| match (new, old) {
            (Some(new), Some(old)) => {
                (new.percent, new.charging) != (old.percent, old.charging)
                    || new.at.duration_since(old.at).is_ok_and(|age| age >= REFRESH)
            }
            (new, old) => new.is_some() != old.is_some(),
        };
        match (&self.charge, &saved.charge) {
            (Charge::Earbuds { left, right, case }, Charge::Earbuds { left: l, right: r, case: c }) => {
                changed(left, l) || changed(right, r) || changed(case, c)
            }
            (Charge::Headphones(new), Charge::Headphones(old)) => changed(new, old),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn memory(case: Option<u8>, seconds: u64) -> Memory {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let reading = |percent| Reading { percent, charging: false, at };
        Memory { address: 7, charge: Charge::Earbuds { left: None, right: Some(reading(80)), case: case.map(reading) } }
    }

    #[test]
    fn survives_a_round_trip_through_the_file_format() {
        let memory = memory(Some(50), 1_700_000_000);
        let text = serde_json::to_string(&memory).unwrap();
        assert_eq!(serde_json::from_str::<Memory>(&text).unwrap(), memory);
    }

    #[test]
    fn writes_only_for_new_values_or_after_five_minutes() {
        let saved = memory(Some(50), 1000);
        assert!(saved.is_news(None));
        assert!(!memory(Some(50), 1001).is_news(Some(&saved)));
        assert!(memory(Some(40), 1001).is_news(Some(&saved)));
        assert!(memory(None, 1001).is_news(Some(&saved)));
        assert!(memory(Some(50), 1300).is_news(Some(&saved)));
        assert!(saved.is_news(Some(&Memory { address: 8, ..saved.clone() })));
    }
}
