use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::{Advert, Charge, Level, ModelId};
use crate::modes::Mode;

/// A sender that has been quiet for this long has stopped (or changed its random address).
const SENDER_TIMEOUT: Duration = Duration::from_secs(10);
/// While the headset is connected it is somewhere near, so only a longer silence means it has to be found again.
const LOST_TIMEOUT: Duration = Duration::from_secs(120);
/// A headset that connects this soon after its case was open near the PC is the one that was heard.
const OPENED_RECENTLY: Duration = Duration::from_secs(60);
/// A closed case makes AirPods go quiet. The first packet after this long counts as a new lid opening.
const LID_TIMEOUT: Duration = Duration::from_secs(15);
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

impl Own {
    /// The listening modes the headset has, or may have.
    pub fn modes(self) -> &'static [Mode] {
        match self {
            Own::Nothing => &[],
            Own::Model(model) => model.modes(),
            Own::AnyModel => &Mode::ALL,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PodEvent {
    CaseOpened,
    EarbudRemoved,
    EarbudInserted,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ignored {
    NotPaired,
    OtherModel,
    /// The right model, but it can't be the user's own.
    OtherSender,
    TooFar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Reading {
    pub percent: u8,
    pub charging: bool,
    pub at: SystemTime,
}

/// The headset being followed. Broadcasts don't say whose they are, so this is a guess until it is confirmed.
struct Sender {
    address: u64,
    last_heard: SystemTime,
    rssi: i16,
    /// Last time its case was open near the PC.
    opened_at: Option<SystemTime>,
    /// Its case was open here when the user's headset connected.
    confirmed: bool,
    /// The open lid has already been dealt with.
    lid_handled: bool,
}

enum Source {
    Followed,
    Newcomer,
}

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
        if connected == self.connected_at.is_some() {
            return;
        }
        self.connected_at = connected.then_some(now);
        self.in_ear = None;
        if connected {
            let opened_here = |s: &Sender| s.opened_at.is_some_and(|at| since(at, now) < OPENED_RECENTLY);
            self.sender = self.sender.take().filter(|s| s.confirmed || opened_here(s));
            if let Some(sender) = &mut self.sender {
                sender.confirmed = true;
            }
        }
    }

    pub fn charge(&self) -> Option<&Charge<Option<Reading>>> {
        self.charge.as_ref()
    }

    pub fn observe(&mut self, ad: &Advert) -> Result<Vec<PodEvent>, Ignored> {
        let in_use = self.connected_at.is_some_and(|t| since(t, ad.at) > CONNECT_GRACE);
        let known = match self.identify(ad, in_use)? {
            Source::Followed => self.sender.take(),
            Source::Newcomer => {
                self.in_ear = None;
                None
            }
        };
        let mut events = Vec::new();

        let opened = ad.case_open() && ad.rssi >= self.near_dbm;
        let connecting = self.connected_at.is_some() && !in_use;
        let confirmed = known.as_ref().is_some_and(|s| s.confirmed) || (opened && connecting);
        let lid_was_handled = known.as_ref().is_some_and(|s| s.lid_handled && since(s.last_heard, ad.at) < LID_TIMEOUT);
        let just_opened = self.last_case_opening.is_some_and(|t| since(t, ad.at) < LID_DEBOUNCE);
        if opened && !lid_was_handled && !just_opened && (confirmed || !in_use) {
            self.last_case_opening = Some(ad.at);
            events.push(PodEvent::CaseOpened);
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
            rssi: ad.rssi,
            opened_at: if opened { Some(ad.at) } else { known.and_then(|s| s.opened_at) },
            confirmed,
            lid_handled: opened || (ad.case_open() && lid_was_handled),
        });
        Ok(events)
    }

    /// Is this the headset being followed, or one to follow from now on?
    fn identify(&self, ad: &Advert, in_use: bool) -> Result<Source, Ignored> {
        match self.own {
            Own::Nothing => return Err(Ignored::NotPaired),
            Own::Model(model) if model != ad.model => return Err(Ignored::OtherModel),
            Own::Model(_) | Own::AnyModel => {}
        }
        let near = ad.rssi >= self.near_dbm;
        let in_case = ad.any_in_case && ad.in_ear_count() == 0;

        if let Some(sender) = &self.sender {
            if sender.address == ad.address {
                return Ok(Source::Followed);
            }
            let silence = since(sender.last_heard, ad.at);
            // The sending pod hands over to the other one when it is taken out, and addresses change now and then.
            // The batteries stay what they were, and pods don't jump from the ears into a case.
            let drift = if silence < SENDER_TIMEOUT { 0 } else { 10 };
            let jumped = in_case && self.in_ear.is_some_and(|worn| worn > 0);
            if silence < LOST_TIMEOUT && !jumped && self.same_batteries(ad, drift) {
                return Ok(Source::Followed);
            }
            let patience = if in_use { LOST_TIMEOUT } else { SENDER_TIMEOUT };
            let better_guess = !in_use && !sender.confirmed && near && ad.case_open() && ad.rssi > sender.rssi;
            if silence < patience && !better_guess {
                return Err(Ignored::OtherSender);
            }
        }
        if !near {
            return Err(Ignored::TooFar);
        }
        // The user's headset is connected, so it isn't the one in a case that turns up now.
        if in_use && in_case {
            return Err(Ignored::OtherSender);
        }
        Ok(Source::Newcomer)
    }

    /// Compares the earbuds only: the case is often unknown. Unknown on both sides proves nothing.
    fn same_batteries(&self, ad: &Advert, drift: u8) -> bool {
        let differences = match (&self.charge, &ad.charge) {
            (Some(Charge::Earbuds { left: l, right: r, .. }), Charge::Earbuds { left, right, .. }) => {
                [difference(l, left), difference(r, right)]
            }
            (Some(Charge::Headphones(known)), Charge::Headphones(heard)) => [difference(known, heard), None],
            _ => [None, None],
        };
        differences.iter().any(Option::is_some) && differences.iter().flatten().all(|d| *d <= drift)
    }
}

fn difference(known: &Option<Reading>, heard: &Option<Level>) -> Option<u8> {
    Some(known.as_ref()?.percent.abs_diff(heard.as_ref()?.percent))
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

#[cfg(test)]
mod tests {
    use super::*;

    const MINE: ModelId = ModelId(0x2036);
    const WORN: &str = "07190136200B878F110004"; // captured from real AirPods: 80 / 70, case unknown
    const CASE_OPEN: &str = "0719013620448735110004"; // both in case, lid open, 80 / 70, case 50
    const CASE_SHUT: &str = "0719013620448735190004";
    const THEIRS_WORN: &str = "071901362003238F110004"; // same model, 30 / 20 the other way round
    const THEIRS_OPEN: &str = "0719013620443231110004"; // same model, 30 / 20, case 10, lid open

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

    /// My case is opened, the pods connect and go in my ears.
    fn in_use() -> Scene {
        let mut s = Scene::mine();
        s.hear(CASE_OPEN, 1, -45).unwrap();
        s.wait(5).connect(true).wait(15).hear(WORN, 1, -58).unwrap();
        s
    }

    #[test]
    fn a_stranger_with_my_model_changes_nothing_while_mine_is_in_use() {
        for silence in [0, 11, 60, 119] {
            for theirs in [THEIRS_WORN, THEIRS_OPEN] {
                let mut s = in_use();
                assert_eq!(
                    s.wait(silence).hear(theirs, 9, -35),
                    Err(Ignored::OtherSender),
                    "{theirs} after {silence} s"
                );
                assert_eq!(s.percents(), [Some(80), Some(70), Some(50)]);
                assert_eq!(s.wait(1).hear(WORN, 1, -66), Ok(vec![]));
            }
        }
    }

    #[test]
    fn a_strangers_case_with_nearly_my_battery_is_still_a_strangers() {
        let (full_worn, full_case) = ("07190136200BAA8F110004", "0719013620449A35110004");
        let mut s = in_use();
        s.hear(full_worn, 1, -58).unwrap();
        for silence in [1, 11] {
            assert_eq!(s.wait(silence).hear(full_case, 9, -35), Err(Ignored::OtherSender));
        }
    }

    #[test]
    fn an_address_change_is_followed_even_if_the_battery_dropped_meanwhile() {
        let worn_80_80 = "07190136200B888F110004";
        let mut s = in_use();
        assert_eq!(s.wait(1).hear(worn_80_80, 2, -50), Err(Ignored::OtherSender), "mine was heard just now");
        assert_eq!(s.wait(11).hear(worn_80_80, 2, -70), Ok(vec![]));
    }

    #[test]
    fn a_packet_without_battery_values_does_not_open_the_door() {
        let no_values = "07190136200BFF8F110004";
        let mut s = in_use();
        assert_eq!(s.wait(1).hear(no_values, 9, -35), Err(Ignored::OtherSender));
        s.hear(no_values, 1, -58).unwrap();
        assert_eq!(s.wait(1).hear(THEIRS_OPEN, 9, -35), Err(Ignored::OtherSender));
        assert_eq!(s.percents(), [Some(80), Some(70), Some(50)]);
    }

    #[test]
    fn someone_elses_case_never_opens_the_card_while_mine_is_connected() {
        let mut s = Scene::mine();
        s.connect(true).wait(120);
        assert_eq!(s.hear(CASE_OPEN, 9, -35), Err(Ignored::OtherSender));
        s.wait(60).hear(THEIRS_WORN, 9, -50).unwrap();
        assert_eq!(
            s.wait(60).hear(THEIRS_OPEN, 9, -35),
            Ok(vec![PodEvent::EarbudRemoved]),
            "heard, but never confirmed"
        );
    }

    #[test]
    fn my_case_gets_the_card_even_if_a_stranger_was_heard_first() {
        let mut s = Scene::mine();
        s.hear(THEIRS_WORN, 9, -55).unwrap();
        assert_eq!(s.wait(1).hear(CASE_OPEN, 1, -40), Ok(vec![PodEvent::CaseOpened]));
        s.wait(5).connect(true).wait(15).hear(WORN, 1, -58).unwrap();
        assert_eq!(s.wait(1).hear(THEIRS_OPEN, 9, -40), Err(Ignored::OtherSender));
        assert_eq!(s.percents(), [Some(80), Some(70), Some(50)]);
    }

    #[test]
    fn connecting_forgets_a_stranger_heard_before() {
        let mut s = Scene::mine();
        s.hear(THEIRS_WORN, 9, -55).unwrap();
        s.wait(1).connect(true).wait(1).hear(WORN, 1, -58).unwrap();
        assert_eq!(s.percents(), [Some(80), Some(70), None]);
    }

    #[test]
    fn putting_my_connected_pods_back_shows_the_card() {
        let mut s = in_use();
        assert!(s.wait(600).hear(CASE_OPEN, 1, -50).unwrap().contains(&PodEvent::CaseOpened));

        let mut s = in_use();
        s.wait(11).hear(WORN, 2, -70).unwrap();
        assert!(
            s.wait(600).hear(CASE_OPEN, 2, -50).unwrap().contains(&PodEvent::CaseOpened),
            "after an address change"
        );
    }

    #[test]
    fn the_other_pod_takes_over_at_once_when_the_sending_pod_is_taken_out() {
        let left_only = "071901362023788F110004"; // captured in the same second as WORN
        let mut s = in_use();
        assert_eq!(s.wait(1).hear(left_only, 2, -71), Ok(vec![PodEvent::EarbudRemoved]));
    }

    #[test]
    fn the_card_still_shows_when_airpods_connect_while_the_lid_opens() {
        let mut s = Scene::mine();
        s.connect(true).wait(1);
        assert_eq!(s.hear(CASE_OPEN, 1, -50), Ok(vec![PodEvent::CaseOpened]));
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
