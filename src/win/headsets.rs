use crate::pods::ModelId;

/// What Windows recorded about the maker of a paired device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Product {
    /// Made by Apple. The product id is the model code in the broadcasts.
    Apple(ModelId),
    Other,
    /// Windows has no vendor or product id for it.
    Unknown,
}

/// A classic Bluetooth device paired with this PC.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Headset {
    pub name: String,
    pub address: u64,
    pub product: Product,
    pub connected: bool,
}

/// Keeps track of the paired devices and whether they are connected.
pub struct Monitor {}

impl Monitor {
    /// `on_change` gets the full list, sorted by name, whenever something in it changed. It runs on a Windows thread pool thread.
    pub fn start(on_change: impl Fn(Vec<Headset>) + Send + Sync + 'static) -> windows::core::Result<Monitor> {
        let _ = on_change;
        todo!()
    }
}
