//! What the card looks like: layout, text and the clickable areas. Draws from a `View` and keeps no state.

use std::time::{Duration, SystemTime};

use windows_numerics::{Matrix3x2, Vector2};

use super::art;
use super::canvas::{Align, Canvas, Color, Paint, Rect, Shape, Step, Text};
use super::theme::Palette;
use crate::modes::Mode;
use crate::pods::{Charge, PodKind, Reading};
use crate::settings::Language;
use crate::strings::{Age, Strings};

/// Width of the window, with the transparent margin that leaves room for the shadow.
pub const WIDTH: f32 = 416.0;
pub const MARGIN: f32 = 28.0;
pub const RADIUS: f32 = 30.0;

const LEFT: f32 = MARGIN + 1.0 + 22.0;
const INNER: f32 = WIDTH - 2.0 * LEFT;
const TOP: f32 = MARGIN + 1.0 + 18.0;
const BOTTOM_PADDING: f32 = 22.0 + 1.0;

/// Where the earbuds rest, measured from the middle of the case.
pub const BUD_DISTANCE: f32 = 104.0;

/// Values older than this are drawn faded: the headset is not reporting them right now.
const STALE: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Options,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    NotPaired,
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
}

impl Status {
    pub fn is_busy(self) -> bool {
        matches!(self, Status::Connecting | Status::Disconnecting)
    }

    pub fn text(self, s: &Strings) -> &'static str {
        match self {
            Status::NotPaired => s.not_paired,
            Status::Disconnected => s.disconnected,
            Status::Connecting => s.connecting,
            Status::Connected => s.connected,
            Status::Disconnecting => s.disconnecting,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch {
    Popup,
    AutoConnect,
    Output,
    Pause,
    Startup,
    ListeningModes,
}

impl Switch {
    pub const ALL: [Switch; 6] =
        [Switch::Popup, Switch::AutoConnect, Switch::Output, Switch::Pause, Switch::Startup, Switch::ListeningModes];

    fn label(self, s: &Strings) -> &'static str {
        match self {
            Switch::Popup => s.options_popup,
            Switch::AutoConnect => s.options_auto_connect,
            Switch::Output => s.options_auto_switch,
            Switch::Pause => s.options_pause,
            Switch::Startup => s.options_startup,
            Switch::ListeningModes => s.options_modes,
        }
    }
}

/// What the card shows about listening modes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Listening {
    /// The option is off, or the headset is not connected.
    Hidden,
    Installing,
    /// The headset has not said which mode it is in.
    Waiting,
    Mode(Mode),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Connect, disconnect or pair, whatever the big button says.
    Primary,
    Close,
    OpenOptions,
    Back,
    Flip(Switch),
    SetMode(Mode),
    SetLanguage(Language),
    /// By Bluetooth address: the list can change between drawing and the click.
    SelectHeadset(u64),
    OpenBluetoothSettings,
    OpenFolder,
    Quit,
}

impl Action {
    pub fn tooltip(self, s: &Strings) -> Option<&'static str> {
        match self {
            Action::OpenOptions => Some(s.tip_options),
            Action::Close => Some(s.tip_close),
            Action::Back => Some(s.tip_back),
            _ => None,
        }
    }
}

pub struct HeadsetRow {
    pub address: u64,
    pub name: String,
    pub selected: bool,
}

pub struct View {
    pub page: Page,
    pub palette: &'static Palette,
    pub strings: &'static Strings,
    pub title: String,
    pub status: Status,
    pub kind: PodKind,
    pub charge: Option<Charge<Option<Reading>>>,
    /// Is the selected headset one that broadcasts its battery?
    pub reports_battery: bool,
    pub now: SystemTime,
    pub notice: Option<&'static str>,
    /// In the order of `Switch::ALL`.
    pub switches: [bool; Switch::ALL.len()],
    /// The listening modes this headset has.
    pub modes: &'static [Mode],
    pub listening: Listening,
    pub language: Language,
    pub headsets: Vec<HeadsetRow>,
}

impl View {
    /// Left, right and case, or only the first for headphones.
    fn readings(&self) -> [Option<Reading>; 3] {
        match self.charge {
            Some(Charge::Earbuds { left, right, case }) => [left, right, case],
            Some(Charge::Headphones(single)) => [single, None, None],
            None => [None; 3],
        }
    }

    /// Which of `modes` is the current one.
    pub fn mode_index(&self) -> Option<usize> {
        let Listening::Mode(current) = self.listening else { return None };
        self.modes.iter().position(|mode| *mode == current)
    }

    /// How full each battery ring is when nothing is moving.
    pub fn ring_levels(&self) -> [f32; 3] {
        self.readings().map(|reading| reading.map_or(0.0, |r| r.percent as f32 / 100.0))
    }

    fn age(&self, reading: &Reading) -> Duration {
        self.now.duration_since(reading.at).unwrap_or_default()
    }

    fn hint(&self) -> Option<String> {
        if self.status == Status::NotPaired {
            return Some(self.strings.hint_pair.into());
        }
        if !self.reports_battery {
            return None;
        }
        match self.readings().iter().flatten().map(|r| self.age(r)).min() {
            None => Some(self.strings.hint_open_case.into()),
            Some(age) if age > STALE => Some((self.strings.hint_last_seen)(Age::from_seconds(age.as_secs()))),
            Some(_) => None,
        }
    }
}

/// Positions of everything that moves, at one moment.
pub struct Motion {
    pub buds: f32,
    pub buds_alpha: f32,
    pub case_scale: f32,
    pub rings: [f32; 3],
    pub page_shift: f32,
    pub page_alpha: f32,
    /// Degrees.
    pub spinner: f32,
    /// 0 = off, 1 = on.
    pub switches: [f32; Switch::ALL.len()],
    /// Place of the current listening mode, in segments from the left.
    pub mode: f32,
}

impl Motion {
    /// The card with every animation finished.
    pub fn at_rest(view: &View) -> Motion {
        Motion {
            buds: BUD_DISTANCE,
            buds_alpha: 1.0,
            case_scale: 1.0,
            rings: view.ring_levels(),
            page_shift: 0.0,
            page_alpha: 1.0,
            spinner: 0.0,
            switches: view.switches.map(|on| on as u8 as f32),
            mode: view.mode_index().unwrap_or_default() as f32,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Pointer {
    pub over: Option<Action>,
    pub pressed: bool,
}

#[derive(Default)]
pub struct Layout {
    /// Height of the window, margins included.
    pub height: f32,
    pub targets: Vec<(Rect, Action)>,
}

impl Layout {
    pub fn card(&self) -> Rect {
        Rect::new(MARGIN, MARGIN, WIDTH - 2.0 * MARGIN, self.height - 2.0 * MARGIN)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.targets.iter().find(|(rect, _)| rect.contains(x, y)).map(|(_, action)| *action)
    }
}

pub fn draw(c: &mut Canvas, view: &View, motion: &Motion, pointer: Pointer) -> Layout {
    let mut layout = Layout::default();
    c.with(Matrix3x2::translation(motion.page_shift, 0.0), motion.page_alpha, |c| {
        let mut pen = Pen { c, view, motion, pointer, targets: Vec::new(), y: TOP };
        match view.page {
            Page::Main => pen.main_page(),
            Page::Options => pen.options_page(),
        }
        layout = Layout { height: (pen.y + BOTTOM_PADDING + MARGIN).ceil(), targets: pen.targets };
    });
    layout
}

/// Draws top to bottom, with `y` at the next free position.
struct Pen<'a, 'c> {
    c: &'a mut Canvas<'c>,
    view: &'a View,
    motion: &'a Motion,
    pointer: Pointer,
    targets: Vec<(Rect, Action)>,
    y: f32,
}

impl Pen<'_, '_> {
    fn main_page(&mut self) {
        let (p, s) = (self.view.palette, self.view.strings);

        let dots = self.circle_button(LEFT, Action::OpenOptions);
        for dx in [-6.6, 0.0, 6.6] {
            self.c.fill(Shape::circle(dots.0 + dx, dots.1, 2.0), p.glyph);
        }
        let (x, y) = self.circle_button(LEFT + INNER - 30.0, Action::Close);
        let cross = [
            Step::Move(x - 4.5, y - 4.5),
            Step::Line(x + 4.5, y + 4.5),
            Step::Move(x + 4.5, y - 4.5),
            Step::Line(x - 4.5, y + 4.5),
        ];
        self.c.stroke(Shape::Path(&cross), p.glyph, 2.0);

        self.y += 1.0;
        let title = Text { size: 22.0, semibold: true, color: p.text, align: Align::Center, wrap: None };
        self.y += self.c.text(&self.view.title, LEFT + 40.0, self.y, INNER - 80.0, title).1 + 3.0;
        self.status_line(self.view.status.text(s));

        self.y += 16.0;
        self.hero();

        if self.view.charge.is_some() {
            self.y += 16.0;
            self.batteries();
        }
        match self.view.listening {
            Listening::Hidden | Listening::Installing => {}
            Listening::Waiting | Listening::Mode(_) => {
                self.y += 18.0;
                self.mode_selector();
            }
            Listening::Failed => {
                self.y += 14.0;
                self.paragraph(s.modes_failed, 13.0, 19.0);
            }
        }
        if let Some(hint) = self.view.hint() {
            self.y += 14.0;
            self.paragraph(&hint, 13.0, 19.0);
        }
        self.y += 20.0;
        self.primary_button();
        if let Some(notice) = self.view.notice {
            self.y += 10.0;
            self.paragraph(notice, 12.0, 16.0);
        }
    }

    fn status_line(&mut self, text: &str) {
        let p = self.view.palette;
        let style = Text { size: 13.0, semibold: false, color: p.secondary_text, align: Align::Left, wrap: None };
        let (width, height) = self.c.measure(text, style);
        let dot = if self.view.status == Status::Connected { 13.0 } else { 0.0 };
        let x = self.c.snap(LEFT + (INNER - width - dot) / 2.0);
        if dot > 0.0 {
            self.c.fill(Shape::circle(x + 3.5, self.y + height / 2.0 + 0.5, 3.5), p.green);
        }
        self.c.text(text, x + dot, self.y, width + 2.0, style);
        self.y += height;
    }

    /// The case in the middle with an earbud on each side, or headphones.
    fn hero(&mut self) {
        const HEIGHT: f32 = 156.0;
        let (middle, bottom) = (LEFT + INNER / 2.0, self.y + HEIGHT);

        let floor = Rect::new(middle - 125.0, bottom - 22.0, 250.0, 22.0);
        let (x, y) = floor.center();
        let shade = Paint::Radial {
            area: floor,
            center: (0.5, 0.5),
            origin: (0.5, 0.5),
            radius: 0.5,
            stops: &[(0.0, Color(0x90000000).with_alpha(self.view.palette.floor_shadow)), (1.0, Color(0x00000000))],
        };
        self.c.fill(Shape::Ellipse { x, y, rx: 125.0, ry: 11.0 }, shade);

        match self.view.kind {
            PodKind::Headphones => {
                let size = 150.0;
                self.picture(
                    art::headphones,
                    art::HEADPHONES,
                    Rect::new(middle - size / 2.0, bottom - size, size, size),
                    1.0,
                );
            }
            PodKind::Earbuds => {
                let floor = Vector2::new(middle, bottom - 8.0);
                let grow = Matrix3x2::scale_around(self.motion.case_scale, self.motion.case_scale, floor);
                let place = Matrix3x2::translation(middle - 75.0, bottom - 8.0 - 116.0);
                self.c.with(place * grow, 1.0, art::case);
                for side in [-1.0, 1.0] {
                    let place = Matrix3x2::translation(-30.0, -60.0)
                        * Matrix3x2::scale(0.8 * side, 0.8)
                        * Matrix3x2::rotation(-12.0 * side)
                        * Matrix3x2::translation(middle + side * self.motion.buds, self.y + 2.0 + 48.0);
                    self.c.with(place, self.motion.buds_alpha, art::earbud);
                }
            }
        }
        self.y = bottom;
    }

    /// Fits a picture into `area`, keeping its proportions.
    fn picture(&mut self, paint: fn(&mut Canvas), (w, h): (f32, f32), area: Rect, alpha: f32) {
        let scale = (area.w / w).min(area.h / h);
        let (x, y) = area.center();
        let place = Matrix3x2::scale(scale, scale) * Matrix3x2::translation(x - w * scale / 2.0, y - h * scale / 2.0);
        self.c.with(place, alpha, paint);
    }

    fn batteries(&mut self) {
        let s = self.view.strings;
        let [first, second, third] = self.view.readings();
        let mirrored: fn(&mut Canvas) =
            |c| c.with(Matrix3x2::scale_around(-1.0, 1.0, Vector2::new(30.0, 60.0)), 1.0, art::earbud);
        let rings: &[Ring] = match self.view.kind {
            PodKind::Earbuds => &[
                Ring { label: s.battery_left, icon: mirrored, frame: art::EARBUD, reading: first },
                Ring { label: s.battery_right, icon: art::earbud, frame: art::EARBUD, reading: second },
                Ring { label: s.battery_case, icon: art::case, frame: art::CASE, reading: third },
            ],
            PodKind::Headphones => {
                &[Ring { label: s.battery_single, icon: art::headphones, frame: art::HEADPHONES, reading: first }]
            }
        };

        let column = INNER / rings.len() as f32;
        let top = self.y;
        for (i, ring) in rings.iter().enumerate() {
            self.y = top;
            self.ring(ring, LEFT + column * i as f32, column, self.motion.rings[i]);
        }
    }

    fn ring(&mut self, ring: &Ring, left: f32, width: f32, level: f32) {
        const SIZE: f32 = 66.0;
        const THICKNESS: f32 = 5.0;
        let p = self.view.palette;
        let (x, y) = (left + width / 2.0, self.y + SIZE / 2.0);
        let radius = (SIZE - THICKNESS) / 2.0;

        let fresh = ring.reading.filter(|r| self.view.age(r) <= STALE);
        let alpha = if ring.reading.is_some() && fresh.is_none() { 0.5 } else { 1.0 };

        self.c.fill(Shape::circle(x, y, SIZE / 2.0 - 7.0), p.ring_inner);
        self.c.stroke(Shape::circle(x, y, radius), p.ring_track, THICKNESS);
        if let Some(reading) = ring.reading {
            let color = if !reading.charging && reading.percent <= 20 { p.red } else { p.green }.with_alpha(alpha);
            if level >= 0.999 {
                self.c.stroke(Shape::circle(x, y, radius), color, THICKNESS);
            } else if level > 0.002 {
                let (sin, cos) = (level * std::f32::consts::TAU).sin_cos();
                let arc =
                    [Step::Move(x, y - radius), Step::Arc(radius, level > 0.5, x + radius * sin, y - radius * cos)];
                self.c.stroke(Shape::Path(&arc), color, THICKNESS);
            }
        }
        let icon_alpha = if ring.reading.is_some() { 1.0 } else { 0.45 };
        self.picture(ring.icon, ring.frame, Rect::new(x - 17.0, y - 17.0, 34.0, 34.0), icon_alpha);
        self.y += SIZE + 9.0;

        let percent = ring.reading.map_or("—".into(), |r| format!("{}%", r.percent));
        let style =
            Text { size: 15.0, semibold: true, color: p.text.with_alpha(alpha), align: Align::Left, wrap: None };
        let (text_width, text_height) = self.c.measure(&percent, style);
        let bolt = if ring.reading.is_some_and(|r| r.charging) { 13.0 } else { 0.0 };
        let start = self.c.snap(x - (bolt + text_width) / 2.0);
        if bolt > 0.0 {
            let place = Matrix3x2::scale(13.0 / 15.0, 13.0 / 15.0)
                * Matrix3x2::translation(start + 0.17, self.y + (text_height - 14.0) / 2.0 + 1.0);
            self.c.with(place, 1.0, |c| c.fill(Shape::Path(BOLT), p.green));
        }
        self.c.text(&percent, start + bolt, self.y, text_width + 2.0, style);
        self.y += text_height + 1.0;

        let label = Text { size: 12.0, semibold: false, color: p.secondary_text, align: Align::Center, wrap: None };
        self.y += self.c.text(ring.label, left, self.y, width, label).1;
    }

    /// The listening modes side by side, with the current one on a raised button.
    fn mode_selector(&mut self) {
        const HEIGHT: f32 = 46.0;
        let (p, s) = (self.view.palette, self.view.strings);
        let current = self.view.mode_index();
        let track = Rect::new(LEFT, self.y, INNER, HEIGHT);
        let width = INNER / self.view.modes.len() as f32;

        self.c.fill(Shape::rounded(track, 14.0), p.fill);
        if current.is_some() {
            let button = Rect::new(track.x + width * self.motion.mode, track.y, width, HEIGHT).inset(3.0);
            self.soft_shadow(button, 11.0, 0.16);
            self.c.fill(Shape::rounded(button, 11.0), p.segment_on);
        }

        let label_top = track.bottom() + 6.0;
        let mut bottom = label_top;
        for (i, mode) in self.view.modes.iter().copied().enumerate() {
            let area = Rect::new(track.x + width * i as f32, track.y, width, HEIGHT);
            if current.is_some() {
                self.clickable(area, Shape::rounded(area.inset(3.0), 11.0), Action::SetMode(mode), 0.05);
            }
            let selected = current == Some(i);
            let alpha = if current.is_some() { 1.0 } else { 0.4 };
            let (x, y) = area.center();
            let place = Matrix3x2::translation(x - art::MODE / 2.0, y - art::MODE / 2.0);
            let color = if selected { p.text } else { p.glyph };
            self.c.with(place, alpha, |c| art::mode(c, mode, color));

            let label = match mode {
                Mode::Off => s.mode_off,
                Mode::Transparency => s.mode_transparency,
                Mode::Adaptive => s.mode_adaptive,
                Mode::NoiseCancelling => s.mode_noise_cancelling,
            };
            let color = if selected { p.text } else { p.secondary_text }.with_alpha(alpha);
            let style = Text { size: 11.0, semibold: selected, color, align: Align::Center, wrap: Some(14.0) };
            bottom = bottom.max(label_top + self.c.text(label, area.x, label_top, width, style).1);
        }
        self.y = bottom;
    }

    fn paragraph(&mut self, text: &str, size: f32, line: f32) {
        let color = self.view.palette.secondary_text;
        let style = Text { size, semibold: false, color, align: Align::Center, wrap: Some(line) };
        self.y += self.c.text(text, LEFT + 8.0, self.y, INNER - 16.0, style).1;
    }

    fn primary_button(&mut self) {
        let (p, s, status) = (self.view.palette, self.view.strings, self.view.status);
        let (label, background, foreground) = match status {
            Status::NotPaired => (s.button_pair, p.accent, Color(0xFFFFFFFF)),
            Status::Disconnected => (s.button_connect, p.accent, Color(0xFFFFFFFF)),
            Status::Connecting => (s.button_connecting, p.accent, Color(0xFFFFFFFF)),
            Status::Connected => (s.button_disconnect, p.fill, p.accent),
            Status::Disconnecting => (s.button_disconnecting, p.fill, p.accent),
        };
        let area = Rect::new(LEFT, self.y, INNER, 50.0);
        self.c.fill(Shape::rounded(area, 14.0), background);
        self.clickable(area, Shape::rounded(area, 14.0), Action::Primary, 0.08);

        let style = Text { size: 16.0, semibold: true, color: foreground, align: Align::Left, wrap: None };
        let (width, height) = self.c.measure(label, style);
        let spinner = if status.is_busy() { 26.0 } else { 0.0 };
        let (x, y) = area.center();
        let start = self.c.snap(x - (width + spinner) / 2.0);
        if spinner > 0.0 {
            let turn = Matrix3x2::rotation(self.motion.spinner) * Matrix3x2::translation(start + 8.0, y);
            let arc = [Step::Move(0.0, -7.0), Step::Arc(7.0, true, -7.0, 0.0)];
            self.c.with(turn, 1.0, |c| c.stroke(Shape::Path(&arc), foreground, 2.0));
        }
        let top = self.c.snap(y - height / 2.0);
        self.c.text(label, start + spinner, top, width + 2.0, style);
        self.y = area.bottom();
    }

    fn options_page(&mut self) {
        let (p, s) = (self.view.palette, self.view.strings);

        let (x, y) = self.circle_button(LEFT, Action::Back);
        let arrow = [Step::Move(x + 2.0, y - 6.0), Step::Line(x - 4.0, y), Step::Line(x + 2.0, y + 6.0)];
        self.c.stroke(Shape::Path(&arrow), p.glyph, 2.0);
        let title = Text { size: 17.0, semibold: true, color: p.text, align: Align::Center, wrap: None };
        let height = self.c.measure(s.options_title, title).1;
        let top = self.c.snap(self.y + (30.0 - height) / 2.0);
        self.c.text(s.options_title, LEFT, top, INNER, title);
        self.y += 30.0 + 18.0;

        self.group(|pen| {
            for (switch, on) in Switch::ALL.into_iter().zip(pen.motion.switches) {
                if switch != Switch::ListeningModes {
                    pen.switch_row(switch, on);
                    pen.separator();
                }
            }
            pen.language_row();
        });

        if !self.view.modes.is_empty() {
            self.y += 18.0;
            self.group(|pen| {
                pen.switch_row(Switch::ListeningModes, pen.motion.switches[Switch::ListeningModes as usize])
            });
            let note = match self.view.listening {
                Listening::Installing => s.options_modes_installing,
                _ => s.options_modes_note,
            };
            let style =
                Text { size: 12.0, semibold: false, color: p.secondary_text, align: Align::Left, wrap: Some(16.0) };
            self.y += 7.0;
            self.y += self.c.text(note, LEFT + 14.0, self.y, INNER - 28.0, style).1;
        }

        self.y += 18.0;
        let header = Text { size: 12.0, semibold: false, color: p.secondary_text, align: Align::Left, wrap: None };
        self.y += self.c.text(s.options_paired_header, LEFT + 14.0, self.y, INNER - 14.0, header).1 + 6.0;

        self.group(|pen| {
            if pen.view.headsets.is_empty() {
                pen.row_text(s.options_no_paired, p.secondary_text, 0.0);
            }
            for headset in &pen.view.headsets {
                let top = pen.y;
                pen.link_row(&headset.name, p.text, Action::SelectHeadset(headset.address));
                if headset.selected {
                    let (x, y) = (LEFT + INNER - 14.0 - 14.1, (top + pen.y) / 2.0 - 4.75);
                    let check = [Step::Move(x, y + 5.0), Step::Line(x + 4.5, y + 9.5), Step::Line(x + 13.0, y)];
                    pen.c.stroke(Shape::Path(&check), p.accent, 2.2);
                }
            }
        });

        self.y += 18.0;
        self.group(|pen| {
            pen.link_row(s.options_bluetooth, p.accent, Action::OpenBluetoothSettings);
            pen.separator();
            pen.link_row(s.options_folder, p.accent, Action::OpenFolder);
            pen.separator();
            pen.link_row(s.options_quit, p.red, Action::Quit);
        });
    }

    /// Rows on a rounded background, like iOS Settings. The background needs the height, so rows are measured first.
    fn group(&mut self, rows: impl Fn(&mut Pen)) {
        let top = self.y;
        let mut ruler = self.c.ruler();
        let mut dry = Pen {
            c: &mut ruler,
            view: self.view,
            motion: self.motion,
            pointer: self.pointer,
            targets: Vec::new(),
            y: top,
        };
        rows(&mut dry);
        let bottom = dry.y;
        self.c.fill(Shape::rounded(Rect::new(LEFT, top, INNER, bottom - top), 14.0), self.view.palette.group);
        rows(self);
    }

    fn separator(&mut self) {
        self.c
            .fill(Shape::rounded(Rect::new(LEFT + 14.0, self.y, INNER - 14.0, 1.0), 0.0), self.view.palette.separator);
        self.y += 1.0;
    }

    fn switch_row(&mut self, switch: Switch, on: f32) {
        let p = self.view.palette;
        let row = Rect::new(LEFT, self.y, INNER, 43.0);
        self.clickable(row, Shape::rounded(row, 12.0), Action::Flip(switch), 0.04);

        let style = Text { size: 14.0, semibold: false, color: p.text, align: Align::Left, wrap: None };
        let label = switch.label(self.view.strings);
        let height = self.c.measure(label, style).1;
        let top = self.c.snap(row.center().1 - height / 2.0);
        self.c.text(label, LEFT + 14.0, top, INNER - 28.0 - 56.0, style);

        let track = Rect::new(LEFT + INNER - 14.0 - 44.0, self.y + 8.5, 44.0, 26.0);
        self.c.fill(Shape::rounded(track, 13.0), p.switch_off);
        self.c.fill(Shape::rounded(track, 13.0), p.green.with_alpha(on));
        let (x, y) = (track.x + 13.0 + 18.0 * on, track.y + 13.0);
        self.soft_shadow(Rect::new(x - 11.0, y - 11.0, 22.0, 22.0), 11.0, 0.25);
        self.c.fill(Shape::circle(x, y, 11.0), Color(0xFFFFFFFF));
        self.y += row.h;
    }

    fn language_row(&mut self) {
        let p = self.view.palette;
        let options = [(Language::English, "English"), (Language::Vietnamese, "Tiếng Việt")];
        let style = |selected| Text { size: 13.0, semibold: selected, color: p.text, align: Align::Center, wrap: None };
        let sizes = options.map(|(language, name)| self.c.measure(name, style(self.view.language == language)));
        let segment = self.c.snap(sizes[0].0.max(sizes[1].0) + 24.0);
        let height = sizes[0].1 + 10.0;

        let track = Rect::new(LEFT + INNER - 14.0 - 2.0 * segment, self.y + 7.0, 2.0 * segment, height);
        self.c.fill(Shape::rounded(track, 9.0), p.segment_track);
        for (i, (language, name)) in options.into_iter().enumerate() {
            let area = Rect::new(track.x + segment * i as f32, track.y, segment, height);
            let selected = self.view.language == language;
            if selected {
                self.soft_shadow(area.inset(2.0), 7.0, 0.16);
                self.c.fill(Shape::rounded(area.inset(2.0), 7.0), p.segment_on);
            }
            self.c.text(name, area.x, area.y + 5.0, area.w, style(selected));
            self.targets.push((area, Action::SetLanguage(language)));
        }

        let label = Text { size: 14.0, semibold: false, color: p.text, align: Align::Left, wrap: None };
        let label_height = self.c.measure(self.view.strings.options_language, label).1;
        let top = self.c.snap(track.center().1 - label_height / 2.0);
        self.c.text(self.view.strings.options_language, LEFT + 14.0, top, 120.0, label);
        self.y += height + 14.0;
    }

    fn link_row(&mut self, text: &str, color: Color, action: Action) {
        let mut row = Rect::new(LEFT, self.y, INNER, 0.0);
        let style = Text { size: 14.0, semibold: false, color, align: Align::Left, wrap: None };
        row.h = self.c.measure(text, style).1 + 22.0;
        self.clickable(row, Shape::rounded(row, 12.0), action, 0.05);
        self.row_text(text, color, 22.0);
    }

    fn row_text(&mut self, text: &str, color: Color, reserved: f32) {
        let style = Text { size: 14.0, semibold: false, color, align: Align::Left, wrap: None };
        self.y += 11.0;
        self.y += self.c.text(text, LEFT + 14.0, self.y, INNER - 28.0 - reserved, style).1 + 11.0;
    }

    fn circle_button(&mut self, x: f32, action: Action) -> (f32, f32) {
        let area = Rect::new(x, self.y, 30.0, 30.0);
        let (x, y) = area.center();
        let circle = Shape::circle(x, y, 15.0);
        self.c.fill(circle, self.view.palette.fill);
        self.clickable(area, circle, action, 0.07);
        (x, y)
    }

    /// Makes an area clickable and tints it while the mouse is over it, twice as strongly while pressed.
    fn clickable(&mut self, area: Rect, shape: Shape, action: Action, tint: f32) {
        self.targets.push((area, action));
        if self.pointer.over == Some(action) {
            let strength = if self.pointer.pressed { 2.0 * tint } else { tint };
            self.c.fill(shape, self.view.palette.hover.with_alpha(strength));
        }
    }

    fn soft_shadow(&mut self, area: Rect, radius: f32, strength: f32) {
        for spread in [2.0, 1.0, 0.0] {
            let grown = area.inset(-spread);
            let shape = Shape::rounded(Rect { y: grown.y + 1.0, ..grown }, radius + spread);
            self.c.fill(shape, Color(0xFF000000).with_alpha(strength / 4.0));
        }
    }
}

struct Ring {
    label: &'static str,
    icon: fn(&mut Canvas),
    frame: (f32, f32),
    reading: Option<Reading>,
}

const BOLT: &[Step] = &[
    Step::Move(6.5, 0.0),
    Step::Line(0.0, 8.5),
    Step::Line(4.5, 8.5),
    Step::Line(3.5, 15.0),
    Step::Line(10.0, 6.0),
    Step::Line(5.5, 6.0),
    Step::Close,
];
