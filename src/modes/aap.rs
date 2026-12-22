//! The few messages of Apple's protocol that listening modes need. The bytes come from open-source projects
//! (LibrePods, airpods-native-win) and were checked against AirPods with model code 0x2036.

use super::Mode;

pub const HANDSHAKE: &[u8] = &[0, 0, 4, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Without this the AirPods ignore a request for the adaptive mode.
pub const FEATURES: &[u8] = &[4, 0, 4, 0, 0x4D, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0];
pub const SUBSCRIBE: &[u8] = &[4, 0, 4, 0, 0x0F, 0, 0xFF, 0xFF, 0xFF, 0xFF];

const LISTENING_MODE: u8 = 0x0D;

/// The AirPods send the same bytes when the mode has changed.
pub fn set_mode(mode: Mode) -> [u8; 11] {
    let code = match mode {
        Mode::Off => 1,
        Mode::NoiseCancelling => 2,
        Mode::Transparency => 3,
        Mode::Adaptive => 4,
    };
    [4, 0, 4, 0, 0x09, 0, LISTENING_MODE, code, 0, 0, 0]
}

#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    HandshakeAccepted,
    Mode(Mode),
    /// An earbud went into an ear, out of it, or into the case.
    EarDetection,
    Other,
}

pub fn parse(message: &[u8]) -> Notice {
    match message {
        [1, 0, 4, 0, ..] => Notice::HandshakeAccepted,
        [4, 0, 4, 0, 0x09, 0, LISTENING_MODE, code, ..] => {
            Mode::ALL.into_iter().find(|mode| set_mode(*mode)[7] == *code).map_or(Notice::Other, Notice::Mode)
        }
        [4, 0, 4, 0, 0x06, 0, ..] => Notice::EarDetection,
        _ => Notice::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_the_airpods_report_is_the_mode_that_was_set() {
        for mode in Mode::ALL {
            assert_eq!(parse(&set_mode(mode)), Notice::Mode(mode));
        }
    }

    #[test]
    fn reads_what_real_airpods_sent() {
        assert_eq!(parse(&[1, 0, 4, 0, 0, 0, 1, 0, 3, 0]), Notice::HandshakeAccepted);
        assert_eq!(parse(&[4, 0, 4, 0, 9, 0, 0x0D, 3, 0, 0, 0]), Notice::Mode(Mode::Transparency));
        assert_eq!(parse(&[4, 0, 4, 0, 6, 0, 0, 0]), Notice::EarDetection);
        // Another setting, a mode nobody knows, and half a message.
        assert_eq!(parse(&[4, 0, 4, 0, 9, 0, 0x18, 2, 0, 0, 0]), Notice::Other);
        assert_eq!(parse(&[4, 0, 4, 0, 9, 0, 0x0D, 9, 0, 0, 0]), Notice::Other);
        assert_eq!(parse(&[4, 0, 4, 0, 9, 0]), Notice::Other);
    }
}
