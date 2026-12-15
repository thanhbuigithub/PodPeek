use std::fmt;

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

// Codes come from open-source projects (OpenPods, AirPodsDesktop, LibrePods).
// "unverified" marks a code nobody has checked against a real headset for this project.
const KNOWN: &[(u16, &str, PodKind)] = &[
    (0x2002, "AirPods", PodKind::Earbuds),
    (0x200F, "AirPods (2nd generation)", PodKind::Earbuds),
    (0x2013, "AirPods (3rd generation)", PodKind::Earbuds),
    (0x2019, "AirPods 4", PodKind::Earbuds),       // unverified
    (0x201B, "AirPods 4 (ANC)", PodKind::Earbuds), // unverified
    (0x200E, "AirPods Pro", PodKind::Earbuds),
    (0x2014, "AirPods Pro 2", PodKind::Earbuds),
    (0x2024, "AirPods Pro 2 (USB-C)", PodKind::Earbuds),
    (0x200A, "AirPods Max", PodKind::Headphones),
    (0x201F, "AirPods Max (USB-C)", PodKind::Headphones), // unverified
    (0x200B, "Powerbeats Pro", PodKind::Earbuds),
    (0x2011, "Beats Studio Buds", PodKind::Earbuds),
    (0x2012, "Beats Fit Pro", PodKind::Earbuds),
    (0x2016, "Beats Studio Buds+", PodKind::Earbuds), // unverified
    (0x2003, "Powerbeats3", PodKind::Headphones),
    (0x2005, "BeatsX", PodKind::Headphones),
    (0x2006, "Beats Solo3", PodKind::Headphones),
    (0x2009, "Beats Studio3", PodKind::Headphones),
    (0x200C, "Beats Solo Pro", PodKind::Headphones),
    (0x2010, "Beats Flex", PodKind::Headphones),
];

impl ModelId {
    fn known(self) -> Option<&'static (u16, &'static str, PodKind)> {
        KNOWN.iter().find(|(id, ..)| *id == self.0)
    }

    /// Codes not in the table (0x2036 was seen on real AirPods) are shown as plain "AirPods".
    pub fn name(self) -> &'static str {
        self.known().map_or("AirPods", |(_, name, _)| name)
    }

    pub fn kind(self) -> PodKind {
        self.known().map_or(PodKind::Earbuds, |(.., kind)| *kind)
    }
}
