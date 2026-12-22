use super::*;

const ADDRESS: u64 = 0x0011_2233_4455;
const PODS: u16 = 0x0100;
const OTHER: u16 = 0x0101;

fn connected(handle: u16, address: u64) -> Vec<u8> {
    let mut event = vec![0x03, 11, 0];
    event.extend(handle.to_le_bytes());
    event.extend(&address.to_le_bytes()[..6]);
    event.extend([1, 0]);
    event
}

fn completed(entries: &[(u16, u16)]) -> Vec<u8> {
    let mut event = vec![0x13, 1 + 4 * entries.len() as u8, entries.len() as u8];
    for (handle, count) in entries {
        event.extend(handle.to_le_bytes());
        event.extend(count.to_le_bytes());
    }
    event
}

/// A packet as the controller delivers it.
fn received(handle: u16, cid: u16, body: &[u8]) -> Vec<u8> {
    frame(handle | 0x2000, cid, body)
}

fn command(code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![code, id, data.len() as u8, 0];
    out.extend_from_slice(data);
    out
}

/// A mux whose AirPods link is encrypted and whose channel is due.
fn encrypted() -> (Mux, Instant) {
    let start = Instant::now();
    let mut mux = Mux::new(ADDRESS);
    assert_eq!(mux.on_event(&connected(PODS, ADDRESS), start), Verdict::Pass);
    assert_eq!(mux.on_event(&[0x08, 4, 0, 0, 1, 1], start), Verdict::Pass);
    (mux, start + CONNECT_DELAY)
}

fn opened() -> (Mux, Instant) {
    let (mut mux, now) = encrypted();
    mux.tick(now);
    let request = mux.next_own().unwrap();
    let id = request[9];
    let mut accept = command(0x03, id, &[0x05, 0x0A, 0x01, 0x7F, 0, 0, 0, 0]);
    assert_eq!(mux.on_acl(&received(PODS, 1, &accept), now), Verdict::Swallow);
    let ours = mux.next_own().unwrap();
    accept = command(0x05, ours[9], &[0x01, 0x7F, 0, 0, 0, 0]);
    // Both halves of the agreement in one packet.
    accept.extend(command(0x04, 7, &[0x01, 0x7F, 0, 0]));
    assert_eq!(mux.on_acl(&received(PODS, 1, &accept), now), Verdict::Swallow);
    assert_eq!(mux.next_own().unwrap()[8..], command(0x05, 7, &[0x05, 0x0A, 0, 0, 0, 0]));
    mux.on_event(&completed(&[(PODS, 3)]), now);
    while let Some(event) = mux.take_event() {
        if event == (Event::Opened { remote: 0x0A05 }) {
            return (mux, now);
        }
    }
    panic!("the channel did not open");
}

#[test]
fn asks_for_the_channel_only_after_encryption_and_only_on_the_airpods() {
    let now = Instant::now();
    let mut mux = Mux::new(ADDRESS);
    mux.on_event(&connected(OTHER, ADDRESS + 1), now);
    mux.on_event(&[0x08, 4, 0, 1, 1, 1], now);
    mux.tick(now + CONNECT_DELAY);
    assert_eq!(mux.next_own(), None);

    mux.on_event(&connected(PODS, ADDRESS), now);
    mux.tick(now + CONNECT_DELAY);
    assert_eq!(mux.next_own(), None);

    mux.on_event(&[0x08, 4, 0, 0, 1, 1], now);
    mux.tick(now);
    assert_eq!(mux.next_own(), None);
    mux.tick(now + CONNECT_DELAY);
    let request = mux.next_own().unwrap();
    assert_eq!(request[..4], [0x00, 0x01, 12, 0]);
    assert_eq!(request[4..8], [8, 0, 1, 0]);
    assert_eq!(request[8], 0x02);
    assert_eq!(request[12..], [0x01, 0x10, 0x01, 0x7F]);
}

#[test]
fn messages_go_both_ways_and_windows_never_sees_them() {
    let (mut mux, now) = opened();
    assert!(mux.send(&[1, 2, 3]));
    assert_eq!(mux.next_own().unwrap(), [0x00, 0x01, 7, 0, 3, 0, 0x05, 0x0A, 1, 2, 3]);
    assert_eq!(mux.on_acl(&received(PODS, LOCAL_CID, &[9, 8]), now), Verdict::Swallow);
    assert_eq!(mux.take_event(), Some(Event::Message(vec![9, 8])));
}

#[test]
fn a_message_in_two_pieces_is_one_message() {
    let (mut mux, now) = opened();
    let whole = received(PODS, LOCAL_CID, &[1, 2, 3, 4]);
    let mut first = whole[..10].to_vec();
    first[2] = 6;
    let second = [0x00, 0x11, 2, 0, 3, 4];
    assert_eq!(mux.on_acl(&first, now), Verdict::Swallow);
    assert_eq!(mux.on_acl(&second, now), Verdict::Swallow);
    assert_eq!(mux.take_event(), Some(Event::Message(vec![1, 2, 3, 4])));
    // The next continuation belongs to Windows.
    assert_eq!(mux.on_acl(&second, now), Verdict::Pass);
}

#[test]
fn traffic_of_windows_passes_unchanged() {
    let (mut mux, now) = opened();
    assert_eq!(mux.on_acl(&received(PODS, 0x0041, &[1, 2]), now), Verdict::Pass);
    assert_eq!(mux.on_acl(&received(OTHER, LOCAL_CID, &[1, 2]), now), Verdict::Pass);
    let theirs = command(0x03, 5, &[0x41, 0, 0x42, 0, 0, 0, 0, 0]);
    assert_eq!(mux.on_acl(&received(PODS, 1, &theirs), now), Verdict::Pass);

    let mut both = command(0x06, 9, &[0x01, 0x7F, 0x05, 0x0A]);
    both.extend(&theirs);
    let left = received(PODS, 1, &theirs);
    assert_eq!(mux.on_acl(&received(PODS, 1, &both), now), Verdict::Replace(left));
    assert_eq!(mux.take_event(), Some(Event::Closed));
}

#[test]
fn windows_is_not_told_about_our_packets() {
    let (mut mux, now) = opened();
    mux.on_event(&connected(OTHER, ADDRESS + 1), now);
    let windows = frame(PODS, 0x41, &[1]);
    mux.windows_sends(&windows);
    mux.send(&[1]);
    mux.next_own().unwrap();
    mux.windows_sends(&windows);

    let one = completed(&[(PODS, 1)]);
    assert_eq!(mux.on_event(&one, now), Verdict::Pass);
    assert_eq!(mux.on_event(&one, now), Verdict::Swallow);
    assert_eq!(mux.on_event(&one, now), Verdict::Pass);

    mux.send(&[1]);
    mux.next_own().unwrap();
    mux.windows_sends(&windows);
    let mixed = completed(&[(OTHER, 2), (PODS, 2)]);
    let expected = completed(&[(OTHER, 2), (PODS, 1)]);
    assert_eq!(mux.on_event(&mixed, now), Verdict::Replace(expected));
}

#[test]
fn never_more_packets_than_the_controller_holds() {
    let (mut mux, now) = opened();
    // Read buffer size: two data packets.
    mux.on_event(&[0x0E, 11, 1, 0x05, 0x10, 0, 0xFD, 0x03, 0, 2, 0, 0, 0], now);
    mux.on_event(&connected(OTHER, ADDRESS + 1), now);
    let other = frame(OTHER, 0x41, &[1]);
    assert!(mux.has_room_for(&other));
    mux.windows_sends(&other);
    mux.send(&[1]);
    mux.send(&[2]);
    assert!(mux.next_own().is_some());
    assert_eq!(mux.next_own(), None);
    assert!(!mux.has_room_for(&other));
    // A Bluetooth LE device has buffers of its own.
    assert!(mux.has_room_for(&frame(0x0E00, 4, &[1])));
    mux.on_event(&completed(&[(OTHER, 1)]), now);
    assert!(mux.next_own().is_some());
}

#[test]
fn our_packet_waits_until_windows_finished_its_own() {
    let (mut mux, _) = opened();
    mux.send(&[1]);
    let mut first = frame(PODS, 0x41, &[1, 2, 3, 4]);
    first.truncate(10);
    first[2] = 6;
    mux.windows_sends(&first);
    assert_eq!(mux.next_own(), None);
    mux.windows_sends(&[0x00, 0x11, 2, 0, 3, 4]);
    assert!(mux.next_own().is_some());
}

#[test]
fn a_refused_channel_is_tried_again_and_then_given_up() {
    let (mut mux, mut now) = encrypted();
    let mut tries = 0;
    for _ in 0..200 {
        now += Duration::from_millis(500);
        mux.tick(now);
        if let Some(request) = mux.next_own() {
            tries += 1;
            let refuse = command(0x03, request[9], &[0, 0, 0x01, 0x7F, 2, 0, 0, 0]);
            assert_eq!(mux.on_acl(&received(PODS, 1, &refuse), now), Verdict::Swallow);
            mux.on_event(&completed(&[(PODS, 1)]), now);
        }
    }
    assert_eq!(tries, MAX_ATTEMPTS);
}

#[test]
fn a_lost_link_forgets_everything() {
    let (mut mux, now) = opened();
    mux.send(&[1]);
    assert_eq!(mux.on_event(&[0x05, 4, 0, 0, 1, 0x13], now), Verdict::Pass);
    assert_eq!(mux.take_event(), Some(Event::LinkDown { reason: 0x13 }));
    assert_eq!(mux.next_own(), None);
    assert!(!mux.send(&[1]));
    assert_eq!(mux.on_acl(&received(PODS, LOCAL_CID, &[1]), now), Verdict::Pass);
}

#[test]
fn damaged_input_does_not_crash() {
    let (mut mux, now) = opened();
    let mut seed = 0x1234_5678_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..200_000 {
        let mut bytes: Vec<u8> = (0..next() % 24).map(|_| next() as u8).collect();
        if bytes.len() >= 8 && next() % 2 == 0 {
            // Looks like signaling, or like a message, on the right link.
            let length = bytes.len();
            let start = if next() % 4 == 0 { 0x11 } else { 0x21 };
            bytes[..4].copy_from_slice(&[0, start, length as u8 - 4, 0]);
            let cid = if next() % 2 == 0 { SIGNALING } else { LOCAL_CID };
            bytes[6..8].copy_from_slice(&cid.to_le_bytes());
        }
        mux.on_acl(&bytes, now);
        mux.windows_sends(&bytes);
        if bytes.first() != Some(&0x05) {
            mux.on_event(&bytes, now);
        }
        while mux.next_own().is_some() {}
        while mux.take_event().is_some() {}
    }
}
