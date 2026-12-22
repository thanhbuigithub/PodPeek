//! Everything that happens reaches the app as a `Msg`, handled one at a time on the UI thread.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::modes::setup::SetupError;
use crate::modes::Report;
use crate::pods::Advert;
use crate::win::headsets::Headset;

pub enum Msg {
    Advert(Advert),
    Headsets(Vec<Headset>),
    /// The connect command went out, to this many audio endpoints.
    ConnectSent(usize),
    DisconnectSent(usize),
    /// The listening modes service is installed, or not.
    ModesInstalled(Result<(), SetupError>),
    /// From the listening modes service, about the headset with this address.
    Listening(u64, Report),
    Window(WindowEvent),
}

/// What the window procedure saw. Coordinates are physical pixels inside the window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WindowEvent {
    MouseMoved(i32, i32),
    MouseLeft,
    MousePressed(i32, i32),
    MouseReleased(i32, i32),
    Escape,
    Deactivated,
    Hotkey,
    TrayClicked,
    /// Explorer restarted, so the tray icon is gone.
    TaskbarCreated,
    /// Theme, work area or display settings changed.
    SettingsChanged,
    Closing,
}

struct Inbox {
    sender: Sender<Msg>,
    window: isize,
}

static INBOX: OnceLock<Inbox> = OnceLock::new();

/// Opens the inbox. `window` is woken whenever something arrives.
pub fn open(window: HWND) -> Receiver<Msg> {
    let (sender, receiver) = channel();
    let opened = INBOX.set(Inbox { sender, window: window.0 as isize });
    assert!(opened.is_ok(), "the inbox is opened once");
    receiver
}

/// Can be called from any thread. Before the inbox is open there is nobody to tell.
pub fn post(msg: Msg) {
    if let Some(inbox) = INBOX.get() {
        if inbox.sender.send(msg).is_ok() {
            let _ = unsafe { PostMessageW(Some(HWND(inbox.window as _)), WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
}
