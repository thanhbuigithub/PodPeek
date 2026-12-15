use std::time::{Duration, SystemTime};

use windows::core::{Ref, Result};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs as Received, BluetoothLEAdvertisementWatcher as Watcher,
    BluetoothLEAdvertisementWatcherStatus as Status, BluetoothLEAdvertisementWatcherStoppedEventArgs as Stopped,
    BluetoothLEManufacturerData, BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::BluetoothAddressType;
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::DataReader;

use crate::home::log;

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
pub struct Scanner {
    watcher: Watcher,
    received: i64,
    stopped: i64,
}

impl Scanner {
    /// `company`: only deliver advertisements of this company, or all of them. `on_packet` runs on a Windows
    /// thread pool thread. Nothing is received until [`Scanner::ensure_running`].
    pub fn new(
        company: Option<u16>,
        on_packet: impl Fn(Packet) + Send + Sync + 'static,
    ) -> windows::core::Result<Scanner> {
        let watcher = Watcher::new()?;
        watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
        if let Some(company) = company {
            let wanted = BluetoothLEManufacturerData::new()?;
            wanted.SetCompanyId(company)?;
            watcher.AdvertisementFilter()?.Advertisement()?.ManufacturerData()?.Append(&wanted)?;
        }

        let received = watcher.Received(&TypedEventHandler::new(move |_, args: Ref<Received>| {
            // One advertisement can carry data of several companies. The filter only asks for one of them to match.
            for packet in read(args.ok()?)?.into_iter().filter(|p| company.is_none_or(|company| p.company == company)) {
                on_packet(packet);
            }
            Ok(())
        }))?;
        let stopped = watcher.Stopped(&TypedEventHandler::new(|_, args: Ref<Stopped>| {
            log(format!("BLE scan stopped ({:?}). Will try to restart it.", args.ok()?.Error()?));
            Ok(())
        }))?;
        Ok(Scanner { watcher, received, stopped })
    }

    /// Starts scanning if it is not running. Call it from time to time: the scan stops when Bluetooth is turned off.
    pub fn ensure_running(&self) {
        if matches!(self.watcher.Status(), Ok(Status::Started | Status::Stopping)) {
            return;
        }
        match self.watcher.Start() {
            Ok(()) => log("Bluetooth LE scan started"),
            Err(error) => log(format!("Could not start Bluetooth LE scan: {error}")),
        }
    }

    pub fn is_running(&self) -> bool {
        self.watcher.Status() == Ok(Status::Started)
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let _ = self.watcher.RemoveReceived(self.received);
        let _ = self.watcher.RemoveStopped(self.stopped);
        let _ = self.watcher.Stop();
    }
}

fn read(args: &Received) -> Result<Vec<Packet>> {
    let address = args.BluetoothAddress()?;
    let address_is_random = args.BluetoothAddressType()? == BluetoothAddressType::Random;
    let rssi = args.RawSignalStrengthInDBm()?;
    let at = system_time(args.Timestamp()?.UniversalTime);

    let mut packets = Vec::new();
    for section in args.Advertisement()?.ManufacturerData()? {
        let buffer = section.Data()?;
        let mut data = vec![0; buffer.Length()? as usize];
        DataReader::FromBuffer(&buffer)?.ReadBytes(&mut data)?;
        packets.push(Packet { company: section.CompanyId()?, data, address, address_is_random, rssi, at });
    }
    Ok(packets)
}

/// WinRT counts 100 ns steps from the year 1601.
fn system_time(ticks: i64) -> SystemTime {
    const UNIX_EPOCH_TICKS: i64 = 11_644_473_600 * 10_000_000;
    let since_1970 = u64::try_from(ticks.saturating_sub(UNIX_EPOCH_TICKS)).unwrap_or(0);
    SystemTime::UNIX_EPOCH + Duration::from_micros(since_1970 / 10)
}
