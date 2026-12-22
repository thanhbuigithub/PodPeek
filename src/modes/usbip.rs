//! Offers the Bluetooth adapter to the virtual USB port on this computer (USB/IP 1.1.1), and lets `Mux` look at the
//! traffic on its way through.

use super::mux::{Event, Mux, Verdict};
use crate::home::log;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::windows::io::AsRawSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::CancelIoEx;

pub const BUS_ID: &str = "1-1";
const VERSION: u16 = 0x0111;

const EPIPE: i32 = -32;
const ENODEV: i32 = -19;
const EPROTO: i32 = -71;
const ECONNRESET: i32 = -104;

/// How long a Windows packet may wait for a free controller buffer. Only a wrong count can
/// make it wait this long, and then sending is better than stopping the sound.
const ROOM_TIMEOUT: Duration = Duration::from_millis(150);
const GREETING_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbError {
    /// The transfer was cancelled because the session ends.
    Cancelled,
    /// The device refused this one transfer.
    Stalled(String),
    Gone(String),
}

#[derive(Debug, Clone)]
pub struct Description {
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    /// USB/IP speed: 2 = full, 3 = high.
    pub speed: u32,
    pub class: [u8; 3],
    pub configurations: u8,
    pub configuration: u8,
    pub interfaces: Vec<[u8; 3]>,
    pub events_in: u8,
    pub data_in: u8,
    pub data_out: u8,
}

/// The Bluetooth adapter as a USB device.
pub trait Controller: Send + Sync {
    fn description(&self) -> &Description;
    fn control(&self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, UsbError>;
    fn read(&self, endpoint: u8, buffer: &mut [u8]) -> Result<usize, UsbError>;
    fn write(&self, endpoint: u8, data: &[u8]) -> Result<(), UsbError>;
    fn reset(&self, endpoint: u8);
    /// Makes running reads and writes return.
    fn cancel(&self);
}

struct Outgoing {
    seq: u32,
    endpoint: u8,
    data: Vec<u8>,
    since: Instant,
}

struct State {
    mux: Mux,
    outgoing: VecDeque<Outgoing>,
}

pub struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    stop: AtomicBool,
    connection: Mutex<Option<TcpStream>>,
    problem: Mutex<Option<String>>,
    notify: Box<dyn Fn(Event) + Send + Sync>,
}

impl Shared {
    /// `notify` hears what happens on the AirPods' channel. It must not block.
    pub fn new(mux: Mux, notify: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State { mux, outgoing: VecDeque::new() }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            connection: Mutex::new(None),
            problem: Mutex::new(None),
            notify: Box::new(notify),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `f` on the mux and lets the sender look for new work.
    pub fn with_mux<T>(&self, f: impl FnOnce(&mut Mux) -> T) -> T {
        let mut state = self.state();
        let result = f(&mut state.mux);
        // Under the lock, so events keep their order.
        while let Some(event) = state.mux.take_event() {
            (self.notify)(event);
        }
        drop(state);
        self.changed.notify_all();
        result
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // Whoever holds the lock has either seen the flag or is waiting by the time it is free.
        drop(self.state());
        self.changed.notify_all();
        if let Some(connection) = &*self.connection.lock().unwrap_or_else(|e| e.into_inner()) {
            // From now on every read and write fails. One that is already waiting has to be cancelled.
            let _ = connection.shutdown(Shutdown::Both);
            let _ = unsafe { CancelIoEx(HANDLE(connection.as_raw_socket() as _), None) };
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn fail(&self, message: String) {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(message);
        self.stop();
    }
}

/// Serves until one client attached and left again, or until `shared` is stopped. The adapter is handed only to a
/// client that `is_trusted`: any program on this computer can connect.
pub fn serve(
    listener: &TcpListener,
    controller: Arc<dyn Controller>,
    shared: &Arc<Shared>,
    is_trusted: fn(SocketAddr) -> bool,
) {
    if let Err(e) = listener.set_nonblocking(true) {
        return shared.fail(format!("listener: {e}"));
    }
    while !shared.stopped() {
        match listener.accept() {
            Ok((_, client)) if !is_trusted(client) => log("Refused an unknown USB/IP client"),
            Ok((stream, _)) => match greet(stream, controller.description()) {
                Ok(Some(stream)) => {
                    run(stream, controller, shared);
                    return;
                }
                Ok(None) => {}
                Err(e) => log(format!("USB/IP greeting failed: {e}")),
            },
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return shared.fail(format!("accept: {e}")),
        }
    }
}

/// Answers the first request. Returns the stream when the client imports the device.
fn greet(mut stream: TcpStream, device: &Description) -> io::Result<Option<TcpStream>> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(GREETING_TIMEOUT))?;
    let mut request = [0u8; 8];
    stream.read_exact(&mut request)?;
    let reply = |code: u16, status: u32| {
        let mut out = VERSION.to_be_bytes().to_vec();
        out.extend(code.to_be_bytes());
        out.extend(status.to_be_bytes());
        out
    };
    match u16::from_be_bytes([request[2], request[3]]) {
        0x8005 => {
            let mut out = reply(0x0005, 0);
            out.extend(1u32.to_be_bytes());
            out.extend(describe(device));
            for interface in &device.interfaces {
                out.extend(interface);
                out.push(0);
            }
            stream.write_all(&out)?;
            Ok(None)
        }
        0x8003 => {
            let mut bus = [0u8; 32];
            stream.read_exact(&mut bus)?;
            if bus.split(|b| *b == 0).next() != Some(BUS_ID.as_bytes()) {
                stream.write_all(&reply(0x0003, 1))?;
                return Ok(None);
            }
            let mut out = reply(0x0003, 0);
            out.extend(describe(device));
            stream.write_all(&out)?;
            stream.set_read_timeout(None)?;
            Ok(Some(stream))
        }
        _ => Ok(None),
    }
}

fn describe(device: &Description) -> Vec<u8> {
    let mut out = vec![0u8; 256 + 32];
    let path = b"/sys/devices/pci0000:00/usb1/1-1";
    out[..path.len()].copy_from_slice(path);
    out[256..256 + BUS_ID.len()].copy_from_slice(BUS_ID.as_bytes());
    for number in [1, 1, device.speed] {
        out.extend(number.to_be_bytes());
    }
    for number in [device.vendor, device.product, device.release] {
        out.extend(number.to_be_bytes());
    }
    out.extend(device.class);
    out.extend([device.configuration, device.configurations, device.interfaces.len() as u8]);
    out
}

struct Request {
    seq: u32,
    length: usize,
    setup: [u8; 8],
    data: Vec<u8>,
}

/// Reads Windows asked for that have no answer yet.
#[derive(Default)]
struct Waiting {
    reads: Mutex<VecDeque<(u32, usize)>>,
    changed: Condvar,
}

impl Waiting {
    fn lock(&self) -> MutexGuard<'_, VecDeque<(u32, usize)>> {
        self.reads.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, seq: u32, length: usize) {
        self.lock().push_back((seq, length));
        self.changed.notify_all();
    }

    fn remove(&self, seq: u32) -> bool {
        let mut reads = self.lock();
        let before = reads.len();
        reads.retain(|(s, _)| *s != seq);
        reads.len() != before
    }

    /// Waits for a read. `take` removes it from the queue.
    fn next(&self, shared: &Shared, take: bool) -> Option<(u32, usize)> {
        let mut reads = self.lock();
        while !shared.stopped() {
            let front = if take { reads.pop_front() } else { reads.front().copied() };
            if front.is_some() {
                return front;
            }
            reads = self.changed.wait(reads).unwrap_or_else(|e| e.into_inner());
        }
        None
    }
}

#[derive(Clone)]
struct Replies(Arc<Mutex<TcpStream>>);

impl Replies {
    fn submit(&self, seq: u32, status: i32, length: usize, data: &[u8]) {
        let mut out = vec![0u8; 48];
        out[0..4].copy_from_slice(&3u32.to_be_bytes());
        out[4..8].copy_from_slice(&seq.to_be_bytes());
        out[20..24].copy_from_slice(&status.to_be_bytes());
        out[24..28].copy_from_slice(&(length as u32).to_be_bytes());
        // The packet count stays 0. The driver reads anything else as an isochronous transfer.
        out.extend_from_slice(data);
        self.write(&out);
    }

    fn unlink(&self, seq: u32, status: i32) {
        let mut out = [0u8; 48];
        out[0..4].copy_from_slice(&4u32.to_be_bytes());
        out[4..8].copy_from_slice(&seq.to_be_bytes());
        out[20..24].copy_from_slice(&status.to_be_bytes());
        self.write(&out);
    }

    /// Refuses a voice transfer, with the packet list the client expects back.
    fn refuse_isochronous(&self, seq: u32, packets: &[u8]) {
        let count = (packets.len() / 16) as u32;
        let mut out = vec![0u8; 48];
        out[0..4].copy_from_slice(&3u32.to_be_bytes());
        out[4..8].copy_from_slice(&seq.to_be_bytes());
        out[20..24].copy_from_slice(&EPIPE.to_be_bytes());
        out[32..36].copy_from_slice(&count.to_be_bytes());
        out[36..40].copy_from_slice(&count.to_be_bytes());
        for packet in packets.chunks_exact(16) {
            out.extend_from_slice(&packet[..8]);
            out.extend(0u32.to_be_bytes());
            out.extend(EPIPE.to_be_bytes());
        }
        self.write(&out);
    }

    /// A failed write means the client left. The read side notices that too and ends.
    fn write(&self, bytes: &[u8]) {
        let _ = self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(bytes);
    }
}

fn run(stream: TcpStream, controller: Arc<dyn Controller>, shared: &Arc<Shared>) {
    let (Ok(writer), Ok(own)) = (stream.try_clone(), stream.try_clone()) else {
        return shared.fail("could not duplicate the connection".into());
    };
    *shared.connection.lock().unwrap_or_else(|e| e.into_inner()) = Some(own);
    if shared.stopped() {
        return;
    }
    let replies = Replies(Arc::new(Mutex::new(writer)));
    let events = Arc::new(Waiting::default());
    let data = Arc::new(Waiting::default());
    let (control, control_jobs) = std::sync::mpsc::channel::<Request>();

    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    {
        let (controller, replies) = (controller.clone(), replies.clone());
        workers.push(thread::spawn(move || {
            for request in control_jobs {
                answer_control(&*controller, &replies, request);
            }
        }));
    }
    {
        let (controller, replies, shared) = (controller.clone(), replies.clone(), shared.clone());
        workers.push(thread::spawn(move || send_outgoing(&*controller, &replies, &shared)));
    }
    for (waiting, is_events) in [(&events, true), (&data, false)] {
        let (controller, replies) = (controller.clone(), replies.clone());
        let (shared, waiting) = (shared.clone(), waiting.clone());
        workers.push(thread::spawn(move || {
            forward_incoming(&*controller, &replies, &shared, &waiting, is_events);
        }));
    }

    let ended = read_requests(&stream, &*controller, &replies, shared, &control, &events, &data);
    if let (Err(error), false) = (ended, shared.stopped()) {
        log(format!("The virtual adapter is gone: {error}"));
    }

    drop(control);
    shared.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while workers.iter().any(|w| !w.is_finished()) && Instant::now() < deadline {
        // Repeated, because a worker can start one more transfer after the first cancel.
        controller.cancel();
        events.changed.notify_all();
        data.changed.notify_all();
        thread::sleep(Duration::from_millis(30));
    }
}

fn read_requests(
    mut stream: &TcpStream,
    controller: &dyn Controller,
    replies: &Replies,
    shared: &Shared,
    control: &std::sync::mpsc::Sender<Request>,
    events: &Waiting,
    data: &Waiting,
) -> io::Result<()> {
    let device = controller.description();
    loop {
        let mut head = [0u8; 48];
        stream.read_exact(&mut head)?;
        let field = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let seq = field(4);
        match field(0) {
            1 => {
                let incoming = field(12) == 1;
                let endpoint = field(16) as u8 & 0x0F;
                let length = field(24) as usize;
                let packets = field(32) as i32;
                if length > 1 << 20 || packets > 1024 {
                    return Err(io::Error::other(format!("bad request: {length} bytes")));
                }
                let mut payload = vec![0u8; if incoming { 0 } else { length }];
                stream.read_exact(&mut payload)?;
                if packets > 0 {
                    let mut list = vec![0u8; packets as usize * 16];
                    stream.read_exact(&mut list)?;
                    replies.refuse_isochronous(seq, &list);
                    continue;
                }
                let mut setup = [0u8; 8];
                setup.copy_from_slice(&head[40..48]);
                match (endpoint, incoming) {
                    (0, _) => {
                        let _ = control.send(Request { seq, length, setup, data: payload });
                    }
                    (_, false) => {
                        shared.state().outgoing.push_back(Outgoing {
                            seq,
                            endpoint,
                            data: payload,
                            since: Instant::now(),
                        });
                        shared.changed.notify_all();
                    }
                    (n, true) if n | 0x80 == device.events_in => events.push(seq, length),
                    (n, true) if n | 0x80 == device.data_in => data.push(seq, length),
                    _ => replies.submit(seq, EPIPE, 0, &[]),
                }
            }
            2 => {
                let target = field(20);
                let mut state = shared.state();
                let before = state.outgoing.len();
                state.outgoing.retain(|o| o.seq != target);
                let removed = state.outgoing.len() != before;
                drop(state);
                let removed = removed || events.remove(target) || data.remove(target);
                // 0 says that the request had finished before it could be cancelled.
                replies.unlink(seq, if removed { ECONNRESET } else { 0 });
            }
            other => return Err(io::Error::other(format!("unknown command {other:#x}"))),
        }
    }
}

fn answer_control(controller: &dyn Controller, replies: &Replies, mut request: Request) {
    let incoming = request.setup[0] & 0x80 != 0;
    if incoming {
        request.data = vec![0u8; request.length];
    }
    match controller.control(request.setup, &mut request.data) {
        Ok(n) if incoming => {
            let n = n.min(request.length);
            replies.submit(request.seq, 0, n, &request.data[..n]);
        }
        Ok(n) => replies.submit(request.seq, 0, n, &[]),
        Err(e) => {
            log(format!("USB request {:02X?} refused: {e:?}", request.setup));
            replies.submit(request.seq, EPIPE, 0, &[]);
        }
    }
}

/// The only place that writes data to the controller, so packets leave in the order counted.
fn send_outgoing(controller: &dyn Controller, replies: &Replies, shared: &Shared) {
    let data_out = controller.description().data_out & 0x0F;
    let mut state = shared.state();
    while !shared.stopped() {
        let now = Instant::now();
        state.mux.tick(now);
        if let Some(packet) = state.mux.next_own() {
            drop(state);
            if let Err(e) = controller.write(data_out, &packet) {
                return shared.fail(format!("could not send our own packet: {e:?}"));
            }
            state = shared.state();
            continue;
        }
        let ready = state.outgoing.front().is_some_and(|o| {
            o.endpoint != data_out || state.mux.has_room_for(&o.data) || now >= o.since + ROOM_TIMEOUT
        });
        if ready {
            let Some(next) = state.outgoing.pop_front() else { continue };
            if next.endpoint == data_out {
                state.mux.windows_sends(&next.data);
            }
            drop(state);
            match controller.write(next.endpoint, &next.data) {
                Ok(()) => replies.submit(next.seq, 0, next.data.len(), &[]),
                Err(UsbError::Cancelled) => return,
                Err(UsbError::Stalled(e)) => {
                    log(format!("USB write refused: {e}"));
                    controller.reset(next.endpoint);
                    replies.submit(next.seq, EPROTO, 0, &[]);
                }
                Err(UsbError::Gone(e)) => {
                    replies.submit(next.seq, ENODEV, 0, &[]);
                    return shared.fail(format!("adapter gone: {e}"));
                }
            }
            state = shared.state();
            continue;
        }
        let room_at = state.outgoing.front().map(|o| o.since + ROOM_TIMEOUT);
        let next = [state.mux.deadline(), room_at].into_iter().flatten().min();
        state = match next {
            Some(at) => {
                let wait = at.saturating_duration_since(now);
                shared.changed.wait_timeout(state, wait).unwrap_or_else(|e| e.into_inner()).0
            }
            None => shared.changed.wait(state).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

fn forward_incoming(
    controller: &dyn Controller,
    replies: &Replies,
    shared: &Shared,
    waiting: &Waiting,
    is_events: bool,
) {
    let device = controller.description();
    let endpoint = if is_events { device.events_in } else { device.data_in };
    let mut held: Vec<u8> = Vec::new();
    let mut stalls = 0;
    // The length of the next read is the length Windows asked for, so the controller sees
    // the same transfers as without us.
    while let Some((_, length)) = waiting.next(shared, false) {
        let mut buffer = vec![0u8; length.max(1)];
        let n = match controller.read(endpoint, &mut buffer) {
            Ok(n) => n,
            Err(UsbError::Cancelled) if shared.stopped() => return,
            Err(UsbError::Cancelled) => continue,
            Err(UsbError::Gone(e)) => return shared.fail(format!("adapter gone: {e}")),
            Err(UsbError::Stalled(e)) => {
                stalls += 1;
                log(format!("USB read from {endpoint:#04x} refused ({stalls}): {e}"));
                if stalls > 8 {
                    return shared.fail("the adapter refuses to be read".into());
                }
                controller.reset(endpoint);
                thread::sleep(Duration::from_millis(20));
                continue;
            }
        };
        stalls = 0;
        held.extend_from_slice(&buffer[..n]);
        let packets =
            shared.with_mux(|mux| if is_events { filter_events(mux, &mut held) } else { filter_data(mux, &mut held) });
        for packet in packets {
            let mut rest = &packet[..];
            loop {
                let Some((seq, length)) = waiting.next(shared, true) else { return };
                let (now, later) = rest.split_at(rest.len().min(length));
                replies.submit(seq, 0, now.len(), now);
                if later.is_empty() {
                    break;
                }
                rest = later;
            }
        }
    }
}

/// Takes the complete events out of `held` and returns what Windows gets.
fn filter_events(mux: &mut Mux, held: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while held.len() >= 2 && held.len() >= 2 + held[1] as usize {
        let rest = held.split_off(2 + held[1] as usize);
        let event = std::mem::replace(held, rest);
        match mux.on_event(&event, Instant::now()) {
            Verdict::Pass => out.push(event),
            Verdict::Replace(other) => out.push(other),
            Verdict::Swallow => {}
        }
    }
    out
}

/// Same for data. Whatever is not from the AirPods goes through as it came: other devices,
/// and an Intel adapter's own start-up messages, which are not data packets at all.
fn filter_data(mux: &mut Mux, held: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while !held.is_empty() {
        let Some(length) = mux.target_packet_len(held) else {
            out.push(std::mem::take(held));
            break;
        };
        if held.len() < length {
            break;
        }
        let rest = held.split_off(length);
        let packet = std::mem::replace(held, rest);
        match mux.on_acl(&packet, Instant::now()) {
            Verdict::Pass => out.push(packet),
            Verdict::Replace(other) => out.push(other),
            Verdict::Swallow => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "usbip_tests.rs"]
mod tests;
