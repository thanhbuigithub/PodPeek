//! The real Bluetooth adapter, opened through Microsoft's WinUSB driver.

use super::usbip::{Controller, Description, UsbError};
use std::ffi::c_void;
use windows::core::{Error, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::Usb::*;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

/// Every USB device has an interface of this class, whatever its driver.
const USB_DEVICE: GUID = GUID::from_u128(0xa5dcbf10_6530_11d2_901f_00c04fb951ed);

pub struct Radio {
    file: HANDLE,
    /// One handle per USB interface. Interface 0 carries commands, events and data.
    interfaces: Vec<WINUSB_INTERFACE_HANDLE>,
    description: Description,
}

// WinUSB allows transfers on one handle from several threads at once.
unsafe impl Send for Radio {}
unsafe impl Sync for Radio {}

fn interface_path(instance: &str) -> Result<Vec<u16>, String> {
    let id: Vec<u16> = instance.encode_utf16().chain([0]).collect();
    let mut length = 0u32;
    let mut list = Vec::new();
    unsafe {
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        let id = PCWSTR(id.as_ptr());
        if CM_Get_Device_Interface_List_SizeW(&mut length, &USB_DEVICE, id, flags) == CR_SUCCESS {
            list = vec![0u16; length as usize];
            if CM_Get_Device_Interface_ListW(&USB_DEVICE, id, &mut list, flags) != CR_SUCCESS {
                list.clear();
            }
        }
    }
    let path: Vec<u16> = list.into_iter().take_while(|c| *c != 0).chain([0]).collect();
    if path.len() < 2 {
        return Err("the adapter has no USB interface to open".into());
    }
    Ok(path)
}

impl Radio {
    pub fn open(instance: &str) -> Result<Self, String> {
        let path = interface_path(instance)?;
        let file = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| format!("open: {e}"))?;
        // From here on Drop closes what was opened.
        let mut radio = Radio { file, interfaces: Vec::new(), description: empty_description() };
        let mut first = WINUSB_INTERFACE_HANDLE::default();
        unsafe { WinUsb_Initialize(file, &mut first) }.map_err(|e| format!("WinUSB: {e}"))?;
        radio.interfaces.push(first);
        for index in 0..8 {
            let mut next = WINUSB_INTERFACE_HANDLE::default();
            if unsafe { WinUsb_GetAssociatedInterface(first, index, &mut next) }.is_err() {
                break;
            }
            radio.interfaces.push(next);
        }
        // An adapter that sleeps would miss the AirPods calling.
        let never: u8 = 0;
        let _ = unsafe { WinUsb_SetPowerPolicy(first, AUTO_SUSPEND, 1, &never as *const u8 as *const c_void) };
        radio.description = radio.describe()?;
        Ok(radio)
    }

    fn descriptor(&self, kind: u8, buffer: &mut [u8]) -> Result<usize, String> {
        let mut length = 0u32;
        unsafe { WinUsb_GetDescriptor(self.interfaces[0], kind, 0, 0, Some(buffer), &mut length) }
            .map_err(|e| format!("descriptor {kind}: {e}"))?;
        Ok(length as usize)
    }

    fn describe(&self) -> Result<Description, String> {
        let mut device = [0u8; 18];
        if self.descriptor(1, &mut device)? != 18 {
            return Err("short device descriptor".into());
        }
        let mut configuration = vec![0u8; 1024];
        let length = self.descriptor(2, &mut configuration)?;
        configuration.truncate(length);

        let mut speed = 0u8;
        let mut size = 1u32;
        let _ = unsafe {
            WinUsb_QueryDeviceInformation(
                self.interfaces[0],
                DEVICE_SPEED,
                &mut size,
                &mut speed as *mut u8 as *mut c_void,
            )
        };
        let word = |at: usize| u16::from_le_bytes([device[at], device[at + 1]]);
        let mut found = Description {
            vendor: word(8),
            product: word(10),
            release: word(12),
            speed: if speed == 3 { 3 } else { 2 },
            class: [device[4], device[5], device[6]],
            configurations: device[17],
            configuration: configuration.get(5).copied().unwrap_or(1),
            ..empty_description()
        };
        found.interfaces = interfaces_in(&configuration);
        for index in 0..8 {
            let mut pipe = WINUSB_PIPE_INFORMATION::default();
            if unsafe { WinUsb_QueryPipe(self.interfaces[0], 0, index, &mut pipe) }.is_err() {
                break;
            }
            match (pipe.PipeType.0, pipe.PipeId & 0x80 != 0) {
                (3, true) => found.events_in = pipe.PipeId,
                (2, true) => found.data_in = pipe.PipeId,
                (2, false) => found.data_out = pipe.PipeId,
                _ => {}
            }
        }
        if found.events_in == 0 || found.data_in == 0 || found.data_out == 0 {
            return Err(format!("not a Bluetooth adapter: {found:?}"));
        }
        Ok(found)
    }

    fn raw_control(&self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, UsbError> {
        let packet = WINUSB_SETUP_PACKET {
            RequestType: setup[0],
            Request: setup[1],
            Value: u16::from_le_bytes([setup[2], setup[3]]),
            Index: u16::from_le_bytes([setup[4], setup[5]]),
            Length: data.len() as u16,
        };
        let mut length = 0u32;
        let buffer = (!data.is_empty()).then_some(data);
        unsafe { WinUsb_ControlTransfer(self.interfaces[0], packet, buffer, Some(&mut length), None) }
            .map_err(classify)?;
        Ok(length as usize)
    }
}

fn empty_description() -> Description {
    Description {
        vendor: 0,
        product: 0,
        release: 0,
        speed: 2,
        class: [0; 3],
        configurations: 1,
        configuration: 1,
        interfaces: Vec::new(),
        events_in: 0,
        data_in: 0,
        data_out: 0,
    }
}

/// Class, subclass and protocol of each interface in a configuration descriptor.
fn interfaces_in(configuration: &[u8]) -> Vec<[u8; 3]> {
    let mut found = Vec::new();
    let mut rest = configuration;
    while rest.len() >= 2 && rest[0] >= 2 && rest.len() >= rest[0] as usize {
        let (one, after) = rest.split_at(rest[0] as usize);
        // Type 4 is an interface. Its alternate settings repeat it.
        if one[1] == 4 && one.len() >= 9 && one[3] == 0 {
            found.push([one[5], one[6], one[7]]);
        }
        rest = after;
    }
    found
}

fn classify(error: Error) -> UsbError {
    // The Windows error number: cancelled, or one of those that mean "device gone".
    match error.code().0 as u32 & 0xFFFF {
        995 => UsbError::Cancelled,
        2 | 6 | 22 | 433 | 1167 | 1617 => UsbError::Gone(error.to_string()),
        _ => UsbError::Stalled(error.to_string()),
    }
}

impl Controller for Radio {
    fn description(&self) -> &Description {
        &self.description
    }

    fn control(&self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, UsbError> {
        let value = u16::from_le_bytes([setup[2], setup[3]]);
        let index = u16::from_le_bytes([setup[4], setup[5]]);
        match (setup[0], setup[1]) {
            // Address, configuration and device features belong to WinUSB and are already set.
            (0x00, 0x01 | 0x03 | 0x05 | 0x09) => Ok(0),
            // Choose the setting of an interface. Every setting other than 0 of the second interface is for voice,
            // which is not carried: calls cannot use the AirPods microphone.
            (0x01, 0x0B) => {
                if index != 0 && value != 0 {
                    return Err(UsbError::Stalled("voice is not carried".into()));
                }
                if let Some(interface) = self.interfaces.get(index as usize) {
                    unsafe { WinUsb_SetCurrentAlternateSetting(*interface, value as u8) }.map_err(classify)?;
                }
                Ok(0)
            }
            // Clear a halted endpoint.
            (0x02, 0x01) => {
                self.reset(index as u8);
                Ok(0)
            }
            (0x80, 0x06) => {
                let mut length = 0u32;
                let [kind, number] = value.to_be_bytes();
                let first = self.interfaces[0];
                unsafe { WinUsb_GetDescriptor(first, kind, number, index, Some(data), &mut length) }
                    .map_err(classify)?;
                // Without "can wake the computer" Windows does not let the virtual adapter
                // sleep. USB/IP has no way to wake it again.
                if kind == 2 && length >= 8 {
                    data[7] &= !0x20;
                }
                Ok(length as usize)
            }
            _ => self.raw_control(setup, data),
        }
    }

    fn read(&self, endpoint: u8, buffer: &mut [u8]) -> Result<usize, UsbError> {
        let mut length = 0u32;
        unsafe { WinUsb_ReadPipe(self.interfaces[0], endpoint, Some(buffer), Some(&mut length), None) }
            .map_err(classify)?;
        Ok(length as usize)
    }

    fn write(&self, endpoint: u8, data: &[u8]) -> Result<(), UsbError> {
        let mut length = 0u32;
        unsafe { WinUsb_WritePipe(self.interfaces[0], endpoint, data, Some(&mut length), None) }.map_err(classify)?;
        if length as usize != data.len() {
            return Err(UsbError::Stalled(format!("{length} of {} bytes", data.len())));
        }
        Ok(())
    }

    fn reset(&self, endpoint: u8) {
        let _ = unsafe { WinUsb_ResetPipe(self.interfaces[0], endpoint) };
    }

    fn cancel(&self) {
        let d = &self.description;
        for endpoint in [d.events_in, d.data_in, d.data_out] {
            let _ = unsafe { WinUsb_AbortPipe(self.interfaces[0], endpoint) };
        }
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        unsafe {
            for interface in self.interfaces.iter().rev() {
                let _ = WinUsb_Free(*interface);
            }
            let _ = CloseHandle(self.file);
        }
    }
}
