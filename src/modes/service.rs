//! The background service. It holds the Bluetooth adapter while the app is connected, and only then.
//!
//! Whatever goes wrong, the adapter returns to its own driver: when the app closes the pipe, when Windows shuts down,
//! and, after a crash or a power cut, when the service starts again (Windows restarts it by itself).

use std::error::Error;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, sleep, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND};

use super::aap::{self, Notice};
use super::mux::{self, Mux};
use super::pipe::{self, Pipe};
use super::radio::Radio;
use super::usbip::{self, Shared};
use super::{driver, setup, Mode, Order, Report};
use crate::home::{self, log};

pub const NAME: &str = "PodPeekListeningModes";

/// Attempts to get a working virtual adapter before giving up, and the pause between them.
const ATTEMPTS: u32 = 3;
const PAUSE: Duration = Duration::from_secs(3);
/// A session that lasted this long was fine. What ended it, such as sleep, does not count as a failure.
const HEALTHY: Duration = Duration::from_secs(30);
/// After changing the driver, or waking up, Windows needs a moment to list the adapter again.
const ADAPTER_TIMEOUT: Duration = Duration::from_secs(10);
const USBIP_TIMEOUT: Duration = Duration::from_secs(20);
/// Restoring the driver takes about 2 seconds.
const STOP_HINT: Duration = Duration::from_secs(30);
const RESTORE_PAUSE: Duration = Duration::from_secs(30);
/// How long Windows' "about to sleep" may be held up.
const SLEEP_TIMEOUT: Duration = Duration::from_millis(1800);

enum Event {
    AppConnected(Arc<Pipe>),
    Order(Order),
    AppGone,
    /// From the session with this number.
    Session(u32, Happened),
    /// Answered once the virtual adapter is unplugged.
    Sleep(Sender<()>),
    Wake,
    Stop,
}

enum Happened {
    Air(mux::Event),
    Ended,
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

/// `--modes-service`: Windows starts the program this way.
pub fn run() -> Result<(), Box<dyn Error>> {
    let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    home::use_folder(setup::folder());
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }?;
    Ok(())
}

extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    let (sender, events) = channel();
    let _ = EVENTS.set(sender.clone());
    let registered = unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(NAME), Some(on_control), None) };
    let Ok(handle) = registered else { return log("Windows did not register the service") };
    let tell_windows = |state, hint: Duration| {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_PRESHUTDOWN | SERVICE_ACCEPT_POWEREVENT,
            dwWaitHint: hint.as_millis() as u32,
            ..Default::default()
        };
        let _ = unsafe { SetServiceStatus(handle, &status) };
    };
    tell_windows(SERVICE_RUNNING, Duration::ZERO);
    log(format!("Listening modes service {} started", env!("CARGO_PKG_VERSION")));

    let app = sender.clone();
    thread::spawn(move || welcome_apps(&app));

    let mut keeper =
        Keeper { events: sender, app: None, asleep: false, wanted: None, session: None, trouble: None, count: 0 };
    keeper.run(&events);
    tell_windows(SERVICE_STOP_PENDING, STOP_HINT);
    keeper.wanted = None;
    keeper.settle();
    log("Listening modes service stopped");
    tell_windows(SERVICE_STOPPED, Duration::ZERO);
}

extern "system" fn on_control(control: u32, detail: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    let Some(events) = EVENTS.get() else { return NO_ERROR.0 };
    match (control, detail) {
        (SERVICE_CONTROL_STOP | SERVICE_CONTROL_PRESHUTDOWN, _) => drop(events.send(Event::Stop)),
        (SERVICE_CONTROL_POWEREVENT, PBT_APMSUSPEND) => {
            let (done, unplugged) = channel();
            let _ = events.send(Event::Sleep(done));
            let _ = unplugged.recv_timeout(SLEEP_TIMEOUT);
        }
        (SERVICE_CONTROL_POWEREVENT, PBT_APMRESUMEAUTOMATIC) => drop(events.send(Event::Wake)),
        (SERVICE_CONTROL_POWEREVENT | SERVICE_CONTROL_INTERROGATE, _) => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    NO_ERROR.0
}

/// One app at a time. The next one waits until the first has gone.
fn welcome_apps(events: &Sender<Event>) {
    loop {
        match Pipe::accept(pipe::NAME) {
            Ok(pipe) => {
                let pipe = Arc::new(pipe);
                let _ = events.send(Event::AppConnected(pipe.clone()));
                pipe.read_lines(|line| {
                    if let Some(order) = Order::parse(line) {
                        let _ = events.send(Event::Order(order));
                    }
                });
                let _ = events.send(Event::AppGone);
                // The next pipe can only be made once this one is closed everywhere.
                let mut pipe = pipe;
                while let Err(shared) = Arc::try_unwrap(pipe) {
                    pipe = shared;
                    sleep(Duration::from_millis(50));
                }
            }
            Err(error) => {
                log(format!("Could not open the pipe: {error}"));
                sleep(Duration::from_secs(5));
            }
        }
    }
}

/// Compares what is wanted with what there is, and acts on the difference.
struct Keeper {
    events: Sender<Event>,
    app: Option<Arc<Pipe>>,
    asleep: bool,
    /// Address of the AirPods to follow.
    wanted: Option<u64>,
    session: Option<Session>,
    trouble: Option<Trouble>,
    /// Number of sessions so far.
    count: u32,
}

struct Trouble {
    failures: u32,
    retry_at: Instant,
}

impl Keeper {
    fn run(&mut self, events: &Receiver<Event>) {
        loop {
            let event = match self.settle() {
                Some(pause) => events.recv_timeout(pause),
                None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::AppConnected(pipe)) => self.app = Some(pipe),
                Ok(Event::Order(Order::Follow(address))) => {
                    self.wanted = Some(address);
                    self.trouble = None;
                }
                Ok(Event::Order(Order::Switch(mode))) => {
                    if let Some(session) = &self.session {
                        log(format!("Asked for {mode:?}"));
                        session.send(&aap::set_mode(mode));
                    }
                }
                Ok(Event::AppGone) => {
                    self.app = None;
                    self.wanted = None;
                }
                Ok(Event::Session(number, happened)) => self.on_session(number, happened),
                Ok(Event::Sleep(done)) => {
                    self.asleep = true;
                    self.settle();
                    let _ = done.send(());
                }
                Ok(Event::Wake) => self.asleep = false,
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Returns how long to wait before calling it again, if nothing else happens.
    fn settle(&mut self) -> Option<Duration> {
        if self.session.as_ref().is_some_and(|s| self.asleep || Some(s.address) != self.wanted) {
            if let Some(session) = self.session.take() {
                session.end();
            }
            self.report(Report::Starting);
        }
        if let Some(address) = self.wanted.filter(|_| !self.asleep && self.session.is_none()) {
            let pause = self.trouble.as_ref().map(|t| t.retry_at.saturating_duration_since(Instant::now()));
            if pause.is_some_and(|pause| !pause.is_zero()) {
                return pause;
            }
            self.take_over(address);
        }
        if self.wanted.is_none() && !give_back() {
            return Some(RESTORE_PAUSE);
        }
        self.trouble.as_ref().filter(|_| self.session.is_none()).map(|_| PAUSE)
    }

    fn take_over(&mut self, address: u64) {
        self.report(Report::Starting);
        self.count += 1;
        match Session::start(self.count, address, &self.events) {
            Ok(session) => {
                self.session = Some(session);
                self.report(Report::Waiting);
            }
            Err(reason) => self.stumble(reason),
        }
    }

    fn stumble(&mut self, reason: String) {
        let failures = self.trouble.as_ref().map_or(0, |t| t.failures) + 1;
        log(format!("Attempt {failures} failed: {reason}"));
        if failures < ATTEMPTS {
            self.trouble = Some(Trouble { failures, retry_at: Instant::now() + PAUSE });
        } else {
            self.wanted = None;
            self.trouble = None;
            // First Bluetooth, then the bad news.
            give_back();
            self.report(Report::Failed(reason));
        }
    }

    fn on_session(&mut self, number: u32, happened: Happened) {
        let Some(session) = self.session.as_mut().filter(|s| s.number == number) else { return };
        match happened {
            Happened::Air(event) => {
                if let Some(report) = session.on_air(event) {
                    self.report(report);
                }
            }
            Happened::Ended => {
                let reason = session.shared.problem().unwrap_or_else(|| "Windows removed the virtual adapter".into());
                if session.since.elapsed() >= HEALTHY {
                    self.trouble = None;
                }
                if let Some(session) = self.session.take() {
                    session.end();
                }
                self.report(Report::Starting);
                self.stumble(reason);
            }
        }
    }

    /// Puts the adapter back on its own driver, if it is not there yet. The first call after a crash or a power cut
    /// repairs what they left behind.
    fn report(&self, report: Report) {
        if let Some(app) = &self.app {
            let _ = app.write_line(&report.to_line());
        }
    }
}

/// Puts the adapter back on its own driver, unless it is there already.
pub fn give_back() -> bool {
    let Some(adapter) = saved_adapter() else { return true };
    match driver::restore(&adapter) {
        Ok(how) => {
            log(format!("Bluetooth adapter {how}"));
            let _ = fs::remove_file(note());
            true
        }
        // The note stays for the next attempt.
        Err(error) => {
            log(format!("Could not restore the Bluetooth adapter: {error}"));
            false
        }
    }
}

/// Says which adapter is not on its own driver. It exists from before the change until after it is undone.
fn note() -> PathBuf {
    home::folder().join("adapter.txt")
}

fn save_adapter(adapter: &str) -> std::io::Result<()> {
    let mut file = File::create(note())?;
    file.write_all(adapter.as_bytes())?;
    // It has to survive a power cut right after this.
    file.sync_all()
}

fn saved_adapter() -> Option<String> {
    fs::read_to_string(note()).ok().map(|text| text.trim().to_owned()).filter(|id| !id.is_empty())
}

/// The adapter as a virtual one, from plugging it in to pulling it out.
struct Session {
    number: u32,
    address: u64,
    since: Instant,
    shared: Arc<Shared>,
    server: JoinHandle<()>,
    /// Port of the virtual USB hub.
    port: String,
    mode: Option<Mode>,
}

impl Session {
    fn start(number: u32, address: u64, events: &Sender<Event>) -> Result<Session, String> {
        let adapter = match saved_adapter() {
            Some(adapter) => adapter,
            None => driver::find_adapter()?,
        };
        if driver::service(&adapter).as_deref() != Some("WINUSB") {
            save_adapter(&adapter).map_err(|e| format!("could not save the adapter's name: {e}"))?;
            if driver::disconnect_all() > 0 {
                sleep(Duration::from_millis(1500));
            }
            if let Err(error) = driver::use_winusb(&adapter) {
                let _ = driver::restore(&adapter);
                return Err(error);
            }
        }
        let radio = open(&adapter)?;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| format!("could not listen: {e}"))?;
        let tcp_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let air = events.clone();
        let shared = Shared::new(Mux::new(address), move |event| {
            let _ = air.send(Event::Session(number, Happened::Air(event)));
        });
        let server = {
            let (shared, events) = (shared.clone(), events.clone());
            thread::spawn(move || {
                usbip::serve(&listener, Arc::new(radio), &shared, is_windows_itself);
                let _ = events.send(Event::Session(number, Happened::Ended));
            })
        };
        // The default receive mode of usbip-win2 0.9.8.1 can crash Windows
        // (https://github.com/vadimgrn/usbip-win2/issues/209). This one does not use that code.
        let plugged = run_usbip(&[
            "--tcp-port",
            &tcp_port.to_string(),
            "attach",
            "--remote",
            "127.0.0.1",
            "--bus-id",
            usbip::BUS_ID,
            "--once",
            "--terse",
            "--receive-mode",
            "low-latency",
        ]);
        match plugged {
            Ok(port) => {
                log("Bluetooth adapter taken over");
                Ok(Session { number, address, since: Instant::now(), shared, server, port, mode: None })
            }
            Err(error) => {
                shared.stop();
                let _ = server.join();
                Err(error)
            }
        }
    }

    fn end(self) {
        if !self.shared.stopped() {
            // The AirPods hear that the channel closes, then Windows sees the adapter being pulled out.
            self.shared.with_mux(Mux::close);
            sleep(Duration::from_millis(200));
            if let Err(error) = run_usbip(&["detach", "--port", &self.port]) {
                log(error);
            }
            self.shared.stop();
        }
        let _ = self.server.join();
    }

    fn send(&self, message: &[u8]) {
        self.shared.with_mux(|mux| mux.send(message));
    }

    /// Follows the conversation with the AirPods. Returns what the app should know.
    fn on_air(&mut self, event: mux::Event) -> Option<Report> {
        match event {
            mux::Event::Opened { .. } => {
                log("AirPods channel open");
                self.send(aap::HANDSHAKE);
            }
            mux::Event::Refused { result } => log(format!("AirPods refused the channel ({result})")),
            mux::Event::LinkUp { .. } => {}
            mux::Event::Closed | mux::Event::LinkDown { .. } => {
                self.mode = None;
                return Some(Report::Waiting);
            }
            mux::Event::Message(message) => match aap::parse(&message) {
                Notice::HandshakeAccepted => {
                    self.send(aap::FEATURES);
                    self.send(aap::SUBSCRIBE);
                }
                // With both earbuds in the case, some models keep quiet about the mode until one is taken out.
                Notice::EarDetection if self.mode.is_none() => self.send(aap::SUBSCRIBE),
                Notice::Mode(mode) if self.mode != Some(mode) => {
                    log(format!("Listening mode: {mode:?}"));
                    self.mode = Some(mode);
                    return Some(Report::Mode(mode));
                }
                _ => {}
            },
        }
        None
    }
}

fn open(adapter: &str) -> Result<Radio, String> {
    let deadline = Instant::now() + ADAPTER_TIMEOUT;
    loop {
        match Radio::open(adapter) {
            Ok(radio) => return Ok(radio),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => sleep(Duration::from_millis(250)),
        }
    }
}

fn run_usbip(args: &[&str]) -> Result<String, String> {
    run_command(&setup::usbip_exe(), args, USBIP_TIMEOUT)
}

/// Runs a program without a window and returns what it printed.
pub fn run_command(program: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => format!("{name} is not installed"),
            _ => format!("{name}: {e}"),
        })?;
    // These programs print a few words, far less than a pipe holds, so reading can wait until they are done.
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                return Err(format!("{name} did not finish"));
            }
        }
    };
    let mut text = String::new();
    let _ = child.stdout.take().map(|mut out| out.read_to_string(&mut text));
    if status.success() {
        return Ok(text.trim().to_owned());
    }
    let _ = child.stderr.take().map(|mut out| out.read_to_string(&mut text));
    Err(format!("{name}: {} ({status})", text.trim()))
}

/// The usbip-win2 driver connects from inside Windows, so the connection belongs to the System process. Any other
/// program would get the bare Bluetooth adapter.
fn is_windows_itself(client: SocketAddr) -> bool {
    const SYSTEM: u32 = 4;
    let owner = owner_of(client.port());
    if owner != Some(SYSTEM) {
        log(format!("USB/IP client belongs to process {owner:?}"));
    }
    owner == Some(SYSTEM)
}

/// The process that holds the TCP connection from this local port.
fn owner_of(port: u16) -> Option<u32> {
    let mut size = 0u32;
    let read = |table: Option<*mut core::ffi::c_void>, size: &mut u32| unsafe {
        GetExtendedTcpTable(table, size, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
    };
    read(None, &mut size);
    // Room for connections that are made in between.
    size += 4096;
    let mut table = vec![0u32; size as usize / 4];
    if read(Some(table.as_mut_ptr().cast()), &mut size) != NO_ERROR.0 {
        return None;
    }
    // A count, then the rows.
    const WIDTH: usize = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
    let (count, rows) = table.split_first()?;
    rows.chunks_exact(WIDTH)
        .take(*count as usize)
        .find(|row| u16::from_be(row[2] as u16) == port)
        .map(|row| row[WIDTH - 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    #[test]
    fn knows_which_process_a_connection_belongs_to() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert_eq!(owner_of(client.local_addr().unwrap().port()), Some(std::process::id()));
        assert!(!is_windows_itself(client.local_addr().unwrap()));
    }

    #[test]
    fn a_command_returns_its_output_or_its_error() {
        let cmd = driver::system_folder().join("cmd.exe");
        let run = |program: &Path, args: &[&str]| run_command(program, args, Duration::from_secs(10));
        assert_eq!(run(&cmd, &["/c", "echo 7"]), Ok("7".into()));
        assert!(run(&cmd, &["/c", "echo no 1>&2 & exit 3"]).unwrap_err().contains("no"));
        assert_eq!(run(Path::new(r"C:\none\usbip.exe"), &[]), Err("usbip.exe is not installed".into()));
    }
}
