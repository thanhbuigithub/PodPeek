//! Puts everything together: broadcasts, paired headsets and clicks come in as messages; the card, the tray icon
//! and the connection follow.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::home::{self, log};
use crate::inbox::{self, post, Msg, WindowEvent};
use crate::memory::Memory;
use crate::modes::{self, setup::SetupError, Mode, Report};
use crate::pods::{Advert, Charge, Ignored, ModelId, Own, PodEvent, PodKind, Reading, Tracker, APPLE_COMPANY_ID};
use crate::settings::{Language, Placement, Settings, Theme};
use crate::strings::{Strings, ENGLISH, VIETNAMESE};
use crate::ui::card::{self, Action, HeadsetRow, Page, Status, Switch, View};
use crate::ui::popup::{Popup, HOTKEY_ID};
use crate::ui::theme::{Palette, DARK, LIGHT};
use crate::ui::tray::{Look, Tray};
use crate::win::ble::Scanner;
use crate::win::headsets::{Headset, Monitor, Product};
use crate::win::media::Media;
use crate::win::{appearance, audio, hotkey, startup};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const NOTICE_TIME: Duration = Duration::from_secs(8);
/// Changing the Bluetooth adapter's driver takes 3 seconds, and AirPods that come back by themselves need 2 to 4 more.
const COMEBACK_START: Duration = Duration::from_secs(8);
const COMEBACK_PAUSE: Duration = Duration::from_secs(3);
const COMEBACK_TIMEOUT: Duration = Duration::from_secs(45);
/// AirPods confirm a new listening mode after 1 to 2 seconds.
const MODE_TIMEOUT: Duration = Duration::from_secs(5);
const HOUSEKEEPING: Duration = Duration::from_secs(15);
/// One attempt per second. The audio endpoint is usually ready 2 to 3 seconds after the Bluetooth link, but 14 seconds
/// have been seen too.
const ENDPOINT_ATTEMPTS: u32 = 60;
const MICROPHONE_ATTEMPTS: u32 = 20;

type Phrase = fn(&Strings) -> &'static str;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Link {
    /// Windows has not listed the paired devices yet.
    Unknown,
    NotPaired,
    Disconnected,
    /// Asked for, and given up on at this time.
    Connecting(Instant),
    Connected,
    Disconnecting(Instant),
}

impl Link {
    fn status(self) -> Status {
        match self {
            Link::Unknown | Link::NotPaired => Status::NotPaired,
            Link::Disconnected => Status::Disconnected,
            Link::Connecting(_) => Status::Connecting,
            Link::Connected => Status::Connected,
            Link::Disconnecting(_) => Status::Disconnecting,
        }
    }

    /// What to show now that Windows reports `actual`. A request in progress stays until it is done or has timed out.
    fn follow(self, actual: Link, now: Instant) -> Link {
        match self {
            Link::Connecting(until) if actual == Link::Disconnected && now < until => self,
            Link::Disconnecting(until) if actual == Link::Connected && now < until => self,
            _ => actual,
        }
    }

    /// Did the headset connect just now? One that was connected before PodPeek started did not.
    fn becomes_connected(self, now: Link) -> bool {
        now == Link::Connected && matches!(self, Link::NotPaired | Link::Disconnected | Link::Connecting(_))
    }
}

/// The listening modes service, seen from the app.
enum Listening {
    /// Not wanted, or no headset to use it with yet.
    Idle,
    Installing,
    Following {
        client: Arc<modes::Client>,
        /// Of the headset.
        address: u64,
        heard: Report,
        /// Clicked, and given up on at this time.
        asked: Option<(Mode, Instant)>,
    },
    /// Until the user turns the option off and on.
    Failed,
}

/// The headset was connected when the Bluetooth adapter changed hands, which cuts every connection. AirPods come back
/// by themselves only sometimes, so the app helps.
#[derive(Clone, Copy)]
struct Comeback {
    next_try: Instant,
    until: Instant,
}

struct App {
    settings: Settings,
    tracker: Tracker,
    headsets: Vec<Headset>,
    link: Link,
    listening: Listening,
    comeback: Option<Comeback>,
    /// A short message under the button, until this time.
    notice: Option<(Phrase, Instant)>,
    /// Address of the headset the tracker follows.
    followed: Option<u64>,
    saved: Option<Memory>,
    popup: Popup,
    tray: Tray,
    scanner: Option<Scanner>,
    media: Media,
    dark_taskbar: bool,
    next_housekeeping: Instant,
    stranger_logged_at: Option<Instant>,
    quit: bool,
}

pub fn run() -> Result<()> {
    let settings = Settings::load();
    let popup = Popup::new()?;
    let inbox = inbox::open(popup.window);
    hotkey::register(popup.window, HOTKEY_ID, &settings.hotkey);

    let scanner = Scanner::new(Some(APPLE_COMPANY_ID), |packet| {
        if let Some(advert) = Advert::parse(&packet.data, packet.address, packet.rssi, packet.at) {
            post(Msg::Advert(advert));
        }
    });
    let _monitor = Monitor::start(|headsets| post(Msg::Headsets(headsets)))
        .inspect_err(|error| log(format!("Could not watch paired devices: {error}")));

    let mut app = App {
        tracker: Tracker::new(settings.rssi_threshold),
        headsets: Vec::new(),
        link: Link::Unknown,
        listening: Listening::Idle,
        comeback: None,
        notice: None,
        followed: None,
        saved: Memory::load(),
        tray: Tray::new(popup.window),
        popup,
        scanner: scanner.inspect_err(|error| log(format!("Bluetooth LE is not available: {error}"))).ok(),
        media: Media::default(),
        dark_taskbar: appearance::taskbar_is_dark(),
        next_housekeeping: Instant::now(),
        stranger_logged_at: None,
        quit: false,
        settings,
    };
    log(format!("PodPeek {} started ({:?})", env!("CARGO_PKG_VERSION"), app.language()));
    app.run(inbox);
    app.remember();
    Ok(())
}

impl App {
    fn run(&mut self, inbox: Receiver<Msg>) {
        while !self.quit {
            self.tick();
            self.update_tray();
            if self.popup.is_visible() {
                self.popup.update(&self.view());
            }
            if self.popup.is_animating() {
                let _ = unsafe { DwmFlush() };
            } else {
                self.wait();
            }
            dispatch_window_messages();
            while let Ok(message) = inbox.try_recv() {
                self.handle(message);
            }
        }
    }

    fn wait(&self) {
        let notice = self.notice.map(|(_, until)| until);
        let comeback = self.comeback.map(|comeback| comeback.next_try);
        let due = [self.link_deadline(), self.mode_deadline(), comeback, notice, self.popup.deadline()];
        let next = due.into_iter().flatten().fold(self.next_housekeeping, Instant::min);
        let milliseconds = next.saturating_duration_since(Instant::now()).as_millis() as u32 + 1;
        unsafe { MsgWaitForMultipleObjectsEx(None, milliseconds, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }

    fn link_deadline(&self) -> Option<Instant> {
        match self.link {
            Link::Connecting(until) | Link::Disconnecting(until) => Some(until),
            _ => None,
        }
    }

    fn mode_deadline(&self) -> Option<Instant> {
        match self.listening {
            Listening::Following { asked: Some((_, until)), .. } => Some(until),
            _ => None,
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.mode_deadline().is_some_and(|until| now >= until) {
            if let Listening::Following { asked, .. } = &mut self.listening {
                *asked = None;
            }
            self.notify(|s| s.notice_mode_unchanged);
        }
        if self.link_deadline().is_some_and(|until| now >= until) {
            let was_connecting = matches!(self.link, Link::Connecting(_));
            self.follow_link();
            if was_connecting && self.link == Link::Disconnected && self.comeback.is_none() {
                self.notify(|s| s.notice_no_response);
            }
        }
        self.help_comeback(now);
        if self.notice.is_some_and(|(_, until)| now >= until) {
            self.notice = None;
            self.popup.invalidate();
        }
        self.popup.tick(self.link.status().is_busy());
        if now >= self.next_housekeeping {
            self.next_housekeeping = now + HOUSEKEEPING;
            if let Some(scanner) = &self.scanner {
                scanner.ensure_running();
            }
            self.remember();
            self.popup.invalidate();
        }
    }

    fn handle(&mut self, message: Msg) {
        match message {
            Msg::Advert(advert) => self.on_advert(&advert),
            Msg::Headsets(headsets) => {
                self.headsets = headsets;
                self.on_headsets_changed();
            }
            Msg::ConnectSent(0) if matches!(self.link, Link::Connecting(_)) => {
                self.link = self.actual_link();
                self.popup.invalidate();
                if self.comeback.is_none() {
                    self.notify(|s| s.notice_no_endpoint);
                }
            }
            Msg::DisconnectSent(0) if matches!(self.link, Link::Disconnecting(_)) => {
                self.link = self.actual_link();
                self.popup.invalidate();
            }
            Msg::ConnectSent(_) | Msg::DisconnectSent(_) => {}
            Msg::ModesInstalled(result) => self.on_modes_installed(result),
            Msg::Listening(address, report) => self.on_listening(address, report),
            Msg::Window(event) => self.on_window_event(event),
        }
    }

    fn on_window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Hotkey => self.on_hotkey(),
            WindowEvent::TrayClicked => {
                if self.popup.is_shown() {
                    self.popup.hide();
                } else if !self.popup.just_lost_focus() {
                    self.popup.show(&self.view(), Placement::BottomRight, true, Duration::ZERO);
                }
            }
            WindowEvent::TaskbarCreated => self.tray.forget(),
            WindowEvent::SettingsChanged => self.dark_taskbar = appearance::taskbar_is_dark(),
            WindowEvent::Closing => self.quit = true,
            _ => {}
        }
        if let Some(action) = self.popup.handle(event) {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Action) {
        if action == Action::Primary {
            // Now the user decides.
            self.comeback = None;
        }
        match action {
            Action::Primary => match self.link {
                Link::Unknown | Link::NotPaired => open("ms-settings:bluetooth"),
                Link::Disconnected => self.connect(),
                Link::Connected => self.disconnect(),
                Link::Connecting(_) | Link::Disconnecting(_) => {}
            },
            Action::Close => self.popup.hide(),
            Action::OpenOptions => self.popup.turn_to(Page::Options),
            Action::Back => self.popup.turn_to(Page::Main),
            Action::Flip(switch) => self.flip(switch),
            Action::SetMode(mode) => self.set_mode(mode),
            Action::SetLanguage(language) => {
                self.settings.language = language;
                self.settings.save();
            }
            Action::SelectHeadset(address) => {
                if let Some(headset) = self.headsets.iter().find(|h| h.address == address) {
                    self.settings.device_name = Some(headset.name.clone());
                    self.settings.save();
                    self.on_headsets_changed();
                }
            }
            Action::OpenBluetoothSettings => open("ms-settings:bluetooth"),
            Action::OpenFolder => open(&home::folder().to_string_lossy()),
            Action::Quit => self.quit = true,
        }
        self.popup.invalidate();
    }

    fn flip(&mut self, switch: Switch) {
        let settings = &mut self.settings;
        let option = match switch {
            Switch::Popup => &mut settings.popup_on_lid_open,
            Switch::AutoConnect => &mut settings.auto_connect_on_lid_open,
            Switch::Output => &mut settings.auto_switch_output,
            Switch::Pause => &mut settings.pause_on_ear_removal,
            Switch::Startup => return startup::set(!startup::is_enabled()),
            Switch::ListeningModes => return self.flip_listening_modes(),
        };
        *option = !*option;
        self.settings.save();
    }

    fn flip_listening_modes(&mut self) {
        if matches!(self.listening, Listening::Installing) {
            return;
        }
        let on = !self.settings.listening_modes;
        if on && !modes::setup::is_current() {
            self.listening = Listening::Installing;
            thread::spawn(|| post(Msg::ModesInstalled(modes::setup::install())));
        } else {
            self.use_listening_modes(on);
        }
    }

    fn use_listening_modes(&mut self, on: bool) {
        self.settings.listening_modes = on;
        self.settings.save();
        if matches!(self.listening, Listening::Following { .. }) {
            self.expect_interruption();
        }
        self.listening = Listening::Idle;
        self.follow_listening();
        self.popup.invalidate();
    }

    fn on_modes_installed(&mut self, result: std::result::Result<(), SetupError>) {
        self.use_listening_modes(result.is_ok());
        match result {
            Err(SetupError::Declined) => return,
            Err(SetupError::Failed(reason)) => {
                log(format!("Could not install the listening modes: {reason}"));
                self.notify(|s| s.notice_modes_setup);
            }
            Ok(()) => {}
        }
        // Windows' question took the focus, which closed the card.
        self.popup.show(&self.view(), Placement::BottomRight, false, NOTICE_TIME);
    }

    /// Gets in touch with the service when the option is on and there is a headset for it.
    fn follow_listening(&mut self) {
        // While the adapter changes hands Windows can lose sight of the headset. That is no reason to let go of it.
        let Some(headset) = self.followed.filter(|_| self.settings.listening_modes) else { return };
        if self.tracker.own().modes().is_empty() {
            self.listening = Listening::Idle;
            return;
        }
        match self.listening {
            Listening::Following { address, .. } if address == headset => return,
            Listening::Installing | Listening::Failed => return,
            Listening::Idle | Listening::Following { .. } => {}
        }
        self.listening = Listening::Following {
            client: Arc::new(modes::Client::new(headset, move |report| post(Msg::Listening(headset, report)))),
            address: headset,
            heard: Report::Starting,
            asked: None,
        };
    }

    fn on_listening(&mut self, headset: u64, report: Report) {
        let Listening::Following { client, address, heard, asked } = &mut self.listening else { return };
        if *address != headset {
            return;
        }
        if let Report::Failed(reason) = report {
            log(format!("Listening modes are not available: {reason}"));
            self.listening = Listening::Failed;
            self.expect_interruption();
        } else {
            if asked.is_some_and(|(mode, _)| report == Report::Mode(mode)) {
                *asked = None;
            }
            let has_mode = |report: &Report| matches!(report, Report::Mode(_));
            let is_ready = has_mode(&report) && !has_mode(heard);
            let is_interrupted = report == Report::Starting;
            let client = client.clone();
            *heard = report;
            if is_ready {
                self.hide_microphone(&client);
            }
            if is_interrupted {
                self.expect_interruption();
            }
        }
        self.popup.invalidate();
    }

    /// The service does not carry voice. An app that opens the AirPods microphone would hear nothing, and Windows would
    /// move the sound to another speaker, for everyone to hear. With the adapter back on its own driver, Windows sees
    /// the AirPods as another device, whose microphone this does not touch.
    fn hide_microphone(&self, client: &Arc<modes::Client>) {
        let Some(name) = self.headset().map(|h| h.name.clone()) else { return };
        let client = Arc::downgrade(client);
        thread::spawn(move || {
            // Windows adds the microphone a few seconds after the connection, and only while it is not hidden yet.
            for _ in 0..MICROPHONE_ATTEMPTS {
                // Never after the adapter went back.
                if client.strong_count() == 0 || audio::hide_microphone(&name) {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// The Bluetooth adapter is about to change hands.
    fn expect_interruption(&mut self) {
        if self.link == Link::Connected {
            let now = Instant::now();
            self.comeback = Some(Comeback { next_try: now + COMEBACK_START, until: now + COMEBACK_TIMEOUT });
        }
    }

    fn help_comeback(&mut self, now: Instant) {
        let Some(comeback) = &mut self.comeback else { return };
        if now < comeback.next_try {
            return;
        }
        comeback.next_try = now + COMEBACK_PAUSE;
        let over = now >= comeback.until;
        match self.link {
            Link::Disconnected if !over => self.connect(),
            Link::Connecting(_) if !over => {}
            _ => self.comeback = None,
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if let Listening::Following { client, heard, asked, .. } = &mut self.listening {
            if asked.is_some() || *heard != Report::Mode(mode) {
                client.switch(mode);
                *asked = Some((mode, Instant::now() + MODE_TIMEOUT));
            }
        }
    }

    fn listening_view(&self) -> card::Listening {
        match &self.listening {
            Listening::Installing => card::Listening::Installing,
            _ if self.link != Link::Connected => card::Listening::Hidden,
            Listening::Idle => card::Listening::Hidden,
            Listening::Failed => card::Listening::Failed,
            // Shown at once. It goes back when the headset does not confirm it.
            Listening::Following { asked: Some((mode, _)), .. } => card::Listening::Mode(*mode),
            Listening::Following { heard: Report::Mode(mode), .. } => card::Listening::Mode(*mode),
            Listening::Following { .. } => card::Listening::Waiting,
        }
    }

    fn headset(&self) -> Option<&Headset> {
        choose(&self.headsets, self.settings.device_name.as_deref())
    }

    fn on_headsets_changed(&mut self) {
        let (own, address, connected) =
            self.headset().map_or((Own::Nothing, None, false), |h| (own_broadcasts(h), Some(h.address), h.connected));

        if (own, address) != (self.tracker.own(), self.followed) {
            self.remember();
            let remembered = self.saved.as_ref().filter(|memory| Some(memory.address) == address);
            self.tracker.follow(own, remembered.map(|memory| memory.charge));
            self.followed = address;
            if let Some(headset) = self.headset() {
                log(format!("Headset: {}, {own:?}, connected: {connected}", headset.name));
            }
        }
        self.tracker.set_connected(connected, SystemTime::now());
        self.follow_listening();

        let before = self.link;
        self.follow_link();
        if before.becomes_connected(self.link) {
            self.on_connected();
        }
    }

    fn actual_link(&self) -> Link {
        match self.headset() {
            None => Link::NotPaired,
            Some(headset) if headset.connected => Link::Connected,
            Some(_) => Link::Disconnected,
        }
    }

    fn follow_link(&mut self) {
        self.link = self.link.follow(self.actual_link(), Instant::now());
        self.popup.invalidate();
    }

    fn on_connected(&mut self) {
        self.notice = None;
        let Some(headset) = self.headset() else { return };
        log(format!("{} connected", headset.name));
        if self.settings.auto_switch_output {
            let name = headset.name.clone();
            thread::spawn(move || {
                for _ in 0..ENDPOINT_ATTEMPTS {
                    if audio::set_default_output(&name) {
                        return;
                    }
                    thread::sleep(Duration::from_secs(1));
                }
                log("Could not switch audio output to the headset");
            });
        }
    }

    fn on_hotkey(&mut self) {
        let seconds = match self.link {
            Link::Disconnected => 4,
            Link::Connected => 3,
            _ => return,
        };
        self.perform(Action::Primary);
        self.popup.show(&self.view(), self.settings.placement, false, Duration::from_secs(seconds));
    }

    fn connect(&mut self) {
        let Some(name) = self.headset().map(|h| h.name.clone()) else { return };
        self.notice = None;
        self.link = Link::Connecting(Instant::now() + CONNECT_TIMEOUT);
        thread::spawn(move || post(Msg::ConnectSent(audio::connect(&name))));
    }

    fn disconnect(&mut self) {
        let Some(name) = self.headset().map(|h| h.name.clone()) else { return };
        self.notice = None;
        self.link = Link::Disconnecting(Instant::now() + DISCONNECT_TIMEOUT);
        thread::spawn(move || post(Msg::DisconnectSent(audio::disconnect(&name))));
    }

    fn on_advert(&mut self, advert: &Advert) {
        let events = match self.tracker.observe(advert) {
            Ok(events) => events,
            Err(reason) => return self.log_stranger(advert, reason),
        };
        self.popup.invalidate();
        let listening = self.settings.pause_on_ear_removal && self.link == Link::Connected;
        for event in events {
            match event {
                PodEvent::CaseOpened => self.on_case_opened(advert),
                PodEvent::EarbudRemoved if listening => self.media.pause_if_playing(),
                PodEvent::EarbudInserted if listening => self.media.resume_if_paused_by_us(),
                PodEvent::EarbudRemoved | PodEvent::EarbudInserted => {}
            }
        }
    }

    fn on_case_opened(&mut self, advert: &Advert) {
        log(format!("Case opened, {} dBm", advert.rssi));
        if self.settings.auto_connect_on_lid_open && self.link == Link::Disconnected {
            self.connect();
        }
        if self.settings.popup_on_lid_open {
            let stay = Duration::from_secs(self.settings.auto_hide_seconds.into());
            self.popup.show(&self.view(), self.settings.placement, false, stay);
        }
    }

    fn log_stranger(&mut self, advert: &Advert, reason: Ignored) {
        let quiet = self.stranger_logged_at.is_none_or(|at| at.elapsed() > Duration::from_secs(20));
        if advert.case_open() && quiet {
            self.stranger_logged_at = Some(Instant::now());
            let (name, model, rssi) = (advert.model.name(), advert.model, advert.rssi);
            log(format!("Ignored an open case: {reason:?}, {name} {model:?}, {rssi} dBm"));
        }
    }

    fn remember(&mut self) {
        if let (Some(address), Some(charge)) = (self.followed, self.tracker.charge()) {
            let memory = Memory { address, charge: *charge };
            if memory.is_news(self.saved.as_ref()) {
                memory.save();
                self.saved = Some(memory);
            }
        }
    }

    fn language(&self) -> Language {
        match self.settings.language {
            Language::System if appearance::windows_is_in_vietnamese() => Language::Vietnamese,
            Language::System => Language::English,
            chosen => chosen,
        }
    }

    fn view(&self) -> View {
        let language = self.language();
        let strings = strings(language);
        let headset = self.headset();
        let charge = self.tracker.charge().copied();
        let kind = match (charge, self.tracker.own()) {
            (Some(Charge::Headphones(_)), _) => PodKind::Headphones,
            (None, Own::Model(model)) => model.kind(),
            _ => PodKind::Earbuds,
        };
        let row = |h: &Headset| HeadsetRow {
            address: h.address,
            name: h.name.clone(),
            selected: Some(h.address) == self.followed,
        };
        View {
            page: self.popup.page(),
            palette: palette(self.settings.theme),
            strings,
            title: headset.map_or("AirPods".into(), |h| h.name.clone()),
            status: self.link.status(),
            kind,
            charge,
            reports_battery: self.tracker.own() != Own::Nothing,
            now: SystemTime::now(),
            notice: self.notice.map(|(text, _)| text(strings)),
            switches: [
                self.settings.popup_on_lid_open,
                self.settings.auto_connect_on_lid_open,
                self.settings.auto_switch_output,
                self.settings.pause_on_ear_removal,
                startup::is_enabled(),
                self.settings.listening_modes || matches!(self.listening, Listening::Installing),
            ],
            modes: self.tracker.own().modes(),
            listening: self.listening_view(),
            language,
            headsets: self.headsets.iter().map(row).collect(),
        }
    }

    fn notify(&mut self, text: Phrase) {
        self.notice = Some((text, Instant::now() + NOTICE_TIME));
        self.popup.invalidate();
    }

    fn update_tray(&mut self) {
        let strings = strings(self.language());
        let name = self.headset().map_or("AirPods", |h| &h.name);
        let mut tip = format!("{name} · {}", self.link.status().text(strings));
        if let Some(charge) = self.tracker.charge() {
            tip += "\n";
            tip += &battery_text(charge, strings);
        }
        let look = Look { connected: self.link == Link::Connected, dark_taskbar: self.dark_taskbar, tip };
        self.tray.show(self.popup.graphics(), look);
    }
}

fn battery_text(charge: &Charge<Option<Reading>>, s: &Strings) -> String {
    let part = |label: &str, reading: &Option<Reading>| match reading {
        Some(reading) => format!("{label} {}%", reading.percent),
        None => format!("{label} —"),
    };
    match charge {
        Charge::Earbuds { left, right, case } => {
            [part(s.battery_left, left), part(s.battery_right, right), part(s.battery_case, case)].join(" · ")
        }
        Charge::Headphones(single) => part(s.battery_single, single),
    }
}

pub fn strings(language: Language) -> &'static Strings {
    match language {
        Language::English | Language::System => &ENGLISH,
        Language::Vietnamese => &VIETNAMESE,
    }
}

fn palette(theme: Theme) -> &'static Palette {
    let dark = match theme {
        Theme::System => appearance::apps_use_dark(),
        Theme::Light => false,
        Theme::Dark => true,
    };
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// The headset chosen in Options, or the first one from Apple or Beats.
fn choose<'a>(headsets: &'a [Headset], preferred: Option<&str>) -> Option<&'a Headset> {
    match preferred.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => headsets.iter().find(|h| h.name.to_lowercase() == name.to_lowercase()),
        None => {
            let by_product = headsets.iter().find(|h| own_broadcasts(h) != Own::Nothing);
            by_product.or_else(|| headsets.iter().find(|h| looks_like_airpods(&h.name)))
        }
    }
}

fn own_broadcasts(headset: &Headset) -> Own {
    match headset.product {
        // Apple numbers its headsets 0x20xx. Phones and keyboards do not send these broadcasts.
        Product::Apple(ModelId(id)) if id >> 8 == 0x20 => Own::Model(ModelId(id)),
        Product::Unknown if looks_like_airpods(&headset.name) => Own::AnyModel,
        _ => Own::Nothing,
    }
}

fn looks_like_airpods(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("airpods") || name.contains("beats")
}

fn open(target: &str) {
    unsafe { ShellExecuteW(None, None, &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
}

fn dispatch_window_messages() {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headset(name: &str, product: Product) -> Headset {
        Headset { name: name.into(), address: 1, product, connected: false }
    }

    #[test]
    fn picks_airpods_by_what_they_are_not_by_name() {
        let phone = headset("iPhone", Product::Apple(ModelId(0x7805)));
        let sony = headset("WH-1000XM5", Product::Other);
        let renamed = headset("Tai nghe của tôi", Product::Apple(ModelId(0x2036)));
        let all = [phone, sony, renamed];
        let chosen = |headsets, preferred| choose(headsets, preferred).map(|h: &Headset| h.name.as_str());
        assert_eq!(chosen(&all, None), Some("Tai nghe của tôi"));
        assert_eq!(chosen(&all, Some("")), Some("Tai nghe của tôi"));
        assert_eq!(chosen(&all, Some("wh-1000xm5")), Some("WH-1000XM5"));
        assert_eq!(chosen(&all, Some("AirPods")), None);
        assert_eq!(chosen(&all[..2], None), None);
        let with_copy = [headset("AirPods Pro", Product::Other), all[2].clone()];
        assert_eq!(chosen(&with_copy[..1], None), Some("AirPods Pro"));
        assert_eq!(chosen(&with_copy, None), Some("Tai nghe của tôi"));
    }

    #[test]
    fn only_a_new_connection_switches_the_output() {
        for before in [Link::NotPaired, Link::Disconnected, Link::Connecting(Instant::now())] {
            assert!(before.becomes_connected(Link::Connected));
            assert!(!before.becomes_connected(Link::Disconnected));
        }
        for before in [Link::Unknown, Link::Connected, Link::Disconnecting(Instant::now())] {
            assert!(!before.becomes_connected(Link::Connected));
        }
    }

    #[test]
    fn only_listens_for_the_model_windows_paired() {
        assert_eq!(own_broadcasts(&headset("x", Product::Apple(ModelId(0x2036)))), Own::Model(ModelId(0x2036)));
        assert_eq!(own_broadcasts(&headset("WH-1000XM5", Product::Other)), Own::Nothing);
        assert_eq!(own_broadcasts(&headset("My AirPods", Product::Unknown)), Own::AnyModel);
        assert_eq!(own_broadcasts(&headset("Speaker", Product::Unknown)), Own::Nothing);
    }

    #[test]
    fn a_request_stays_visible_until_it_is_done_or_times_out() {
        let now = Instant::now();
        let later = now + Duration::from_secs(5);
        let connecting = Link::Connecting(later);
        assert_eq!(connecting.follow(Link::Disconnected, now), connecting);
        assert_eq!(connecting.follow(Link::Connected, now), Link::Connected);
        assert_eq!(connecting.follow(Link::Disconnected, later), Link::Disconnected);
        assert_eq!(connecting.follow(Link::NotPaired, now), Link::NotPaired);
        let disconnecting = Link::Disconnecting(later);
        assert_eq!(disconnecting.follow(Link::Connected, now), disconnecting);
        assert_eq!(disconnecting.follow(Link::Disconnected, now), Link::Disconnected);
        assert_eq!(Link::Disconnected.follow(Link::Connected, now), Link::Connected);
    }
}
