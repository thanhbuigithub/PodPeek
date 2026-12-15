use std::time::SystemTime;

use super::{ModelId, PodKind};

/// Bluetooth company id of Apple in manufacturer data.
pub const APPLE_COMPANY_ID: u16 = 0x004C;

const PROXIMITY_PAIRING: u8 = 0x07;
/// Block 0x07 comes in other lengths and formats too. Read as a battery packet, they give made-up values.
const PAYLOAD_LENGTH: u8 = 0x19;
const PAIRED: u8 = 0x01;

/// Battery values of one headset: two buds and a case, or a single battery.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Charge<T> {
    Earbuds { left: T, right: T, case: T },
    Headphones(T),
}

/// One battery as broadcast, in 10% steps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Level {
    pub percent: u8,
    pub charging: bool,
}

/// One "Proximity Pairing" packet: what AirPods and Beats broadcast so an iPhone can show its card.
#[derive(Clone, PartialEq, Debug)]
pub struct Advert {
    pub model: ModelId,
    /// `None` means the headset does not know the value right now. The case battery is only known while a
    /// pod sits in the case, because the pods read it through the charging contacts.
    pub charge: Charge<Option<Level>>,
    pub left_in_ear: bool,
    pub right_in_ear: bool,
    pub any_in_case: bool,
    /// The raw lid bit. It means nothing while both pods are out of the case: use [`Advert::case_open`].
    pub lid_bit_open: bool,
    /// Random Bluetooth address of the sender. It stays the same for several minutes, then changes.
    pub address: u64,
    pub rssi: i16,
    pub at: SystemTime,
    pub raw: Vec<u8>,
}

impl Advert {
    /// Finds and reads the 0x07 block in Apple manufacturer data (the bytes after the company id).
    ///
    /// ```text
    /// [0]  0x07   block type
    /// [1]         0x19 length of the rest
    /// [2]         0x01 already paired with something
    /// [3..4]      model code, little-endian
    /// [5]         status: 0x02 sender in ear, 0x04 both in case, 0x08 other pod in ear,
    ///             0x20 sender is the left pod, 0x40 sender in case
    /// [6]         pod batteries: low nibble sender, high nibble other pod (0-10, 15 = unknown)
    /// [7]         low nibble case battery (0-10, 15 = unknown),
    ///             high nibble charging flags: 1 sender, 2 other pod, 4 case
    /// [8]         lid: bit 0x08 = closed (unverified on all models)
    /// [9]         color
    /// [10]        what the pods are doing (0x04 idle, 0x05 playing music)
    /// [11..26]    encrypted
    /// ```
    pub fn parse(data: &[u8], address: u64, rssi: i16, at: SystemTime) -> Option<Advert> {
        let block = find_block(data, PROXIMITY_PAIRING)?;
        let &[_, PAYLOAD_LENGTH, PAIRED, model_lo, model_hi, status, pods, case, lid, ..] = block else {
            return None;
        };

        let model = ModelId(u16::from_le_bytes([model_lo, model_hi]));
        let flags = case >> 4;
        let sender = level(pods & 0x0F, flags & 1 != 0);
        let other = level(pods >> 4, flags & 2 != 0);
        let (sender_in_ear, other_in_ear) = (status & 0x02 != 0, status & 0x08 != 0);

        let sender_is_left = status & 0x20 != 0;
        let (left_in_ear, right_in_ear) = left_right(sender_is_left, sender_in_ear, other_in_ear);

        let charge = match model.kind() {
            PodKind::Earbuds => {
                let (left, right) = left_right(sender_is_left, sender, other);
                Charge::Earbuds { left, right, case: level(case & 0x0F, flags & 4 != 0) }
            }
            PodKind::Headphones => Charge::Headphones(sender),
        };

        Some(Advert {
            model,
            charge,
            left_in_ear,
            right_in_ear,
            any_in_case: status & 0x44 != 0,
            lid_bit_open: lid & 0x08 == 0,
            address,
            rssi,
            at,
            raw: block.to_vec(),
        })
    }

    pub fn in_ear_count(&self) -> u8 {
        self.left_in_ear as u8 + self.right_in_ear as u8
    }

    /// The lid is open with a pod inside and none worn: the moment an iPhone shows its card.
    pub fn case_open(&self) -> bool {
        self.lid_bit_open && self.any_in_case && self.in_ear_count() == 0
    }
}

/// Apple data is a run of `[type][length][payload]` blocks.
fn find_block(mut data: &[u8], wanted: u8) -> Option<&[u8]> {
    while let &[kind, length, ..] = data {
        if kind == wanted {
            return Some(data);
        }
        data = data.get(2 + length as usize..)?;
    }
    None
}

fn left_right<T>(sender_is_left: bool, sender: T, other: T) -> (T, T) {
    if sender_is_left {
        (sender, other)
    } else {
        (other, sender)
    }
}

fn level(nibble: u8, charging: bool) -> Option<Level> {
    (nibble <= 10).then_some(Level { percent: nibble * 10, charging })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(hex: &str) -> Option<Advert> {
        Advert::parse(&super::super::bytes(hex), 1, -50, SystemTime::UNIX_EPOCH)
    }

    fn at(percent: u8) -> Option<Level> {
        Some(Level { percent, charging: false })
    }

    #[test]
    fn real_packet_while_both_pods_are_worn() {
        let ad = parse("07190136200B878F110004").unwrap();
        assert_eq!(ad.model, ModelId(0x2036));
        assert_eq!(ad.model.name(), "AirPods");
        assert_eq!(ad.charge, Charge::Earbuds { left: at(80), right: at(70), case: None });
        assert!(ad.left_in_ear && ad.right_in_ear && !ad.any_in_case && !ad.case_open());
    }

    #[test]
    fn case_open_packet_has_the_case_battery_and_charging_flags() {
        // AirPods Pro 2, right pod sending from the case, lid open, everything charging, case 40%
        let ad = parse("0719011420449A74310004").unwrap();
        let charging = |percent| Some(Level { percent, charging: true });
        assert_eq!(ad.charge, Charge::Earbuds { left: charging(90), right: charging(100), case: charging(40) });
        assert!(ad.case_open());
        assert!(!parse("0719011420449A74390004").unwrap().case_open(), "lid bit 0x08 means closed");
    }

    #[test]
    fn headphones_have_one_battery() {
        let ad = parse("0719010A2020F600000004").unwrap();
        assert_eq!(ad.charge, Charge::Headphones(at(60)));
    }

    #[test]
    fn the_same_block_in_another_format_is_not_a_headset() {
        // Captured from an unknown Apple device nearby. Version 0.2 showed it as "AirPods" with a case at 100%.
        assert_eq!(parse("071106C69DB7709A966290"), None);
    }

    #[test]
    fn skips_other_apple_blocks_and_rejects_short_or_foreign_data() {
        assert_eq!(parse("10020B00 07190136200B878F110004").unwrap().model, ModelId(0x2036));
        assert_eq!(parse("10020B00"), None);
        assert_eq!(parse("0719013620"), None);
        assert_eq!(parse("10FF"), None);
        assert_eq!(parse(""), None);
    }
}
