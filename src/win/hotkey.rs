use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS;

/// A key combination such as "Ctrl+Alt+A", ready for RegisterHotKey.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub modifiers: HOT_KEY_MODIFIERS,
    pub key: u16,
}

impl Hotkey {
    pub fn parse(spec: &str) -> Option<Hotkey> {
        let _ = spec;
        todo!()
    }
}

/// Registers the hotkey from the settings for `window`, which then receives WM_HOTKEY with `id`. Logs the outcome.
pub fn register(window: HWND, id: i32, spec: &str) {
    let _ = (window, id, spec);
    todo!()
}
