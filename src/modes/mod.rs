//! Listening modes: off, transparency, adaptive and noise cancelling.
//!
//! AirPods talk about them only on a private Bluetooth channel, and Windows opens such channels for drivers alone.
//! So while the option is on, a background service (`service`) takes the Bluetooth adapter over (`driver`, `radio`),
//! hands it back to Windows as a virtual one through the usbip-win2 driver (`usbip`), and adds that one channel on
//! the way through (`mux`, `aap`). The app (`client`) talks to the service over a named pipe (`pipe`). The adapter
//! goes back to its own driver as soon as the pipe closes, so it never outlives the app.

mod aap;
mod client;
mod driver;
mod mux;
mod pipe;
mod radio;
pub mod service;
pub mod setup;
mod usbip;

pub use client::Client;

/// In the order iOS shows them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    Transparency,
    Adaptive,
    NoiseCancelling,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Off, Mode::Transparency, Mode::Adaptive, Mode::NoiseCancelling];

    fn word(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Transparency => "transparency",
            Mode::Adaptive => "adaptive",
            Mode::NoiseCancelling => "noise-cancelling",
        }
    }

    fn from_word(word: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.word() == word)
    }
}

/// What the app asks of the service, one line each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    /// Take the adapter over and look after the AirPods with this Bluetooth address.
    Follow(u64),
    Switch(Mode),
}

impl Order {
    fn to_line(self) -> String {
        match self {
            Order::Follow(address) => format!("follow {address:012X}"),
            Order::Switch(mode) => format!("switch {}", mode.word()),
        }
    }

    fn parse(line: &str) -> Option<Order> {
        match line.split_once(' ')? {
            ("follow", address) if address.len() == 12 => u64::from_str_radix(address, 16).ok().map(Order::Follow),
            ("switch", mode) => Mode::from_word(mode).map(Order::Switch),
            _ => None,
        }
    }
}

/// What the service tells the app, one line each.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Report {
    /// Bluetooth is away while the adapter changes hands.
    Starting,
    /// The adapter is ready, but the AirPods have not said which mode they are in.
    Waiting,
    Mode(Mode),
    /// The adapter is back on its own driver, and stays there.
    Failed(String),
}

impl Report {
    fn to_line(&self) -> String {
        match self {
            Report::Starting => "starting".into(),
            Report::Waiting => "waiting".into(),
            Report::Mode(mode) => format!("mode {}", mode.word()),
            Report::Failed(reason) => format!("failed {}", reason.replace(['\r', '\n'], " ")),
        }
    }

    fn parse(line: &str) -> Option<Report> {
        match line.split_once(' ').unwrap_or((line, "")) {
            ("starting", _) => Some(Report::Starting),
            ("waiting", _) => Some(Report::Waiting),
            ("mode", mode) => Mode::from_word(mode).map(Report::Mode),
            ("failed", reason) => Some(Report::Failed(reason.into())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_of_the_pipe_understand_each_other() {
        let orders = [Order::Follow(0x0011_2233_4455), Order::Switch(Mode::Adaptive)];
        for order in orders {
            assert_eq!(Order::parse(&order.to_line()), Some(order));
        }
        let reports = [Report::Starting, Report::Waiting, Report::Mode(Mode::Off), Report::Failed("no adapter".into())];
        for report in reports {
            assert_eq!(Report::parse(&report.to_line()), Some(report));
        }
    }

    #[test]
    fn a_report_is_always_one_line() {
        assert_eq!(Report::Failed("one\r\ntwo".into()).to_line(), "failed one  two");
    }

    #[test]
    fn the_service_ignores_what_it_does_not_know() {
        for line in ["", "follow", "follow 12", "follow 00112233445Z", "switch", "switch loud", "raw 04 00"] {
            assert_eq!(Order::parse(line), None, "{line}");
        }
    }
}
