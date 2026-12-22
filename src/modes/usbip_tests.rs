//! A whole session without hardware: a simulated adapter with simulated AirPods on one side,
//! and on the other side a USB/IP client that behaves like Windows.

use super::*;
use crate::modes::aap::{self, Notice};
use crate::modes::mux::LOCAL_CID;
use crate::modes::Mode;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

const ADDRESS: u64 = 0x0011_2233_4455;
const HANDLE: u16 = 0x0100;
/// The AirPods' end of our channel, and a channel that belongs to Windows.
const PODS_CID: u16 = 0x0A05;
const WINDOWS_CID: u16 = 0x0041;
/// Data packets the simulated controller can hold.
const BUFFERS: usize = 3;

#[derive(Default)]
struct Pipe {
    items: Mutex<VecDeque<Vec<u8>>>,
    changed: Condvar,
}

impl Pipe {
    fn push(&self, item: Vec<u8>) {
        self.items.lock().unwrap().push_back(item);
        self.changed.notify_all();
    }
}

#[derive(Default)]
struct Held {
    now: usize,
    most: usize,
}

struct Fake {
    description: Description,
    events: Pipe,
    data: Pipe,
    held: Mutex<Held>,
    mode: Mutex<Mode>,
    cancelled: AtomicBool,
}

impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            description: Description {
                vendor: 0x8087,
                product: 0x0029,
                release: 1,
                speed: 2,
                class: [0xE0, 1, 1],
                configurations: 1,
                configuration: 1,
                interfaces: vec![[0xE0, 1, 1]; 2],
                events_in: 0x81,
                data_in: 0x82,
                data_out: 0x02,
            },
            events: Pipe::default(),
            data: Pipe::default(),
            held: Mutex::default(),
            mode: Mutex::new(Mode::NoiseCancelling),
            cancelled: AtomicBool::new(false),
        })
    }

    fn deliver(&self, cid: u16, body: &[u8]) {
        let mut packet = (HANDLE | 0x2000).to_le_bytes().to_vec();
        packet.extend((body.len() as u16 + 4).to_le_bytes());
        packet.extend((body.len() as u16).to_le_bytes());
        packet.extend(cid.to_le_bytes());
        packet.extend(body);
        self.data.push(packet);
    }

    fn signal(&self, code: u8, id: u8, data: &[u8]) {
        let mut body = vec![code, id, data.len() as u8, 0];
        body.extend(data);
        self.deliver(1, &body);
    }

    fn airpods_receive(&self, cid: u16, body: &[u8]) {
        let [cid_low, cid_high] = LOCAL_CID.to_le_bytes();
        match cid {
            1 if body[0] == 0x02 => {
                assert_eq!(body[4..], [0x01, 0x10, cid_low, cid_high]);
                // "Still deciding", then yes.
                self.signal(0x03, body[1], &[0, 0, cid_low, cid_high, 1, 0, 2, 0]);
                self.signal(0x03, body[1], &[0x05, 0x0A, cid_low, cid_high, 0, 0, 0, 0]);
                self.signal(0x04, 0x31, &[cid_low, cid_high, 0, 0, 1, 2, 0, 4]);
            }
            1 if body[0] == 0x04 => {
                self.signal(0x05, body[1], &[cid_low, cid_high, 0, 0, 0, 0]);
            }
            1 => {}
            PODS_CID if body == aap::HANDSHAKE => {
                self.deliver(LOCAL_CID, &[1, 0, 4, 0, 0, 0, 1, 0]);
            }
            PODS_CID if body == aap::SUBSCRIBE => {
                self.deliver(LOCAL_CID, &aap::set_mode(*self.mode.lock().unwrap()));
            }
            PODS_CID => {
                if let Notice::Mode(mode) = aap::parse(body) {
                    *self.mode.lock().unwrap() = mode;
                    self.deliver(LOCAL_CID, body);
                }
            }
            // Whatever Windows sends comes back.
            other => self.deliver(other, body),
        }
    }

    /// Reports finished packets a little later, like a radio does.
    fn complete_packets(&self) {
        while !self.cancelled.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
            let done = std::mem::take(&mut self.held.lock().unwrap().now);
            if done > 0 {
                self.events.push(vec![0x13, 5, 1, HANDLE as u8, (HANDLE >> 8) as u8, done as u8, 0]);
            }
        }
    }
}

impl Controller for Fake {
    fn description(&self) -> &Description {
        &self.description
    }

    fn control(&self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, UsbError> {
        match setup[..2] {
            [0x80, 0x06] => {
                data[..4].copy_from_slice(&[18, 1, 0, 2]);
                Ok(4)
            }
            [0x20, 0x00] => Ok(data.len()),
            _ => Err(UsbError::Stalled("unknown".into())),
        }
    }

    fn read(&self, endpoint: u8, buffer: &mut [u8]) -> Result<usize, UsbError> {
        let pipe = if endpoint == 0x81 { &self.events } else { &self.data };
        let mut items = pipe.items.lock().unwrap();
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(UsbError::Cancelled);
            }
            if let Some(mut item) = items.pop_front() {
                let n = item.len().min(buffer.len());
                buffer[..n].copy_from_slice(&item[..n]);
                if item.len() > n {
                    items.push_front(item.split_off(n));
                }
                return Ok(n);
            }
            items = pipe.changed.wait_timeout(items, Duration::from_millis(10)).unwrap().0;
        }
    }

    fn write(&self, endpoint: u8, data: &[u8]) -> Result<(), UsbError> {
        assert_eq!(endpoint, 0x02);
        {
            let mut held = self.held.lock().unwrap();
            held.now += 1;
            held.most = held.most.max(held.now);
        }
        self.airpods_receive(u16::from_le_bytes([data[6], data[7]]), &data[8..]);
        Ok(())
    }

    fn reset(&self, _: u8) {}

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

struct Reply {
    command: u32,
    seq: u32,
    status: i32,
    data: Vec<u8>,
}

struct Client {
    stream: TcpStream,
    seq: u32,
    incoming: HashMap<u32, u8>,
}

impl Client {
    fn connect(port: u16) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = vec![0x01, 0x11, 0x80, 0x03, 0, 0, 0, 0];
        request.extend(b"1-1");
        request.resize(8 + 32, 0);
        stream.write_all(&request).unwrap();
        let mut reply = [0u8; 8 + 312];
        stream.read_exact(&mut reply).unwrap();
        assert_eq!(reply[..8], [0x01, 0x11, 0, 3, 0, 0, 0, 0]);
        assert_eq!(&reply[8 + 256..8 + 260], b"1-1\0");
        // Speed, then vendor and product.
        assert_eq!(reply[8 + 296..8 + 304], [0, 0, 0, 2, 0x80, 0x87, 0x00, 0x29]);
        assert_eq!(reply[8 + 311], 2);
        Self { stream, seq: 0, incoming: HashMap::new() }
    }

    fn submit(&mut self, endpoint: u8, length: usize, setup: [u8; 8], payload: &[u8]) -> u32 {
        self.seq += 1;
        let incoming = endpoint & 0x80 != 0;
        let mut out = vec![0u8; 48];
        for (at, value) in [
            (0, 1),
            (4, self.seq),
            (8, 0x0001_0001),
            (12, incoming as u32),
            (16, (endpoint & 0x0F) as u32),
            (24, length as u32),
            (32, u32::MAX),
        ] {
            out[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        out[40..48].copy_from_slice(&setup);
        out.extend_from_slice(payload);
        self.stream.write_all(&out).unwrap();
        if incoming {
            self.incoming.insert(self.seq, endpoint);
        }
        self.seq
    }

    fn listen(&mut self) {
        // Windows keeps a few reads open. Event reads are as small as one USB packet.
        for _ in 0..2 {
            self.submit(0x81, 16, [0; 8], &[]);
            self.submit(0x82, 1028, [0; 8], &[]);
        }
    }

    fn unlink(&mut self, target: u32) -> u32 {
        self.seq += 1;
        let mut out = [0u8; 48];
        out[3] = 2;
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[20..24].copy_from_slice(&target.to_be_bytes());
        self.stream.write_all(&out).unwrap();
        self.seq
    }

    fn reply(&mut self) -> Reply {
        let mut head = [0u8; 48];
        self.stream.read_exact(&mut head).unwrap();
        let field = |at: usize| u32::from_be_bytes(head[at..at + 4].try_into().unwrap());
        let (command, seq) = (field(0), field(4));
        let mut data = Vec::new();
        if command == 3 {
            // Anything but 0 would make the real driver expect a packet list.
            assert_eq!(field(32), 0);
            if self.incoming.contains_key(&seq) {
                data = vec![0u8; field(24) as usize];
                self.stream.read_exact(&mut data).unwrap();
            }
        }
        Reply { command, seq, status: field(20) as i32, data }
    }
}

struct Session {
    client: Client,
    fake: Arc<Fake>,
    shared: Arc<Shared>,
    heard: Receiver<Event>,
    server: JoinHandle<()>,
}

fn start() -> Session {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Fake::new();
    let (sender, heard) = channel();
    let shared = Shared::new(Mux::new(ADDRESS), move |event| drop(sender.send(event)));
    let server = {
        let (fake, shared) = (fake.clone(), shared.clone());
        thread::spawn(move || serve(&listener, fake, &shared, |_| true))
    };
    Session { client: Client::connect(port), fake, shared, heard, server }
}

impl Session {
    fn finish(self) {
        let stopping = Instant::now();
        self.shared.stop();
        self.server.join().unwrap();
        assert!(stopping.elapsed() < Duration::from_secs(2), "slow to stop");
        assert_eq!(self.shared.problem(), None);
    }
}

#[test]
fn modes_change_while_windows_streams_and_windows_notices_nothing() {
    const PACKETS: usize = 3000;
    let mut session = start();
    let radio = session.fake.clone();
    let completer = thread::spawn(move || radio.complete_packets());

    // Our side: open the channel, then go through the four modes.
    let (shared, heard) = (session.shared.clone(), std::mem::replace(&mut session.heard, channel().1));
    let driver = thread::spawn(move || {
        let mut seen = Vec::new();
        let mut plan = vec![Mode::Off, Mode::Transparency, Mode::Adaptive, Mode::NoiseCancelling];
        plan.reverse();
        let end = Instant::now() + Duration::from_secs(15);
        while let Ok(event) = heard.recv_timeout(end.saturating_duration_since(Instant::now())) {
            match event {
                Event::Opened { remote } => {
                    assert_eq!(remote, PODS_CID);
                    shared.with_mux(|m| m.send(aap::HANDSHAKE));
                }
                Event::Message(bytes) => match aap::parse(&bytes) {
                    Notice::HandshakeAccepted => {
                        shared.with_mux(|m| m.send(aap::FEATURES));
                        shared.with_mux(|m| m.send(aap::SUBSCRIBE));
                    }
                    Notice::Mode(mode) => {
                        seen.push(mode);
                        match plan.pop() {
                            Some(next) => shared.with_mux(|m| m.send(&aap::set_mode(next))),
                            None => return seen,
                        };
                    }
                    other => panic!("unexpected {other:?}"),
                },
                _ => {}
            }
        }
        panic!("the modes did not change in time, saw {seen:?}");
    });

    let client = &mut session.client;
    client.listen();
    let mut buffer_size = vec![0x0E, 11, 1, 0x05, 0x10, 0, 0xFD, 0x03, 0];
    buffer_size.extend([BUFFERS as u8, 0, 0, 0]);
    session.fake.events.push(buffer_size.clone());
    let mut connected = vec![0x03, 11, 0, HANDLE as u8, (HANDLE >> 8) as u8];
    connected.extend(&ADDRESS.to_le_bytes()[..6]);
    connected.extend([1, 0]);
    session.fake.events.push(connected.clone());
    session.fake.events.push(vec![0x08, 4, 0, HANDLE as u8, (HANDLE >> 8) as u8, 1]);

    // Windows' side: keep the link as full as its own count allows.
    let (mut free, mut sent, mut echoed, mut completed) = (0, 0, 0, 0);
    let mut events: Vec<u8> = Vec::new();
    let mut others = 0;
    let mut encrypted = false;
    while echoed < PACKETS || completed < PACKETS || !driver.is_finished() {
        while encrypted && free > 0 && sent < PACKETS {
            let body = (sent as u32).to_le_bytes();
            let mut packet = HANDLE.to_le_bytes().to_vec();
            packet.extend([8, 0, 4, 0]);
            packet.extend(WINDOWS_CID.to_le_bytes());
            packet.extend(body);
            client.submit(0x02, packet.len(), [0; 8], &packet);
            sent += 1;
            free -= 1;
            if sent % 100 == 0 {
                // Leave time for the channel to open while the stream runs.
                thread::sleep(Duration::from_millis(40));
            }
        }
        if driver.is_finished() && echoed == PACKETS && completed == PACKETS {
            break;
        }
        if echoed == PACKETS && completed == PACKETS {
            thread::sleep(Duration::from_millis(5));
            continue;
        }
        let reply = client.reply();
        assert_eq!((reply.command, reply.status), (3, 0));
        let Some(endpoint) = client.incoming.remove(&reply.seq) else { continue };
        if endpoint == 0x81 {
            client.submit(0x81, 16, [0; 8], &[]);
            events.extend(&reply.data);
            while events.len() >= 2 && events.len() >= 2 + events[1] as usize {
                let rest = events.split_off(2 + events[1] as usize);
                let event = std::mem::replace(&mut events, rest);
                match event[0] {
                    0x13 => {
                        let count = u16::from_le_bytes([event[5], event[6]]) as usize;
                        assert!(count > 0);
                        completed += count;
                        free += count;
                        assert!(completed <= sent, "told about a packet that is not ours");
                    }
                    0x0E => {
                        assert_eq!(event, buffer_size);
                        free = BUFFERS;
                        others += 1;
                    }
                    0x03 => {
                        assert_eq!(event, connected);
                        others += 1;
                    }
                    0x08 => {
                        encrypted = true;
                        others += 1;
                    }
                    other => panic!("unexpected event {other:#x}"),
                }
            }
        } else {
            client.submit(0x82, 1028, [0; 8], &[]);
            let mut expected = (HANDLE | 0x2000).to_le_bytes().to_vec();
            expected.extend([8, 0, 4, 0]);
            expected.extend(WINDOWS_CID.to_le_bytes());
            expected.extend((echoed as u32).to_le_bytes());
            assert_eq!(reply.data, expected, "a packet of Windows changed, or came out of order");
            echoed += 1;
        }
    }

    assert_eq!(others, 3);
    assert_eq!(
        driver.join().unwrap(),
        [Mode::NoiseCancelling, Mode::Off, Mode::Transparency, Mode::Adaptive, Mode::NoiseCancelling]
    );
    let most = session.fake.held.lock().unwrap().most;
    assert!(most <= BUFFERS, "{most} packets in a controller that holds {BUFFERS}");
    session.fake.cancelled.store(true, Ordering::SeqCst);
    completer.join().unwrap();
    session.finish();
}

#[test]
fn control_requests_are_answered_and_refusals_reach_windows() {
    let mut session = start();
    let client = &mut session.client;
    let ask = client.submit(0x80, 18, [0x80, 6, 0, 1, 0, 0, 18, 0], &[]);
    let reply = client.reply();
    assert_eq!((reply.seq, reply.status, reply.data), (ask, 0, vec![18, 1, 0, 2]));

    let hci = client.submit(0x00, 3, [0x20, 0, 0, 0, 0, 0, 3, 0], &[3, 0x0C, 0]);
    let reply = client.reply();
    assert_eq!((reply.seq, reply.status), (hci, 0));

    let voice = client.submit(0x00, 0, [0x01, 0x0B, 1, 0, 1, 0, 0, 0], &[]);
    let reply = client.reply();
    assert_eq!((reply.seq, reply.status), (voice, EPIPE));
    session.finish();
}

#[test]
fn a_cancelled_read_is_never_answered_and_its_data_goes_to_the_next_one() {
    let mut session = start();
    let client = &mut session.client;
    let first = client.submit(0x81, 16, [0; 8], &[]);
    thread::sleep(Duration::from_millis(50));
    let unlink = client.unlink(first);
    let reply = client.reply();
    assert_eq!((reply.command, reply.seq, reply.status), (4, unlink, ECONNRESET));
    // A second cancel finds nothing.
    let unlink = client.unlink(first);
    let reply = client.reply();
    assert_eq!((reply.command, reply.seq, reply.status), (4, unlink, 0));

    session.fake.events.push(vec![0x0F, 4, 0, 1, 3, 0x0C]);
    let second = client.submit(0x81, 16, [0; 8], &[]);
    let reply = client.reply();
    assert_eq!((reply.seq, reply.data), (second, vec![0x0F, 4, 0, 1, 3, 0x0C]));
    session.finish();
}

#[test]
fn bytes_that_are_not_bluetooth_data_pass_as_they_came() {
    let mut session = start();
    let client = &mut session.client;
    session.fake.data.push(vec![0xFF, 2, 6]);
    let read = client.submit(0x82, 1028, [0; 8], &[]);
    let reply = client.reply();
    assert_eq!((reply.seq, reply.data), (read, vec![0xFF, 2, 6]));
    session.finish();
}

#[test]
fn the_session_ends_when_windows_removes_the_adapter() {
    let mut session = start();
    session.client.listen();
    session.client.stream.shutdown(Shutdown::Both).unwrap();
    let start = Instant::now();
    session.server.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(session.shared.stopped());
}

#[test]
fn only_a_trusted_client_gets_the_adapter() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let shared = Shared::new(Mux::new(ADDRESS), |_| {});
    let server = {
        let shared = shared.clone();
        thread::spawn(move || serve(&listener, Fake::new(), &shared, |_| false))
    };
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = stream.write_all(&[0x01, 0x11, 0x80, 0x05, 0, 0, 0, 0]);
    // Closed or reset, but no answer.
    assert!(!matches!(stream.read(&mut [0u8; 8]), Ok(1..)));
    shared.stop();
    server.join().unwrap();
}
