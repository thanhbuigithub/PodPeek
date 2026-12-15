use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::{Advert, Charge, Level, ModelId};

/// A sender that has been quiet for this long has stopped (or changed its random address).
const SENDER_TIMEOUT: Duration = Duration::from_secs(10);
/// A closed case makes AirPods go quiet. The first packet after this long counts as a new lid opening.
const LID_TIMEOUT: Duration = Duration::from_secs(15);
/// At most one "case opened" per this long.
const LID_DEBOUNCE: Duration = Duration::from_secs(20);
/// AirPods often connect by themselves while the lid is opening. After this long, an open case next to the PC
/// is either someone else's or the user putting the pods away.
const CONNECT_GRACE: Duration = Duration::from_secs(10);

/// Which broadcasts can come from the headset selected in the app.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Own {
    /// No Apple headset is paired or selected, so every broadcast is someone else's.
    #[default]
    Nothing,
    /// Windows recorded the product id when pairing. Broadcasts carry the same number.
    Model(ModelId),
    /// Paired, but Windows has no product id for it. Any nearby headset could be the user's.
    AnyModel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PodEvent {
    /// The lid of the user's case was opened near the PC.
    CaseOpened,
    EarbudRemoved,
    EarbudInserted,
}

/// Why a broadcast was not used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ignored {
    NotPaired,
    OtherModel,
    /// Same model, but the user's headset is already being heard from another address.
    OtherSender,
    TooFar,
}

/// The latest known value of one battery.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Reading {
    pub percent: u8,
    pub charging: bool,
    pub at: SystemTime,
}

struct Sender {
    address: u64,
    last_heard: SystemTime,
    charge: Charge<Option<Level>>,
    /// The open lid has already been dealt with.
    /// Surely the user's own headset, so opening its case shows the card even while connected.
    trusted: bool,
    lid_handled: bool,
}

/// Follows the user's own headset through the broadcasts of every headset in range.
#[derive(Default)]
pub struct Tracker {
    own: Own,
    near_dbm: i16,
    connected_at: Option<SystemTime>,
    sender: Option<Sender>,
    charge: Option<Charge<Option<Reading>>>,
    in_ear: Option<u8>,
    last_case_opening: Option<SystemTime>,
}

impl Tracker {
    /// `near_dbm`: a headset has to be at least this strong to be picked up or to open the card.
    pub fn new(near_dbm: i16) -> Self {
        Tracker { near_dbm, ..Default::default() }
    }

    /// Switches to another headset. `charge` is what was last known about it.
    pub fn follow(&mut self, own: Own, charge: Option<Charge<Option<Reading>>>) {
        *self = Tracker { own, charge, ..Tracker::new(self.near_dbm) };
    }

    pub fn own(&self) -> Own {
        self.own
    }

    pub fn set_connected(&mut self, connected: bool, now: SystemTime) {
        if connected != self.connected_at.is_some() {
            self.connected_at = connected.then_some(now);
            self.in_ear = None;
        }
    }

    /// Battery of the user's headset. Each value stays until a newer one arrives.
    pub fn charge(&self) -> Option<&Charge<Option<Reading>>> {
        self.charge.as_ref()
    }

    pub fn observe(&mut self, ad: &Advert) -> Result<Vec<PodEvent>, Ignored> {
        let in_use = self.connected_at.is_some_and(|t| since(t, ad.at) > CONNECT_GRACE);
        // A case picked up out of nowhere while mine is connected may be the same model in someone else's hands.
        let trusted = self.accept(ad)? || !in_use || ad.in_ear_count() > 0;

        let mut events = Vec::new();

        let lid_was_handled =
            self.sender.as_ref().is_some_and(|s| s.lid_handled && since(s.last_heard, ad.at) < LID_TIMEOUT);
        let near = ad.rssi >= self.near_dbm;
        if ad.case_open() && near && !lid_was_handled {
            let just_opened = self.last_case_opening.is_some_and(|t| since(t, ad.at) < LID_DEBOUNCE);
            if !just_opened && trusted {
                self.last_case_opening = Some(ad.at);
                events.push(PodEvent::CaseOpened);
            }
        }

        let in_ear = ad.in_ear_count();
        match self.in_ear.replace(in_ear) {
            Some(before) if in_ear < before => events.push(PodEvent::EarbudRemoved),
            Some(before) if in_ear > before => events.push(PodEvent::EarbudInserted),
            _ => {}
        }

        self.charge = Some(merge(self.charge.take(), ad));
        self.sender = Some(Sender {
            address: ad.address,
            last_heard: ad.at,
            charge: ad.charge,
            trusted,
            lid_handled: ad.case_open() && (near || lid_was_handled),
        });
        Ok(events)
    }

    /// Is this the user's headset? `Ok(true)` if it carries on from a sender that was already trusted.
    fn accept(&self, ad: &Advert) -> Result<bool, Ignored> {
        match self.own {
            Own::Nothing => return Err(Ignored::NotPaired),
            Own::Model(model) if model != ad.model => return Err(Ignored::OtherModel),
            Own::Model(_) | Own::AnyModel => {}
        }

        if let Some(sender) = &self.sender {
            let active = since(sender.last_heard, ad.at) < SENDER_TIMEOUT;
            // The other pod, or the same pod after an address change, still reports the same batteries.
            if sender.address == ad.address || (active && same_batteries(&sender.charge, &ad.charge)) {
                return Ok(sender.trusted);
            }
            if active {
                return Err(Ignored::OtherSender);
            }
        }
        if ad.rssi >= self.near_dbm {
            Ok(false)
        } else {
            Err(Ignored::TooFar)
        }
    }
}

/// The clock can jump backwards, which counts as no time at all.
fn since(then: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or_default()
}

fn merge(known: Option<Charge<Option<Reading>>>, ad: &Advert) -> Charge<Option<Reading>> {
    let update = |old: Option<Reading>, new: Option<Level>| match new {
        Some(Level { percent, charging }) => Some(Reading { percent, charging, at: ad.at }),
        None => old.map(|reading| Reading { charging: false, ..reading }),
    };
    match (ad.charge, known) {
        (Charge::Earbuds { left, right, case }, Some(Charge::Earbuds { left: l, right: r, case: c })) => {
            Charge::Earbuds { left: update(l, left), right: update(r, right), case: update(c, case) }
        }
        (Charge::Earbuds { left, right, case }, _) => {
            Charge::Earbuds { left: update(None, left), right: update(None, right), case: update(None, case) }
        }
        (Charge::Headphones(new), Some(Charge::Headphones(old))) => Charge::Headphones(update(old, new)),
        (Charge::Headphones(new), _) => Charge::Headphones(update(None, new)),
    }
}

fn same_batteries(a: &Charge<Option<Level>>, b: &Charge<Option<Level>>) -> bool {
    let close = |a: &Option<Level>, b: &Option<Level>| match (a, b) {
        (Some(a), Some(b)) => a.percent.abs_diff(b.percent) <= 10,
        _ => true,
    };
    match (a, b) {
        (Charge::Earbuds { left: l1, right: r1, case: c1 }, Charge::Earbuds { left: l2, right: r2, case: c2 }) => {
            close(l1, l2) && close(r1, r2) && close(c1, c2)
        }
        (Charge::Headphones(a), Charge::Headphones(b)) => close(a, b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINE: ModelId = ModelId(0x2036);
    const WORN: &str = "07190136200B878F110004"; // captured from real AirPods: 80 / 70, case unknown
    const CASE_OPEN: &str = "0719013620448735110004"; // both in case, lid open, 80 / 70, case 50
    const CASE_SHUT: &str = "0719013620448735190004";

    struct Scene {
        tracker: Tracker,
        now: SystemTime,
    }

    impl Scene {
        fn new(own: Own) -> Self {
            let mut tracker = Tracker::new(-60);
            tracker.follow(own, None);
            Scene { tracker, now: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000) }
        }

        fn mine() -> Self {
            Scene::new(Own::Model(MINE))
        }

        fn wait(&mut self, seconds: u64) -> &mut Self {
            self.now += Duration::from_secs(seconds);
            self
        }

        fn connect(&mut self, on: bool) -> &mut Self {
            self.tracker.set_connected(on, self.now);
            self
        }

        fn hear(&mut self, hex: &str, address: u64, rssi: i16) -> Result<Vec<PodEvent>, Ignored> {
            let ad = Advert::parse(&super::super::bytes(hex), address, rssi, self.now).unwrap();
            self.tracker.observe(&ad)
        }

        fn percents(&self) -> [Option<u8>; 3] {
            match self.tracker.charge() {
                Some(Charge::Earbuds { left, right, case }) => [left, right, case].map(|r| r.map(|r| r.percent)),
                _ => [None; 3],
            }
        }
    }

    #[test]
    fn case_battery_stays_after_the_pods_leave_the_case() {
        let mut s = Scene::mine();
        s.hear(CASE_OPEN, 1, -50).unwrap();
        assert_eq!(s.percents(), [Some(80), Some(70), Some(50)]);

        s.wait(5).hear(WORN, 1, -50).unwrap();
        assert_eq!(s.percents(), [Some(80), Some(70), Some(50)]);

        s.wait(3 * 3600).hear(WORN, 2, -50).unwrap();
        assert_eq!(s.percents()[2], Some(50));
    }

    #[test]
    fn a_kept_value_is_dated_and_no_longer_charging() {
        let mut s = Scene::mine();
        s.hear("0719013620448775110004", 1, -50).unwrap(); // everything charging
        let seen = s.now;
        s.wait(60).hear(WORN, 1, -50).unwrap();
        let Some(Charge::Earbuds { left, case, .. }) = s.tracker.charge() else { panic!() };
        assert_eq!(case.unwrap(), Reading { percent: 50, charging: false, at: seen });
        assert_eq!(left.unwrap().at, s.now);
    }

    #[test]
    fn remembered_values_are_shown_until_the_headset_is_heard() {
        let mut s = Scene::mine();
        let old = Some(Reading { percent: 40, charging: false, at: s.now });
        s.tracker.follow(Own::Model(MINE), Some(Charge::Earbuds { left: old, right: old, case: old }));
        s.wait(86_400).hear(WORN, 1, -50).unwrap();
        assert_eq!(s.percents(), [Some(80), Some(70), Some(40)]);
    }

    #[test]
    fn weak_packets_still_update_a_headset_already_being_followed() {
        let mut s = Scene::mine();
        assert_eq!(s.hear(CASE_OPEN, 1, -64), Err(Ignored::TooFar));
        s.hear(WORN, 1, -58).unwrap();
        s.wait(1).hear(CASE_SHUT, 1, -64).unwrap();
        assert_eq!(s.percents()[2], Some(50));
    }

    #[test]
    fn opening_my_case_is_reported_once() {
        let mut s = Scene::mine();
        assert_eq!(s.hear(CASE_OPEN, 1, -50), Ok(vec![PodEvent::CaseOpened]));
        assert_eq!(s.wait(1).hear(CASE_OPEN, 1, -50), Ok(vec![]));
        assert_eq!(s.wait(25).hear(CASE_SHUT, 1, -50), Ok(vec![]));
        assert_eq!(s.wait(1).hear(CASE_OPEN, 1, -50), Ok(vec![PodEvent::CaseOpened]));
    }

    #[test]
    fn opening_my_case_is_reported_after_a_quiet_period() {
        let mut s = Scene::mine();
        s.hear(CASE_OPEN, 1, -50).unwrap();
        assert_eq!(s.wait(600).hear(CASE_OPEN, 2, -50), Ok(vec![PodEvent::CaseOpened]));
    }

    #[test]
    fn a_weak_first_packet_does_not_swallow_the_opening() {
        let mut s = Scene::mine();
        s.hear(CASE_SHUT, 1, -50).unwrap();
        assert_eq!(s.wait(1).hear(CASE_OPEN, 1, -63), Ok(vec![]));
        assert_eq!(s.wait(1).hear(CASE_OPEN, 1, -55), Ok(vec![PodEvent::CaseOpened]));
    }

    #[test]
    fn another_model_never_gets_through() {
        let mut s = Scene::mine();
        let airpods_pro = "07190114204487B5110004";
        assert_eq!(s.hear(airpods_pro, 9, -30), Err(Ignored::OtherModel));
        s.hear(WORN, 1, -50).unwrap();
        assert_eq!(s.wait(60).hear(airpods_pro, 9, -30), Err(Ignored::OtherModel));
        assert_eq!(s.percents(), [Some(80), Some(70), None]);
    }

    #[test]
    fn nothing_gets_through_when_nothing_is_paired() {
        assert_eq!(Scene::new(Own::Nothing).hear(CASE_OPEN, 1, -30), Err(Ignored::NotPaired));
        assert_eq!(Scene::new(Own::AnyModel).hear(CASE_OPEN, 1, -30), Ok(vec![PodEvent::CaseOpened]));
    }

    #[test]
    fn the_same_model_next_to_mine_is_ignored_while_mine_is_heard() {
        let mut s = Scene::mine();
        s.connect(true).hear(WORN, 1, -58).unwrap();
        let stranger = "0719013620443231110004"; // 30 / 20, case 10, lid open
        assert_eq!(s.wait(2).hear(stranger, 9, -35), Err(Ignored::OtherSender));
        assert_eq!(s.percents(), [Some(80), Some(70), None]);
    }

    #[test]
    fn no_card_for_the_same_model_while_mine_is_connected_but_quiet() {
        let mut s = Scene::mine();
        s.connect(true).wait(120);
        assert_eq!(s.hear(CASE_OPEN, 9, -35), Ok(vec![]));
        assert_eq!(s.wait(60).hear(CASE_OPEN, 9, -35), Ok(vec![]), "hearing it again proves nothing");
    }

    #[test]
    fn putting_my_connected_pods_back_shows_the_card() {
        let mut s = Scene::mine();
        s.connect(true).wait(60).hear(WORN, 1, -50).unwrap();
        assert!(s.wait(600).hear(CASE_OPEN, 1, -50).unwrap().contains(&PodEvent::CaseOpened));
    }

    #[test]
    fn the_card_still_shows_when_airpods_connect_while_the_lid_opens() {
        let mut s = Scene::mine();
        s.connect(true).wait(1);
        assert_eq!(s.hear(CASE_OPEN, 1, -50), Ok(vec![PodEvent::CaseOpened]));
    }

    #[test]
    fn follows_my_headset_across_an_address_change() {
        let mut s = Scene::mine();
        s.hear(WORN, 1, -50).unwrap();
        assert_eq!(s.wait(1).hear(WORN, 2, -70), Ok(vec![]));
    }

    #[test]
    fn taking_a_pod_out_and_putting_it_back() {
        let one_out = "07190136200187FF110004"; // nothing in ear
        let mut s = Scene::mine();
        s.connect(true);
        assert_eq!(s.hear(WORN, 1, -50), Ok(vec![]));
        assert_eq!(s.wait(1).hear(one_out, 1, -50), Ok(vec![PodEvent::EarbudRemoved]));
        assert_eq!(s.wait(1).hear(WORN, 1, -50), Ok(vec![PodEvent::EarbudInserted]));
        s.connect(false).connect(true);
        assert_eq!(s.wait(1).hear(one_out, 1, -50), Ok(vec![]), "a new connection starts counting again");
    }
}
