//! Adds one L2CAP channel (Apple's PSM 0x1001) to the AirPods link that Windows already has.
//!
//! Everything here is pure: bytes in, bytes out, no I/O and no clock of its own.
//! Traffic of every other device, and of every other channel, passes through unchanged.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const PSM_AAP: u16 = 0x1001;
const SIGNALING: u16 = 0x0001;
/// Our end of the channel. Windows hands out its own channel numbers from 0x0040 upwards.
pub const LOCAL_CID: u16 = 0x7F01;

const CONNECT_DELAY: Duration = Duration::from_millis(1000);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ATTEMPTS: u32 = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Hand the bytes to Windows as they came.
    Pass,
    /// Hand these bytes to Windows instead.
    Replace(Vec<u8>),
    /// Windows must not see this.
    Swallow,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    LinkUp { handle: u16 },
    LinkDown { reason: u8 },
    Opened { remote: u16 },
    Refused { result: u16 },
    Closed,
    Message(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    Closed,
    Connecting { id: u8, since: Instant },
    Configuring { remote: u16, id: u8, ours_done: bool, theirs_done: bool, since: Instant },
    Open { remote: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Windows,
    Us,
}

struct Link {
    handle: u16,
    open_at: Option<Instant>,
    attempts: u32,
    channel: Channel,
    /// Who sent each packet the controller still holds, oldest first.
    in_flight: VecDeque<Owner>,
    /// Bytes of a Windows packet still to come. Nothing may be sent in between.
    windows_pending: usize,
    outgoing: VecDeque<Vec<u8>>,
    partial: Option<Partial>,
}

/// A packet for us, or a signaling packet, that arrives in several pieces.
struct Partial {
    cid: u16,
    length: usize,
    body: Vec<u8>,
}

pub struct Mux {
    /// Bluetooth address, least significant byte first, as the controller writes it.
    target: [u8; 6],
    link: Option<Link>,
    /// Packets in flight on the other classic links. They share the controller's buffers.
    others: HashMap<u16, usize>,
    buffers: usize,
    next_id: u8,
    events: VecDeque<Event>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

impl Mux {
    pub fn new(address: u64) -> Self {
        let bytes = address.to_le_bytes();
        Self {
            target: [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]],
            link: None,
            others: HashMap::new(),
            buffers: 4,
            next_id: 0xE0,
            events: VecDeque::new(),
        }
    }

    pub fn take_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Queues a message for the AirPods. False when the channel is not open.
    pub fn send(&mut self, message: &[u8]) -> bool {
        let Some(link) = &mut self.link else { return false };
        let Channel::Open { remote } = link.channel else { return false };
        link.outgoing.push_back(frame(link.handle, remote, message));
        true
    }

    /// Ends the channel politely, so the AirPods do not keep a dead one.
    pub fn close(&mut self) {
        let id = self.next_id();
        let Some(link) = &mut self.link else { return };
        if let Channel::Open { remote } = link.channel {
            let mut body = remote.to_le_bytes().to_vec();
            body.extend(LOCAL_CID.to_le_bytes());
            link.outgoing.push_back(signal(link.handle, 0x06, id, &body));
        }
        link.channel = Channel::Closed;
        link.open_at = None;
    }

    /// When `tick` has something to do next.
    pub fn deadline(&self) -> Option<Instant> {
        let link = self.link.as_ref()?;
        match link.channel {
            Channel::Connecting { since, .. } | Channel::Configuring { since, .. } => Some(since + ANSWER_TIMEOUT),
            Channel::Closed => link.open_at,
            Channel::Open { .. } => None,
        }
    }

    pub fn tick(&mut self, now: Instant) {
        let id = self.next_id;
        let Some(link) = &mut self.link else { return };
        let since = match link.channel {
            Channel::Connecting { since, .. } | Channel::Configuring { since, .. } => since,
            Channel::Open { .. } => return,
            Channel::Closed => {
                if link.open_at.is_some_and(|at| now >= at) {
                    link.open_at = None;
                    link.attempts += 1;
                    link.channel = Channel::Connecting { id, since: now };
                    let mut body = PSM_AAP.to_le_bytes().to_vec();
                    body.extend(LOCAL_CID.to_le_bytes());
                    link.outgoing.push_back(signal(link.handle, 0x02, id, &body));
                    self.next_id();
                }
                return;
            }
        };
        if now >= since + ANSWER_TIMEOUT {
            link.channel = Channel::Closed;
            link.retry(now);
        }
    }

    // ---- towards the controller ----

    fn total_in_flight(&self) -> usize {
        self.link.as_ref().map_or(0, |l| l.in_flight.len()) + self.others.values().sum::<usize>()
    }

    /// The next packet of our own, if one may go out now.
    pub fn next_own(&mut self) -> Option<Vec<u8>> {
        if self.total_in_flight() >= self.buffers {
            return None;
        }
        let link = self.link.as_mut()?;
        if link.windows_pending != 0 {
            return None;
        }
        let packet = link.outgoing.pop_front()?;
        link.in_flight.push_back(Owner::Us);
        Some(packet)
    }

    /// Windows counts only its own packets, so while one of ours is in the controller
    /// Windows can believe there is one more free buffer than there is.
    pub fn has_room_for(&self, acl: &[u8]) -> bool {
        if acl.len() < 4 {
            return true;
        }
        let handle = u16_at(acl, 0) & 0x0FFF;
        let classic = self.others.contains_key(&handle) || self.link.as_ref().is_some_and(|l| l.handle == handle);
        !classic || self.total_in_flight() < self.buffers
    }

    pub fn windows_sends(&mut self, acl: &[u8]) {
        if acl.len() < 4 {
            return;
        }
        let head = u16_at(acl, 0);
        let handle = head & 0x0FFF;
        let data = &acl[4..];
        if let Some(count) = self.others.get_mut(&handle) {
            *count += 1;
            return;
        }
        let Some(link) = self.link.as_mut().filter(|l| l.handle == handle) else { return };
        let continues = (head >> 12) & 3 == 1;
        link.windows_pending = if continues {
            link.windows_pending.saturating_sub(data.len())
        } else if data.len() >= 2 {
            (4 + u16_at(data, 0) as usize).saturating_sub(data.len())
        } else {
            0
        };
        link.in_flight.push_back(Owner::Windows);
    }

    // ---- from the controller ----

    /// `event` is one complete HCI event.
    pub fn on_event(&mut self, event: &[u8], now: Instant) -> Verdict {
        if event.len() < 2 || event.len() < 2 + event[1] as usize {
            return Verdict::Pass;
        }
        let params = &event[2..2 + event[1] as usize];
        match event[0] {
            // Connection complete: status, handle, address, link type (1 = data), encryption.
            0x03 if params.len() >= 11 && params[0] == 0 && params[9] == 1 => {
                let handle = u16_at(params, 1) & 0x0FFF;
                if params[3..9] == self.target {
                    self.others.remove(&handle);
                    self.link = Some(Link::new(handle));
                    self.events.push_back(Event::LinkUp { handle });
                } else {
                    self.others.insert(handle, 0);
                }
            }
            // Disconnection complete.
            0x05 if params.len() >= 4 && params[0] == 0 => {
                let handle = u16_at(params, 1) & 0x0FFF;
                self.others.remove(&handle);
                if self.link.as_ref().is_some_and(|l| l.handle == handle) {
                    self.link = None;
                    self.events.push_back(Event::LinkDown { reason: params[3] });
                }
            }
            // Encryption change, versions 1 and 2. The AirPods refuse the channel before this.
            0x08 | 0x59 if params.len() >= 4 && params[0] == 0 && params[3] != 0 => {
                let handle = u16_at(params, 1) & 0x0FFF;
                if let Some(link) = self.link.as_mut().filter(|l| l.handle == handle) {
                    if link.channel == Channel::Closed && link.attempts == 0 {
                        link.open_at = Some(now + CONNECT_DELAY);
                    }
                }
            }
            // Command complete.
            0x0E if params.len() >= 4 && params[3] == 0 => match u16_at(params, 1) {
                // Reset.
                0x0C03 => {
                    self.others.clear();
                    if self.link.take().is_some() {
                        self.events.push_back(Event::LinkDown { reason: 0 });
                    }
                }
                // Read buffer size: data length, voice length, data count, voice count.
                0x1005 if params.len() >= 9 => {
                    self.buffers = (u16_at(params, 7) as usize).max(1);
                }
                _ => {}
            },
            0x13 => return self.on_completed(event, params),
            _ => {}
        }
        Verdict::Pass
    }

    /// Takes our own packets out of "number of completed packets".
    fn on_completed(&mut self, event: &[u8], params: &[u8]) -> Verdict {
        if params.is_empty() || params.len() != 1 + params[0] as usize * 4 {
            return Verdict::Pass;
        }
        let mut kept: Vec<u8> = Vec::with_capacity(params.len());
        for entry in params[1..].chunks_exact(4) {
            let handle = u16_at(entry, 0) & 0x0FFF;
            let mut count = u16_at(entry, 2);
            if let Some(other) = self.others.get_mut(&handle) {
                *other = other.saturating_sub(count as usize);
            } else if let Some(link) = self.link.as_mut().filter(|l| l.handle == handle) {
                let done = link.in_flight.len().min(count as usize);
                let ours = link.in_flight.drain(..done).filter(|o| *o == Owner::Us).count();
                count -= ours as u16;
                if ours > 0 && count == 0 {
                    continue;
                }
            }
            kept.extend_from_slice(&entry[..2]);
            kept.extend(count.to_le_bytes());
        }
        if kept.is_empty() {
            return Verdict::Swallow;
        }
        let mut out = vec![0x13, 1 + kept.len() as u8, (kept.len() / 4) as u8];
        out.extend(kept);
        if out == event {
            Verdict::Pass
        } else {
            Verdict::Replace(out)
        }
    }

    /// The length of the data packet at the start of `bytes`, when it belongs to the AirPods.
    pub fn target_packet_len(&self, bytes: &[u8]) -> Option<usize> {
        let link = self.link.as_ref()?;
        (bytes.len() >= 4 && u16_at(bytes, 0) & 0x0FFF == link.handle).then(|| 4 + u16_at(bytes, 2) as usize)
    }

    /// `acl` is one complete data packet of the AirPods link.
    pub fn on_acl(&mut self, acl: &[u8], now: Instant) -> Verdict {
        if self.target_packet_len(acl) != Some(acl.len()) {
            return Verdict::Pass;
        }
        let continues = (u16_at(acl, 0) >> 12) & 3 == 1;
        let data = &acl[4..];
        let Some(link) = &mut self.link else { return Verdict::Pass };

        if continues {
            let Some(partial) = &mut link.partial else { return Verdict::Pass };
            partial.body.extend_from_slice(data);
            if partial.body.len() < partial.length {
                return Verdict::Swallow;
            }
        } else {
            link.partial = None;
            if data.len() < 4 {
                return Verdict::Pass;
            }
            let (length, cid) = (u16_at(data, 0) as usize, u16_at(data, 2));
            if cid != LOCAL_CID && cid != SIGNALING {
                return Verdict::Pass;
            }
            link.partial = Some(Partial { cid, length, body: data[4..].to_vec() });
            if data.len() - 4 < length {
                return Verdict::Swallow;
            }
        }

        let Some(whole) = link.partial.take() else { return Verdict::Pass };
        if whole.cid == LOCAL_CID {
            let body = whole.body[..whole.length].to_vec();
            self.events.push_back(Event::Message(body));
            return Verdict::Swallow;
        }
        self.on_signaling(&whole.body, continues, now)
    }

    /// One signaling packet can carry commands for Windows and for us.
    fn on_signaling(&mut self, body: &[u8], was_split: bool, now: Instant) -> Verdict {
        let mut for_windows: Vec<u8> = Vec::new();
        let mut rest = body;
        while rest.len() >= 4 && rest.len() >= 4 + u16_at(rest, 2) as usize {
            let (command, after) = rest.split_at(4 + u16_at(rest, 2) as usize);
            if !self.on_command(command[0], command[1], &command[4..], now) {
                for_windows.extend_from_slice(command);
            }
            rest = after;
        }
        for_windows.extend_from_slice(rest);
        if for_windows.len() == body.len() && !was_split {
            return Verdict::Pass;
        }
        if for_windows.is_empty() {
            return Verdict::Swallow;
        }
        let handle = self.link.as_ref().map_or(0, |l| l.handle);
        let mut packet = frame(handle, SIGNALING, &for_windows);
        packet[1] |= 0x20; // "first piece" as a controller marks it
        Verdict::Replace(packet)
    }

    /// Returns true when the command was meant for our channel.
    fn on_command(&mut self, code: u8, id: u8, data: &[u8], now: Instant) -> bool {
        let fresh_id = self.next_id;
        let Some(link) = &mut self.link else { return false };
        match code {
            // Command reject.
            0x01 => {
                let ours = match link.channel {
                    Channel::Connecting { id: sent, .. } => sent == id,
                    Channel::Configuring { id: sent, .. } => sent == id,
                    _ => false,
                };
                if ours {
                    self.events.push_back(Event::Refused { result: 0xFFFF });
                    link.channel = Channel::Closed;
                    link.retry(now);
                }
                ours
            }
            // Connection response: their channel, our channel, result, status.
            0x03 if data.len() >= 8 && u16_at(data, 2) == LOCAL_CID => {
                if let Channel::Connecting { id: sent, .. } = link.channel {
                    match u16_at(data, 4) {
                        0 if sent == id => {
                            let remote = u16_at(data, 0);
                            let mut body = remote.to_le_bytes().to_vec();
                            // No flags. One option: the largest message we accept, 1024 bytes.
                            body.extend([0, 0, 0x01, 0x02, 0x00, 0x04]);
                            link.outgoing.push_back(signal(link.handle, 0x04, fresh_id, &body));
                            link.channel = Channel::Configuring {
                                remote,
                                id: fresh_id,
                                ours_done: false,
                                theirs_done: false,
                                since: now,
                            };
                            self.next_id();
                        }
                        1 => {} // still deciding
                        result => {
                            self.events.push_back(Event::Refused { result });
                            link.channel = Channel::Closed;
                            link.retry(now);
                        }
                    }
                }
                true
            }
            // Configuration request: our channel, flags, options.
            0x04 if data.len() >= 4 && u16_at(data, 0) == LOCAL_CID => {
                if let Channel::Configuring { remote, theirs_done, .. } = &mut link.channel {
                    let mut body = remote.to_le_bytes().to_vec();
                    body.extend([0, 0, 0, 0]);
                    // Bit 0 of the flags says that more options follow in another request.
                    if data[2] & 1 == 0 {
                        *theirs_done = true;
                    }
                    link.outgoing.push_back(signal(link.handle, 0x05, id, &body));
                    self.finish_configuring();
                }
                true
            }
            // Configuration response: our channel, flags, result.
            0x05 if data.len() >= 6 && u16_at(data, 0) == LOCAL_CID => {
                if let Channel::Configuring { ours_done, id: sent, .. } = &mut link.channel {
                    if *sent == id {
                        let result = u16_at(data, 4);
                        if result == 0 {
                            *ours_done = true;
                            self.finish_configuring();
                        } else {
                            self.events.push_back(Event::Refused { result });
                            link.channel = Channel::Closed;
                            link.retry(now);
                        }
                    }
                }
                true
            }
            // Disconnection request: our channel, their channel.
            0x06 if data.len() >= 4 && u16_at(data, 0) == LOCAL_CID => {
                link.outgoing.push_back(signal(link.handle, 0x07, id, &data[..4]));
                link.channel = Channel::Closed;
                link.retry(now);
                self.events.push_back(Event::Closed);
                true
            }
            // Disconnection response: their channel, our channel.
            0x07 if data.len() >= 4 && u16_at(data, 2) == LOCAL_CID => true,
            _ => false,
        }
    }

    fn finish_configuring(&mut self) {
        let Some(link) = &mut self.link else { return };
        if let Channel::Configuring { remote, ours_done: true, theirs_done: true, .. } = link.channel {
            link.channel = Channel::Open { remote };
            self.events.push_back(Event::Opened { remote });
        }
    }

    /// Returns the current request number and moves to the next. Numbers never repeat soon.
    fn next_id(&mut self) -> u8 {
        let id = self.next_id;
        self.next_id = if id >= 0xEF { 0xE0 } else { id + 1 };
        id
    }
}

impl Link {
    fn new(handle: u16) -> Self {
        Self {
            handle,
            open_at: None,
            attempts: 0,
            channel: Channel::Closed,
            in_flight: VecDeque::new(),
            windows_pending: 0,
            outgoing: VecDeque::new(),
            partial: None,
        }
    }

    fn retry(&mut self, now: Instant) {
        if self.attempts < MAX_ATTEMPTS {
            self.open_at = Some(now + CONNECT_DELAY * 3);
        }
    }
}

/// Our messages are a few dozen bytes, far below any controller's packet size.
fn frame(handle: u16, cid: u16, body: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8 + body.len());
    packet.extend(handle.to_le_bytes());
    packet.extend((4 + body.len() as u16).to_le_bytes());
    packet.extend((body.len() as u16).to_le_bytes());
    packet.extend(cid.to_le_bytes());
    packet.extend_from_slice(body);
    packet
}

fn signal(handle: u16, code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![code, id];
    body.extend((data.len() as u16).to_le_bytes());
    body.extend_from_slice(data);
    frame(handle, SIGNALING, &body)
}

#[cfg(test)]
#[path = "mux_tests.rs"]
mod tests;
