use std::time::SystemTime;

/// Manufacturer data of one Bluetooth LE advertisement.
pub struct Packet {
    pub company: u16,
    pub data: Vec<u8>,
    pub address: u64,
    pub address_is_random: bool,
    pub rssi: i16,
    pub at: SystemTime,
}

/// Listens for Bluetooth LE advertisements. Needs no pairing.
pub struct Scanner {}

impl Scanner {
    /// `company`: only deliver advertisements of this company, or all of them. `on_packet` runs on a Windows
    /// thread pool thread. Nothing is received until [`Scanner::ensure_running`].
    pub fn new(
        company: Option<u16>,
        on_packet: impl Fn(Packet) + Send + Sync + 'static,
    ) -> windows::core::Result<Scanner> {
        let _ = (company, on_packet);
        todo!()
    }

    /// Starts scanning if it is not running. Call it from time to time: the scan stops when Bluetooth is turned off.
    pub fn ensure_running(&self) {
        todo!()
    }
}
