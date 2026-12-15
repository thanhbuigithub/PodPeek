use windows::core::{w, PCWSTR};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use super::registry;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const PRIMARY_LANGUAGE_MASK: u16 = 0x3FF;
const LANG_VIETNAMESE: u16 = 0x2A;

/// Is Windows app mode dark?
pub fn apps_use_dark() -> bool {
    is_dark(w!("AppsUseLightTheme"))
}

/// Is the taskbar dark? Decides the color of the tray icon.
pub fn taskbar_is_dark() -> bool {
    is_dark(w!("SystemUsesLightTheme"))
}

/// Is Windows itself displayed in Vietnamese?
pub fn windows_is_in_vietnamese() -> bool {
    unsafe { GetUserDefaultUILanguage() & PRIMARY_LANGUAGE_MASK == LANG_VIETNAMESE }
}

fn is_dark(value: PCWSTR) -> bool {
    registry::dword(HKEY_CURRENT_USER, PERSONALIZE, value) == Some(0)
}
