use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use crate::home::log;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("PodPeek");

/// "Start with Windows": the current user's Run key, shared with the installer.
pub fn is_enabled() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set(enabled: bool) {
    if let Err(error) = if enabled { add() } else { remove() } {
        log(format!("Could not change \"start with Windows\": {error}"));
    }
}

fn add() -> Result<()> {
    let exe = std::env::current_exe().map_err(Error::from)?;
    let command = HSTRING::from(format!("\"{}\"", exe.display()));
    let size = (command.len() + 1) * size_of::<u16>();
    let data = Some(command.as_ptr().cast());
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME, REG_SZ.0, data, size as u32) }.ok()
}

fn remove() -> Result<()> {
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => result.ok(),
    }
}
