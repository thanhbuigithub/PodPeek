//! The transparent window that holds the card: showing, hiding, animating and hit testing.

use std::cell::RefCell;
use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::core::{w, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::{Matrix3x2, Vector2};

use super::anim::{Ease, Tween};
use super::canvas::{Canvas, Graphics, Rect, Shape, Surface, ORIGIN};
use super::card::{self, Action, Layout, Motion, Page, Pointer, Switch, View};
use super::tray;
use crate::inbox::{post, Msg, WindowEvent};
use crate::settings::Placement;

pub const HOTKEY_ID: i32 = 1;

pub struct Popup {
    pub window: HWND,
    graphics: Graphics,
    surface: Surface,
    shadow: Shadow,
    tooltip: Tooltip,
    layout: Layout,
    /// Physical pixels per unit of `layout`.
    scale: f32,
    pointer: Pointer,
    state: State,
    placement: Placement,
    /// Opened or clicked by the user, so a click elsewhere closes it.
    in_use: bool,
    auto_hide: Duration,
    hide_at: Option<Instant>,
    lost_focus_at: Option<Instant>,
    page: Page,
    anim: Animations,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Hidden,
    Shown,
    Hiding,
}

struct Animations {
    /// Distance below the resting place, size and opacity of the whole card.
    drop: Tween,
    size: Tween,
    opacity: Tween,
    buds: Tween,
    buds_alpha: Tween,
    case: Tween,
    rings: [Tween; 3],
    page_shift: Tween,
    page_alpha: Tween,
    switches: [Tween; Switch::ALL.len()],
    mode: Tween,
    spinner_since: Option<Instant>,
}

impl Animations {
    fn at_rest() -> Self {
        Animations {
            drop: Tween::at(0.0),
            size: Tween::at(1.0),
            opacity: Tween::at(0.0),
            buds: Tween::at(card::BUD_DISTANCE),
            buds_alpha: Tween::at(1.0),
            case: Tween::at(1.0),
            rings: [Tween::at(0.0); 3],
            page_shift: Tween::at(0.0),
            page_alpha: Tween::at(1.0),
            switches: [Tween::at(0.0); Switch::ALL.len()],
            mode: Tween::at(0.0),
            spinner_since: None,
        }
    }

    fn all(&self) -> impl Iterator<Item = &Tween> {
        [
            &self.drop,
            &self.size,
            &self.opacity,
            &self.buds,
            &self.buds_alpha,
            &self.case,
            &self.page_shift,
            &self.page_alpha,
            &self.mode,
        ]
        .into_iter()
        .chain(&self.rings)
        .chain(&self.switches)
    }

    /// The card rises, the earbuds slide out of the case and the rings fill up.
    fn play_intro(&mut self, levels: [f32; 3], now: Instant) {
        let after = |ms| now + Duration::from_millis(ms);
        self.drop = Tween::new(60.0, 0.0, now, 520, Ease::Spring(0.3));
        self.size = Tween::new(0.94, 1.0, now, 520, Ease::Spring(0.3));
        self.opacity = Tween::new(0.0, 1.0, now, 220, Ease::Out);
        self.buds = Tween::new(36.0, card::BUD_DISTANCE, after(60), 620, Ease::Spring(0.35));
        self.buds_alpha = Tween::new(0.0, 1.0, after(60), 280, Ease::Out);
        self.case = Tween::new(0.9, 1.0, now, 480, Ease::Spring(0.35));
        self.rings = levels.map(|level| Tween::new(0.0, level, after(120), 700, Ease::Out));
    }

    fn play_outro(&mut self, now: Instant) {
        self.drop = Tween::new(0.0, 30.0, now, 200, Ease::In);
        self.opacity = Tween::new(self.opacity.value(now), 0.0, now, 200, Ease::In);
    }

    fn play_page_turn(&mut self, to: Page, now: Instant) {
        let from = if to == Page::Options { 28.0 } else { -28.0 };
        self.page_shift = Tween::new(from, 0.0, now, 280, Ease::Out);
        self.page_alpha = Tween::new(0.0, 1.0, now, 220, Ease::Out);
    }

    /// Sends rings, switches and the mode on their way when what they show has changed.
    fn follow(&mut self, view: &View, now: Instant) {
        let steer = |tween: &mut Tween, target: f32, ms| {
            if tween.target() != target {
                *tween = Tween::new(tween.value(now), target, now, ms, Ease::Out);
            }
        };
        for (tween, level) in self.rings.iter_mut().zip(view.ring_levels()) {
            steer(tween, level, 700);
        }
        for (tween, on) in self.switches.iter_mut().zip(view.switches) {
            steer(tween, on as u8 as f32, 200);
        }
        if let Some(index) = view.mode_index() {
            steer(&mut self.mode, index as f32, 250);
        }
        self.spinner_since = view.status.is_busy().then(|| self.spinner_since.unwrap_or(now));
    }

    fn motion(&self, now: Instant) -> Motion {
        let turns = self.spinner_since.map_or(0.0, |since| (now - since).as_secs_f32() / 0.9);
        Motion {
            buds: self.buds.value(now),
            buds_alpha: self.buds_alpha.value(now),
            case_scale: self.case.value(now),
            rings: self.rings.each_ref().map(|tween| tween.value(now)),
            page_shift: self.page_shift.value(now),
            page_alpha: self.page_alpha.value(now),
            spinner: turns.fract() * 360.0,
            switches: self.switches.each_ref().map(|tween| tween.value(now)),
            mode: self.mode.value(now),
        }
    }
}

impl Popup {
    pub fn new() -> Result<Popup> {
        let graphics = Graphics::new()?;
        let surface = Surface::new(&graphics)?;
        let window = create_window()?;
        Ok(Popup {
            tooltip: Tooltip::new(window)?,
            window,
            graphics,
            surface,
            shadow: Shadow::default(),
            layout: Layout::default(),
            scale: 1.0,
            pointer: Pointer::default(),
            state: State::Hidden,
            placement: Placement::BottomCenter,
            in_use: false,
            auto_hide: Duration::ZERO,
            hide_at: None,
            lost_focus_at: None,
            page: Page::Main,
            anim: Animations::at_rest(),
            dirty: false,
        })
    }

    pub fn graphics(&self) -> &Graphics {
        &self.graphics
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn is_shown(&self) -> bool {
        self.state == State::Shown
    }

    /// On the screen, possibly on its way out.
    pub fn is_visible(&self) -> bool {
        self.state != State::Hidden
    }

    /// Clicking the tray icon takes the focus, which hides the card just before the click arrives.
    pub fn just_lost_focus(&self) -> bool {
        self.lost_focus_at.is_some_and(|at| at.elapsed() < Duration::from_millis(400))
    }

    /// `by_user`: takes the focus and stays until a click elsewhere. Otherwise the card leaves the focus alone and
    /// hides after `auto_hide` (zero: never).
    pub fn show(&mut self, view: &View, placement: Placement, by_user: bool, auto_hide: Duration) {
        let now = Instant::now();
        let was_hidden = self.state == State::Hidden;
        if self.state != State::Shown {
            self.anim.play_intro(view.ring_levels(), now);
        }
        if was_hidden {
            for (tween, on) in self.anim.switches.iter_mut().zip(view.switches) {
                *tween = Tween::at(on as u8 as f32);
            }
            self.anim.mode = Tween::at(view.mode_index().unwrap_or_default() as f32);
        }
        self.state = State::Shown;
        self.placement = placement;
        self.in_use = by_user;
        self.auto_hide = if by_user { Duration::ZERO } else { auto_hide };
        self.restart_auto_hide();

        self.render(view);
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
            if by_user {
                let _ = SetForegroundWindow(self.window);
            }
        }
    }

    pub fn hide(&mut self) {
        if self.state == State::Shown {
            self.state = State::Hiding;
            self.hide_at = None;
            self.anim.play_outro(Instant::now());
        }
    }

    pub fn turn_to(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.pointer = Pointer::default();
            self.anim.play_page_turn(page, Instant::now());
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn is_animating(&self) -> bool {
        let now = Instant::now();
        self.state != State::Hidden
            && (self.state == State::Hiding
                || self.anim.spinner_since.is_some()
                || self.anim.all().any(|tween| !tween.is_done(now)))
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.hide_at
    }

    /// Hides the card when its time is up, unless it is being used.
    pub fn tick(&mut self, busy: bool) {
        if self.hide_at.is_some_and(|at| Instant::now() >= at) {
            if self.pointer_is_inside() || self.page == Page::Options || busy {
                self.restart_auto_hide();
            } else {
                self.hide();
            }
        }
    }

    fn restart_auto_hide(&mut self) {
        let wanted = self.state == State::Shown && !self.auto_hide.is_zero();
        self.hide_at = wanted.then(|| Instant::now() + self.auto_hide);
    }

    fn pointer_is_inside(&self) -> bool {
        let (mut mouse, mut area) = (POINT::default(), RECT::default());
        unsafe {
            GetCursorPos(&mut mouse).is_ok()
                && GetWindowRect(self.window, &mut area).is_ok()
                && PtInRect(&area, mouse).as_bool()
        }
    }

    /// Draws the card if anything moved or changed. Returns once the frame is on its way to the screen.
    pub fn update(&mut self, view: &View) {
        if self.state == State::Hidden {
            return;
        }
        self.anim.follow(view, Instant::now());
        if self.dirty || self.is_animating() {
            self.render(view);
        }
        if self.state == State::Hiding && self.anim.opacity.is_done(Instant::now()) {
            self.state = State::Hidden;
            self.page = Page::Main;
            self.pointer = Pointer::default();
            unsafe {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
    }

    fn render(&mut self, view: &View) {
        self.dirty = false;
        let screen = Screen::primary();
        let now = Instant::now();
        let motion = self.anim.motion(now);

        let mut ruler = Canvas::measuring(&self.graphics, screen.scale);
        let layout = card::draw(&mut ruler, view, &motion, self.pointer);
        let screen = screen.fitting(layout.height);
        let width = (card::WIDTH * screen.scale).round() as i32;
        let height = (layout.height * screen.scale).round() as i32;

        let size = self.anim.size.value(now);
        let grow = Matrix3x2::scale_around(size, size, Vector2::new(card::WIDTH / 2.0, layout.height));
        let (pointer, shadow) = (self.pointer, &mut self.shadow);
        let drawn = self.surface.draw(&self.graphics, width, height, screen.scale, |c| {
            c.with(grow, 1.0, |c| draw_card(c, view, &motion, pointer, &layout, shadow));
        });
        if let Err(error) = drawn {
            crate::home::log(format!("Could not draw the card: {error}"));
            return;
        }

        let position = screen.position(self.placement, width, height, self.anim.drop.value(now));
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (self.anim.opacity.value(now).clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                self.window,
                None,
                Some(&position),
                Some(&self.surface.size()),
                Some(self.surface.dc),
                Some(&ORIGIN),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
        self.tooltip.cover(&layout, view, screen.scale);
        self.layout = layout;
        self.scale = screen.scale;
    }

    /// Handles the mouse and the focus. Returns what the user clicked, if anything.
    pub fn handle(&mut self, event: WindowEvent) -> Option<Action> {
        match event {
            WindowEvent::MouseMoved(x, y) => {
                self.hide_at = None;
                self.point_at(self.hit(x, y), self.pointer.pressed);
            }
            WindowEvent::MouseLeft => {
                self.point_at(None, false);
                if !self.in_use {
                    self.restart_auto_hide();
                }
            }
            WindowEvent::MousePressed(x, y) => {
                self.in_use = true;
                self.point_at(self.hit(x, y), true);
            }
            WindowEvent::MouseReleased(x, y) => {
                let pressed_on = self.pointer.over.filter(|_| self.pointer.pressed);
                let over = self.hit(x, y);
                self.point_at(over, false);
                return over.filter(|_| over == pressed_on);
            }
            WindowEvent::Escape => self.hide(),
            WindowEvent::Deactivated if self.in_use && self.state == State::Shown => {
                self.lost_focus_at = Some(Instant::now());
                self.hide();
            }
            WindowEvent::SettingsChanged => self.invalidate(),
            _ => {}
        }
        None
    }

    fn hit(&self, x: i32, y: i32) -> Option<Action> {
        self.layout.hit(x as f32 / self.scale, y as f32 / self.scale)
    }

    fn point_at(&mut self, over: Option<Action>, pressed: bool) {
        let pointer = Pointer { over, pressed };
        if pointer != self.pointer {
            self.pointer = pointer;
            self.dirty = true;
        }
        let cursor = if over.is_some() { IDC_HAND } else { IDC_ARROW };
        unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

pub fn draw_card(c: &mut Canvas, view: &View, motion: &Motion, pointer: Pointer, layout: &Layout, shadow: &mut Shadow) {
    let area = layout.card();
    shadow.draw(c, area, layout.height, view.palette.shadow);
    c.fill(Shape::rounded(area, card::RADIUS), view.palette.card);
    card::draw(c, view, motion, pointer);
    c.stroke(Shape::rounded(area.inset(0.5), card::RADIUS - 0.5), view.palette.card_border, 1.0);
}

/// The blurred shadow under the card, kept between frames because blurring is slow.
#[derive(Default)]
pub struct Shadow {
    height: usize,
    pixels: Vec<u8>,
    bitmap: RefCell<Option<ID2D1Bitmap>>,
}

impl Shadow {
    const DROP: f32 = 12.0;
    const BLUR: f32 = 14.0;

    fn draw(&mut self, c: &mut Canvas, card: Rect, height: f32, strength: f32) {
        let (width, rows) = (card::WIDTH as usize, height as usize);
        if rows != self.height {
            self.height = rows;
            self.pixels = blurred_card(Rect { y: card.y + Self::DROP, ..card }, width, rows, Self::BLUR);
            self.bitmap = RefCell::default();
        }
        c.image(&self.bitmap, &self.pixels, width as u32, Rect::new(0.0, 0.0, card::WIDTH, height), strength);
    }
}

/// Black BGRA pixels, one per device-independent pixel, with a rounded rectangle blurred into the alpha channel.
fn blurred_card(card: Rect, width: usize, height: usize, sigma: f32) -> Vec<u8> {
    let inside = |x: usize, y: usize| {
        let (dx, dy) = (x as f32 + 0.5 - card.center().0, y as f32 + 0.5 - card.center().1);
        let corner = |d: f32, size: f32| (d.abs() - size / 2.0 + card::RADIUS).max(0.0);
        (card::RADIUS + 0.5 - corner(dx, card.w).hypot(corner(dy, card.h))).clamp(0.0, 1.0)
    };
    // Beyond the window the shape continues as empty space, so the blur fades out correctly at the edges.
    let reach = (3.0 * sigma).ceil() as usize;
    let kernel: Vec<f32> =
        (0..=2 * reach).map(|i| (-(i as f32 - reach as f32).powi(2) / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    let blur = |line: &[f32]| -> Vec<f32> {
        (0..line.len())
            .map(|i| {
                let first = reach.saturating_sub(i);
                let from = (i + first).saturating_sub(reach);
                kernel[first..].iter().zip(&line[from..]).map(|(k, v)| k * v).sum::<f32>() / total
            })
            .collect()
    };

    let rows: Vec<Vec<f32>> =
        (0..height).map(|y| blur(&(0..width).map(|x| inside(x, y)).collect::<Vec<_>>())).collect();
    let mut pixels = vec![0; width * height * 4];
    for x in 0..width {
        let column: Vec<f32> = rows.iter().map(|row| row[x]).collect();
        for (y, alpha) in blur(&column).into_iter().enumerate() {
            pixels[(y * width + x) * 4 + 3] = (alpha * 255.0).round() as u8;
        }
    }
    pixels
}

/// The primary monitor, in physical pixels.
struct Screen {
    work_area: RECT,
    scale: f32,
}

impl Screen {
    fn primary() -> Screen {
        let mut work_area = RECT::default();
        let (mut dpi, mut dpi_y) = (96, 96);
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut work_area).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let monitor = MonitorFromPoint(ORIGIN, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        }
        Screen { work_area, scale: dpi as f32 / 96.0 }
    }

    /// Scaled down if a card of this height would not fit, as with the options on a small laptop screen.
    fn fitting(self, height: f32) -> Screen {
        let room = (self.work_area.bottom - self.work_area.top) as f32;
        Screen { scale: self.scale.min(room / height), ..self }
    }

    /// The transparent margin reaches past the edges, which leaves the card itself 20 px away from them.
    fn position(&self, placement: Placement, width: i32, height: i32, drop: f32) -> POINT {
        let area = &self.work_area;
        let past_edge = (8.0 * self.scale).round() as i32;
        let x = match placement {
            Placement::BottomCenter => area.left + (area.right - area.left - width) / 2,
            Placement::BottomRight => area.right - width + past_edge,
        };
        POINT { x, y: area.bottom - height + past_edge + (drop * self.scale).round() as i32 }
    }
}

fn create_window() -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("PodPeek"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.lpszClassName,
            w!("PodPeek"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

/// Only passes events on. Handling them here would re-enter the app, because Windows calls this in the middle of
/// functions such as SetForegroundWindow.
extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
    let event = match message {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            WindowEvent::MouseMoved(x, y)
        }
        WM_MOUSELEAVE => WindowEvent::MouseLeft,
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(window) };
            WindowEvent::MousePressed(x, y)
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            WindowEvent::MouseReleased(x, y)
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => WindowEvent::Escape,
        WM_ACTIVATE if wparam.0 as u16 as u32 == WA_INACTIVE => WindowEvent::Deactivated,
        WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => WindowEvent::Hotkey,
        tray::CALLBACK if matches!(lparam.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) => WindowEvent::TrayClicked,
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => WindowEvent::SettingsChanged,
        WM_CLOSE => WindowEvent::Closing,
        _ if message == tray::taskbar_created() => WindowEvent::TaskbarCreated,
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    post(Msg::Window(event));
    LRESULT(0)
}

struct Tooltip {
    window: HWND,
    owner: HWND,
    tips: Vec<(RECT, &'static str)>,
}

impl Tooltip {
    fn new(owner: HWND) -> Result<Tooltip> {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_NOPREFIX | TTS_ALWAYSTIP),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )?
        };
        Ok(Tooltip { window, owner, tips: Vec::new() })
    }

    fn cover(&mut self, layout: &Layout, view: &View, scale: f32) {
        let px = |value: f32| (value * scale).round() as i32;
        let tips: Vec<_> = layout
            .targets
            .iter()
            .filter_map(|(r, action)| {
                let area = RECT { left: px(r.x), top: px(r.y), right: px(r.right()), bottom: px(r.bottom()) };
                Some((area, action.tooltip(view.strings)?))
            })
            .collect();
        if tips == self.tips {
            return;
        }
        for (id, (area, _)) in self.tips.iter().enumerate() {
            self.send(TTM_DELTOOLW, id, *area, "");
        }
        for (id, (area, text)) in tips.iter().enumerate() {
            self.send(TTM_ADDTOOLW, id, *area, text);
        }
        self.tips = tips;
    }

    fn send(&self, message: u32, id: usize, rect: RECT, text: &str) {
        let text = HSTRING::from(text);
        let tool = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.owner,
            uId: id,
            rect,
            lpszText: PWSTR(text.as_ptr().cast_mut()),
            ..Default::default()
        };
        unsafe { SendMessageW(self.window, message, None, Some(LPARAM(&raw const tool as isize))) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_card_is_scaled_down_to_the_screen() {
        let laptop = || Screen { work_area: RECT { left: 0, top: 0, right: 1920, bottom: 1008 }, scale: 1.5 };
        assert_eq!(laptop().fitting(600.0).scale, 1.5);
        let small = laptop().fitting(786.0);
        assert!(small.position(Placement::BottomRight, 500, (786.0 * small.scale) as i32, 0.0).y >= 0);
    }
}
