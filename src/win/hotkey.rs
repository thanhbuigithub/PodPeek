use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::home::log;

/// A key combination such as "Ctrl+Alt+A", ready for RegisterHotKey.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub modifiers: HOT_KEY_MODIFIERS,
    pub key: u16,
}

impl Hotkey {
    pub fn parse(spec: &str) -> Option<Hotkey> {
        let mut modifiers = HOT_KEY_MODIFIERS(0);
        let mut key = None;
        for part in spec.split('+').map(str::trim).filter(|part| !part.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers |= MOD_CONTROL,
                "alt" => modifiers |= MOD_ALT,
                "shift" => modifiers |= MOD_SHIFT,
                "win" | "windows" => modifiers |= MOD_WIN,
                word => {
                    if key.replace(key_code(word)?).is_some() {
                        return None;
                    }
                }
            }
        }
        Some(Hotkey { modifiers, key: key?.0 })
    }
}

/// `word` is lowercase. The names are those of the WPF `Key` enum, which settings files already contain.
fn key_code(word: &str) -> Option<VIRTUAL_KEY> {
    if let &[c] = word.as_bytes() {
        return c.is_ascii_alphanumeric().then(|| VIRTUAL_KEY(c.to_ascii_uppercase().into()));
    }
    let numbered = |prefix, first: VIRTUAL_KEY, numbers: std::ops::RangeInclusive<u16>| {
        let number = word.strip_prefix(prefix)?.parse().ok().filter(|n| numbers.contains(n))?;
        Some(VIRTUAL_KEY(first.0 + number - numbers.start()))
    };
    if let Some(key) = numbered("d", VK_0, 0..=9)
        .or_else(|| numbered("f", VK_F1, 1..=24))
        .or_else(|| numbered("numpad", VK_NUMPAD0, 0..=9))
    {
        return Some(key);
    }
    Some(match word {
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "enter" | "return" => VK_RETURN,
        "escape" => VK_ESCAPE,
        "insert" => VK_INSERT,
        "delete" => VK_DELETE,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "prior" => VK_PRIOR,
        "pagedown" | "next" => VK_NEXT,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "pause" => VK_PAUSE,
        "printscreen" | "snapshot" => VK_SNAPSHOT,
        "oemcomma" => VK_OEM_COMMA,
        "oemperiod" => VK_OEM_PERIOD,
        "oemplus" => VK_OEM_PLUS,
        "oemminus" => VK_OEM_MINUS,
        "oemtilde" => VK_OEM_3,
        "oemquestion" => VK_OEM_2,
        "oemsemicolon" => VK_OEM_1,
        "oemquotes" => VK_OEM_7,
        "oemopenbrackets" => VK_OEM_4,
        "oemclosebrackets" => VK_OEM_6,
        "oempipe" => VK_OEM_5,
        _ => return None,
    })
}

/// Registers the hotkey from the settings for `window`, which then receives WM_HOTKEY with `id`. Logs the outcome.
pub fn register(window: HWND, id: i32, spec: &str) {
    if spec.trim().is_empty() {
        return;
    }
    let Some(Hotkey { modifiers, key }) = Hotkey::parse(spec) else {
        log(format!("Invalid hotkey: {spec}"));
        return;
    };
    match unsafe { RegisterHotKey(Some(window), id, modifiers | MOD_NOREPEAT, key.into()) } {
        Ok(()) => log(format!("Hotkey: {spec}")),
        Err(_) => log(format!("Hotkey {spec} is already used by another app")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(spec: &str) -> Option<(u32, u16)> {
        Hotkey::parse(spec).map(|hotkey| (hotkey.modifiers.0, hotkey.key))
    }

    const ALT: u32 = 1;
    const CTRL: u32 = 2;
    const SHIFT: u32 = 4;
    const WIN: u32 = 8;

    #[test]
    fn modifiers_and_a_key_in_any_case_and_spacing() {
        assert_eq!(parsed("Ctrl+Alt+A"), Some((CTRL | ALT, 0x41)));
        assert_eq!(parsed(" control + SHIFT + windows + z "), Some((CTRL | SHIFT | WIN, 0x5A)));
        assert_eq!(parsed("Win+7"), Some((WIN, 0x37)));
        assert_eq!(parsed("F9"), Some((0, 0x78)));
    }

    #[test]
    fn named_keys() {
        for (name, key) in [
            ("D0", 0x30),
            ("d9", 0x39),
            ("D", 0x44),
            ("F", 0x46),
            ("F1", 0x70),
            ("F24", 0x87),
            ("NumPad0", 0x60),
            ("NumPad9", 0x69),
            ("Space", 0x20),
            ("Return", 0x0D),
            ("PageUp", 0x21),
            ("Next", 0x22),
            ("PrintScreen", 0x2C),
            ("OemPlus", 0xBB),
            ("OemTilde", 0xC0),
            ("OemQuestion", 0xBF),
            ("OemPipe", 0xDC),
        ] {
            assert_eq!(parsed(&format!("Alt+{name}")), Some((ALT, key)), "{name}");
        }
    }

    #[test]
    fn rejects_no_key_two_keys_and_unknown_words() {
        for spec in ["", "+", "Ctrl+Alt", "Ctrl+A+B", "Ctrl+A+A", "Ctrl+Banana", "Ctrl+F0", "Ctrl+F25", "Ctrl+D10", "é"]
        {
            assert_eq!(parsed(spec), None, "{spec}");
        }
    }
}
