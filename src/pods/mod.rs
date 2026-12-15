//! What AirPods broadcast, and what the app makes of it. Nothing here calls Windows.

mod advert;
mod model;
mod tracker;

pub use advert::{Advert, Charge, Level, APPLE_COMPANY_ID};
pub use model::{ModelId, PodKind};
pub use tracker::{Ignored, Own, PodEvent, Reading, Tracker};

#[cfg(test)]
fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    digits.chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}
