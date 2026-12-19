use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use windows::core::{w, Ref, Result, HSTRING};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::TypedEventHandler;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::registry;
use crate::home::log;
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
pub struct Monitor {
    watcher: DeviceWatcher,
    /// The event handlers only hold weak references, so dropping the monitor ends the notifications.
    _tracker: Arc<Tracker>,
}

impl Monitor {
    /// `on_change` gets the full list, sorted by name, whenever something in it changed. It runs on a Windows thread pool thread.
    pub fn start(on_change: impl Fn(Vec<Headset>) + Send + Sync + 'static) -> windows::core::Result<Monitor> {
        let tracker = Arc::new(Tracker { state: Mutex::default(), on_change: Box::new(on_change) });
        let watcher =
            DeviceInformation::CreateWatcherAqsFilter(&BluetoothDevice::GetDeviceSelectorFromPairingState(true)?)?;

        let weak = Arc::downgrade(&tracker);
        watcher.Added(&TypedEventHandler::new(move |_, info: Ref<DeviceInformation>| {
            Tracker::added(&weak, info.ok()?.Id()?);
            Ok(())
        }))?;
        let weak = Arc::downgrade(&tracker);
        watcher.Removed(&TypedEventHandler::new(move |_, info: Ref<DeviceInformationUpdate>| {
            let id = info.ok()?.Id()?;
            if let Some(tracker) = weak.upgrade() {
                tracker.state().devices.remove(&id);
                tracker.refresh();
            }
            Ok(())
        }))?;
        let weak = Arc::downgrade(&tracker);
        watcher.Updated(&TypedEventHandler::new(move |_, info: Ref<DeviceInformationUpdate>| {
            let id = info.ok()?.Id()?;
            if let Some(tracker) = weak.upgrade() {
                // Opening it failed before, so try again
                if !tracker.state().devices.contains_key(&id) {
                    Tracker::added(&weak, id);
                } else {
                    tracker.refresh();
                }
            }
            Ok(())
        }))?;
        let weak = Arc::downgrade(&tracker);
        watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
            if let Some(tracker) = weak.upgrade() {
                tracker.state().enumerated = true;
                tracker.refresh();
            }
            Ok(())
        }))?;

        watcher.Start()?;
        Ok(Monitor { watcher, _tracker: tracker })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
    }
}

struct Tracker {
    state: Mutex<State>,
    on_change: Box<dyn Fn(Vec<Headset>) + Send + Sync>,
}

#[derive(Default)]
struct State {
    /// By device id. `None` while Windows is still opening the device.
    devices: HashMap<HSTRING, Option<BluetoothDevice>>,
    enumerated: bool,
    /// Something happened since the devices were last read.
    stale: bool,
    /// A thread is in the loop of [`Tracker::refresh`].
    refreshing: bool,
    reported: Option<Vec<Headset>>,
}

impl Tracker {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn added(this: &Weak<Tracker>, id: HSTRING) {
        let Some(tracker) = this.upgrade() else { return };
        tracker.state().devices.insert(id.clone(), None);

        let weak = this.clone();
        let opening = BluetoothDevice::FromIdAsync(&id).and_then(|operation| {
            let id = id.clone();
            operation.when(move |device| {
                if let Some(tracker) = weak.upgrade() {
                    tracker.opened(&weak, &id, device);
                }
            })
        });
        if let Err(error) = opening {
            tracker.opened(this, &id, Err(error));
        }
    }

    fn opened(&self, this: &Weak<Tracker>, id: &HSTRING, device: Result<BluetoothDevice>) {
        let watched = device.and_then(|device| {
            let weak = this.clone();
            let handler = TypedEventHandler::new(move |_, _| {
                if let Some(tracker) = weak.upgrade() {
                    tracker.refresh();
                }
                Ok(())
            });
            device.ConnectionStatusChanged(&handler)?;
            device.NameChanged(&handler)?;
            Ok(device)
        });

        match watched {
            // The entry is gone if the device was unpaired in the meantime.
            Ok(device) => {
                if let Some(entry) = self.state().devices.get_mut(id) {
                    *entry = Some(device);
                }
            }
            Err(error) => {
                log(format!("Could not open Bluetooth device: {error}"));
                self.state().devices.remove(id);
            }
        }
        self.refresh();
    }

    /// Reads all devices and reports the list if it changed. Events arrive on several threads at once, so only one
    /// thread reads and reports, and the others leave it a note. That keeps the reports in order without a lock
    /// around `on_change`.
    fn refresh(&self) {
        {
            let mut state = self.state();
            state.stale = true;
            if state.refreshing || !state.enumerated {
                return;
            }
            state.refreshing = true;
        }
        loop {
            let devices: Vec<BluetoothDevice> = {
                let mut state = self.state();
                let opening = state.devices.values().any(Option::is_none);
                if opening || !state.stale {
                    state.refreshing = false;
                    return;
                }
                state.stale = false;
                state.devices.values().flatten().cloned().collect()
            };

            let mut headsets: Vec<Headset> = devices.iter().filter_map(|device| read(device).ok()).collect();
            headsets.sort_by_cached_key(|headset| (headset.name.to_lowercase(), headset.address));

            let changed = self.state().reported.as_ref() != Some(&headsets);
            if changed {
                self.state().reported = Some(headsets.clone());
                for Headset { name, product, connected, .. } in &headsets {
                    log(format!(
                        "Paired: {name} ({product:?}, {})",
                        if *connected { "connected" } else { "not connected" }
                    ));
                }
                (self.on_change)(headsets);
            }
        }
    }
}

fn read(device: &BluetoothDevice) -> Result<Headset> {
    let address = device.BluetoothAddress()?;
    Ok(Headset {
        name: device.Name()?.to_string(),
        address,
        product: product(address),
        connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
    })
}

fn product(address: u64) -> Product {
    let key = format!(r"SYSTEM\CurrentControlSet\Services\BTHPORT\Parameters\Devices\{address:012x}");
    let value = |name| registry::dword(HKEY_LOCAL_MACHINE, &key, name);
    classify(value(w!("VIDType")), value(w!("VID")), value(w!("PID")))
}

/// `vid_type` says who assigned the vendor id: 1 is the Bluetooth SIG, 2 is the USB forum.
fn classify(vid_type: Option<u32>, vid: Option<u32>, pid: Option<u32>) -> Product {
    match (vid_type, vid, pid) {
        (Some(1), Some(0x004C), Some(pid)) | (Some(2), Some(0x05AC), Some(pid)) => Product::Apple(ModelId(pid as u16)),
        (Some(_), Some(_), Some(_)) => Product::Other,
        _ => Product::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_is_recognized_by_either_of_its_vendor_ids() {
        assert_eq!(classify(Some(1), Some(0x004C), Some(0x2036)), Product::Apple(ModelId(0x2036)));
        assert_eq!(classify(Some(2), Some(0x05AC), Some(0x2014)), Product::Apple(ModelId(0x2014)));
        assert_eq!(classify(Some(2), Some(0x004C), Some(0x2036)), Product::Other);
        assert_eq!(classify(Some(2), Some(0x054C), Some(0x0CD3)), Product::Other);
    }

    #[test]
    fn a_missing_value_means_unknown() {
        assert_eq!(classify(None, Some(0x004C), Some(0x2036)), Product::Unknown);
        assert_eq!(classify(Some(1), None, Some(0x2036)), Product::Unknown);
        assert_eq!(classify(Some(1), Some(0x004C), None), Product::Unknown);
    }
}
