use std::fmt;

use crate::modes::Mode;

/// Model code in the Bluetooth LE packet. It is also the Bluetooth product id that Windows records when
/// the headset is paired, which is how the app recognizes the user's own headset.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ModelId(pub u16);

impl fmt::Debug for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "0x{:04X}", self.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PodKind {
    /// Two earbuds and a charging case.
    Earbuds,
    /// A single battery and no case: over-ear headphones and neckbands.
    Headphones,
}

const NO_MODES: &[Mode] = &[];
const WITHOUT_ADAPTIVE: &[Mode] = &[Mode::Off, Mode::Transparency, Mode::NoiseCancelling];
const ALL_MODES: &[Mode] = &Mode::ALL;

type Known = (u16, &'static str, PodKind, &'static [Mode]);

// Codes come from open-source projects (OpenPods, AirPodsDesktop, LibrePods).
// "unverified" marks a code nobody has checked against a real headset for this project.
// The listening modes of Beats headsets are left out: nobody has tried them with the listening modes service.
const KNOWN: &[Known] = &[
    (0x2002, "AirPods", PodKind::Earbuds, NO_MODES),
    (0x200F, "AirPods (2nd generation)", PodKind::Earbuds, NO_MODES),
    (0x2013, "AirPods (3rd generation)", PodKind::Earbuds, NO_MODES),
    (0x2019, "AirPods 4", PodKind::Earbuds, NO_MODES), // unverified
    (0x201B, "AirPods 4 (ANC)", PodKind::Earbuds, ALL_MODES), // unverified
    (0x200E, "AirPods Pro", PodKind::Earbuds, WITHOUT_ADAPTIVE),
    (0x2014, "AirPods Pro 2", PodKind::Earbuds, ALL_MODES),
    (0x2024, "AirPods Pro 2 (USB-C)", PodKind::Earbuds, ALL_MODES),
    (0x200A, "AirPods Max", PodKind::Headphones, WITHOUT_ADAPTIVE),
    (0x201F, "AirPods Max (USB-C)", PodKind::Headphones, WITHOUT_ADAPTIVE), // unverified
    (0x200B, "Powerbeats Pro", PodKind::Earbuds, NO_MODES),
    (0x2011, "Beats Studio Buds", PodKind::Earbuds, NO_MODES),
    (0x2012, "Beats Fit Pro", PodKind::Earbuds, NO_MODES),
    (0x2016, "Beats Studio Buds+", PodKind::Earbuds, NO_MODES), // unverified
    (0x2003, "Powerbeats3", PodKind::Headphones, NO_MODES),
    (0x2005, "BeatsX", PodKind::Headphones, NO_MODES),
    (0x2006, "Beats Solo3", PodKind::Headphones, NO_MODES),
    (0x2009, "Beats Studio3", PodKind::Headphones, NO_MODES),
    (0x200C, "Beats Solo Pro", PodKind::Headphones, NO_MODES),
    (0x2010, "Beats Flex", PodKind::Headphones, NO_MODES),
];

impl ModelId {
    fn known(self) -> Option<&'static Known> {
        KNOWN.iter().find(|(id, ..)| *id == self.0)
    }

    /// Codes not in the table (0x2036 was seen on real AirPods) are shown as plain "AirPods".
    pub fn name(self) -> &'static str {
        self.known().map_or("AirPods", |(_, name, ..)| name)
    }

    pub fn kind(self) -> PodKind {
        self.known().map_or(PodKind::Earbuds, |(_, _, kind, _)| *kind)
    }

    /// The listening modes it has. A code not in the table is a newer model, which gets the benefit of the doubt: the
    /// card only offers modes once the headset has said which one it is in.
    pub fn modes(self) -> &'static [Mode] {
        self.known().map_or(ALL_MODES, |(.., modes)| modes)
    }
}
