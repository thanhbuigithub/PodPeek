//! Moves the Bluetooth adapter to Microsoft's WinUSB driver and back. Needs administrator rights.
//!
//! The order of the calls follows AirPods Native for Windows (https://github.com/Gumko/airpods-native-win, MIT).

use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Devices::Bluetooth::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_Service, DEVPROPTYPE};
use windows::Win32::Foundation::{CloseHandle, DEVPROPKEY, HANDLE};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::IO::DeviceIoControl;

const WINUSB_ID: &str = r"USB\MS_COMP_WINUSB";
/// Ends the link to one Bluetooth address.
const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or_default())
}

fn property(instance: &str, key: &DEVPROPKEY) -> Option<String> {
    let id = wide(instance);
    let mut node = 0u32;
    let mut kind = DEVPROPTYPE::default();
    let mut buffer = [0u16; 260];
    let mut size = size_of_val(&buffer) as u32;
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let out = buffer.as_mut_ptr() as *mut u8;
        if CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(out), &mut size, 0) != CR_SUCCESS {
            return None;
        }
    }
    Some(text(&buffer))
}

/// The driver service of a device that is present: `BTHUSB`, `WINUSB` or empty.
pub fn service(instance: &str) -> Option<String> {
    property(instance, &DEVPKEY_Device_Service).map(|s| s.to_uppercase())
}

fn inf(instance: &str) -> Option<String> {
    property(instance, &DEVPKEY_Device_DriverInfPath)
}

/// The one USB Bluetooth adapter that Windows uses.
pub fn find_adapter() -> Result<String, String> {
    let mut found = Vec::new();
    unsafe {
        let usb = wide("USB");
        let set = SetupDiGetClassDevsW(None, PCWSTR(usb.as_ptr()), None, DIGCF_ALLCLASSES | DIGCF_PRESENT)
            .map_err(|e| format!("device list: {e}"))?;
        for index in 0.. {
            let mut device = new_device();
            if SetupDiEnumDeviceInfo(set, index, &mut device).is_err() {
                break;
            }
            let mut id = [0u16; 260];
            if SetupDiGetDeviceInstanceIdW(set, &device, Some(&mut id), None).is_ok() {
                let id = text(&id);
                if service(&id).as_deref() == Some("BTHUSB") {
                    found.push(id);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(format!("expected one Bluetooth adapter, found {n}: {found:?}")),
    }
}

fn new_device() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
}

/// Runs `f` with the device opened for installation. `f` returns whether Windows asked
/// for a restart of the computer.
fn with_device(
    instance: &str,
    f: impl FnOnce(HDEVINFO, &mut SP_DEVINFO_DATA) -> windows::core::Result<bool>,
) -> Result<bool, String> {
    unsafe {
        let set = SetupDiCreateDeviceInfoList(None, None).map_err(|e| e.to_string())?;
        let id = wide(instance);
        let mut device = new_device();
        let result = SetupDiOpenDeviceInfoW(set, PCWSTR(id.as_ptr()), None, 0, Some(&mut device))
            .and_then(|()| f(set, &mut device));
        let _ = SetupDiDestroyDeviceInfoList(set);
        result.map_err(|e| e.to_string())
    }
}

fn remove_driver(instance: &str) -> Result<bool, String> {
    with_device(instance, |set, device| unsafe {
        let mut restart = BOOL(0);
        DiInstallDevice(None, set, device, None, DIIDFLAG_INSTALLNULLDRIVER, Some(&mut restart))?;
        Ok(restart.as_bool())
    })
}

fn install_best_driver(instance: &str) -> Result<bool, String> {
    with_device(instance, |set, device| unsafe {
        let mut restart = BOOL(0);
        DiInstallDevice(None, set, device, None, DIINSTALLDEVICE_FLAGS(0), Some(&mut restart))?;
        Ok(restart.as_bool())
    })
}

/// Finds the plain WinUSB entry in Windows' own file. A device only gets the entries of its
/// own class, so for one that has a driver the list must belong to the empty set (`None`).
unsafe fn winusb_entry(
    set: HDEVINFO,
    device: Option<*mut SP_DEVINFO_DATA>,
) -> windows::core::Result<SP_DRVINFO_DATA_V2_W> {
    let same = device.map(|d| d as *const SP_DEVINFO_DATA);
    let mut params = SP_DEVINSTALL_PARAMS_W {
        cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
        Flags: DI_ENUMSINGLEINF,
        FlagsEx: DI_FLAGSEX_ALLOWEXCLUDEDDRVS,
        ..Default::default()
    };
    let inf = system_folder().with_file_name("INF").join("winusb.inf");
    for (to, from) in params.DriverPath.iter_mut().zip(wide(&inf.to_string_lossy())) {
        *to = from;
    }
    SetupDiSetDeviceInstallParamsW(set, same, &params)?;
    SetupDiBuildDriverInfoList(set, device, SPDIT_CLASSDRIVER)?;
    let mut index = 0;
    loop {
        let mut driver =
            SP_DRVINFO_DATA_V2_W { cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32, ..Default::default() };
        // The end of the list is an error too, and the right one when nothing matched.
        SetupDiEnumDriverInfoW(set, same, SPDIT_CLASSDRIVER, index, &mut driver)?;
        if hardware_id(set, same, &driver).eq_ignore_ascii_case(WINUSB_ID) {
            return Ok(driver);
        }
        index += 1;
    }
}

unsafe fn hardware_id(set: HDEVINFO, device: Option<*const SP_DEVINFO_DATA>, driver: &SP_DRVINFO_DATA_V2_W) -> String {
    // The id follows the fixed part, so the buffer is larger than the structure.
    let mut buffer = [0u64; 512];
    let detail = buffer.as_mut_ptr() as *mut SP_DRVINFO_DETAIL_DATA_W;
    (*detail).cbSize = size_of::<SP_DRVINFO_DETAIL_DATA_W>() as u32;
    let size = size_of_val(&buffer);
    let _ = SetupDiGetDriverInfoDetailW(set, device, driver, Some(detail), size as u32, None);
    let start = &raw const (*detail).HardwareID as *const u16;
    let offset = start as usize - detail as usize;
    text(std::slice::from_raw_parts(start, (size - offset) / 2))
}

/// Moves the adapter to WinUSB. When this fails, call `restore`.
pub fn use_winusb(instance: &str) -> Result<(), String> {
    // Look first: until here nothing has changed.
    with_device(instance, |set, _| unsafe { winusb_entry(set, None).map(|_| false) })
        .map_err(|e| format!("no WinUSB entry: {e}"))?;
    if remove_driver(instance).map_err(|e| format!("release the adapter: {e}"))? {
        return Err("Windows wants a restart because a program still uses Bluetooth".into());
    }
    sleep(Duration::from_millis(500));
    let restart = with_device(instance, |set, device| unsafe {
        let driver = winusb_entry(set, Some(device))?;
        let mut restart = BOOL(0);
        let flags = DIINSTALLDEVICE_FLAGS(0);
        DiInstallDevice(None, set, device, Some(&driver), flags, Some(&mut restart))?;
        Ok(restart.as_bool())
    });
    if restart.map_err(|e| format!("install WinUSB: {e}"))? {
        return Err("Windows wants a restart to install WinUSB".into());
    }
    Ok(())
}

/// Gives the adapter back to its own driver. Safe to call at any time, also twice.
pub fn restore(instance: &str) -> Result<String, String> {
    if is_native(instance) {
        return Ok("already on its own driver".into());
    }
    let first = remove_driver(instance).and_then(|_| {
        sleep(Duration::from_millis(500));
        install_best_driver(instance)
    });
    if wait_native(instance) {
        return Ok(format!("restored: {}", inf(instance).unwrap_or_default()));
    }
    // Second way: forget the device and let Windows find it again.
    let system = system_folder();
    let tool = system.join("pnputil.exe");
    let removed = Command::new(&tool).args(["/remove-device", instance]).output();
    let scanned = Command::new(&tool).arg("/scan-devices").output();
    if wait_native(instance) {
        return Ok(format!("restored by a new search: {}", inf(instance).unwrap_or_default()));
    }
    Err(format!("first: {first:?}, remove: {removed:?}, search: {scanned:?}"))
}

fn is_native(instance: &str) -> bool {
    service(instance).as_deref() == Some("BTHUSB")
}

fn wait_native(instance: &str) -> bool {
    (0..30).any(|_| {
        is_native(instance) || {
            sleep(Duration::from_millis(300));
            false
        }
    })
}

/// `C:\Windows\System32`. Not from the environment, which a user can change and an elevated program must not trust.
pub fn system_folder() -> PathBuf {
    let mut buffer = [0u16; 260];
    unsafe { GetSystemDirectoryW(Some(&mut buffer)) };
    PathBuf::from(text(&buffer))
}

/// Ends every open Bluetooth link, so that nothing holds on to the adapter. Returns how many there were.
pub fn disconnect_all() -> usize {
    let mut connected = Vec::new();
    unsafe {
        let mut radio = HANDLE::default();
        let find = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
        let Ok(radios) = BluetoothFindFirstRadio(&find, &mut radio) else { return 0 };
        let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnConnected: true.into(),
            hRadio: radio,
            ..Default::default()
        };
        let mut device =
            BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
        if let Ok(devices) = BluetoothFindFirstDevice(&search, &mut device) {
            loop {
                if device.fConnected.as_bool() {
                    connected.push(device.Address.Anonymous.ullLong);
                }
                if BluetoothFindNextDevice(devices, &mut device).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(devices);
        }
        for address in &connected {
            let mut returned = 0u32;
            let _ = DeviceIoControl(
                radio,
                IOCTL_BTH_DISCONNECT_DEVICE,
                Some(address as *const u64 as *const _),
                8,
                None,
                0,
                Some(&mut returned),
                None,
            );
        }
        let _ = CloseHandle(radio);
        let _ = BluetoothFindRadioClose(radios);
    }
    connected.len()
}
