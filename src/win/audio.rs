//! Connects and disconnects a paired Bluetooth headset and makes it the default speaker, the way the
//! "Connect" button in Windows Settings does. Every function blocks: do not call them on the UI thread.

use std::ffi::c_void;
use std::sync::{mpsc, OnceLock};

use windows::core::{IUnknown, IUnknown_Vtbl, Interface, Result, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eMultimedia, eRender, EDataFlow, ERole, IConnector, IDeviceTopology, IMMDevice,
    IMMDeviceEnumerator, IPart, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSPROPSETID_BtAudio, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_BTAUDIO,
    KSPROPERTY_ONESHOT_DISCONNECT, KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED, STGM_READ,
};

use crate::home::log;

pub struct Endpoint {
    pub name: String,
    pub is_output: bool,
    pub is_active: bool,
    /// The music endpoint (A2DP), not the call endpoint (hands-free).
    pub is_stereo: bool,
    pub can_connect: bool,
}

/// Sends the connect command. Returns how many endpoints took it: 0 means the headset was not found.
pub fn connect(device_name: &str) -> usize {
    let device_name = device_name.to_owned();
    on_audio_thread(move || send_one_shot(&device_name, KSPROPERTY_ONESHOT_RECONNECT))
}

pub fn disconnect(device_name: &str) -> usize {
    let device_name = device_name.to_owned();
    on_audio_thread(move || send_one_shot(&device_name, KSPROPERTY_ONESHOT_DISCONNECT))
}

/// Makes the headset the default speaker. Returns false while its endpoint is not ready.
pub fn set_default_output(device_name: &str) -> bool {
    let device_name = device_name.to_owned();
    on_audio_thread(move || make_default(&device_name))
}

/// Hides the headset's microphone from every app. Returns false when there is none at the moment. Windows remembers it
/// for this pair of headset and Bluetooth adapter.
pub fn hide_microphone(device_name: &str) -> bool {
    let device_name = device_name.to_owned();
    on_audio_thread(move || hide_inputs(&device_name))
}

pub fn endpoints(trace: &mut Vec<String>) -> Vec<Endpoint> {
    let (endpoints, steps) = on_audio_thread(|| {
        let mut steps = Vec::new();
        let endpoints: Vec<Endpoint> = enumerate(&mut steps).into_iter().map(|found| found.endpoint).collect();
        (endpoints, steps)
    });
    trace.extend(steps);
    endpoints
}

/// Runs `work` on the one thread that owns every Core Audio object. It has to be an STA: on an MTA thread,
/// asking an endpoint for IDeviceTopology fails with E_NOINTERFACE.
fn on_audio_thread<T: Default + Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    type Job = Box<dyn FnOnce() + Send>;
    static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

    let jobs = JOBS.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || {
            if let Err(error) = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok() {
                log(format!("Could not set up the audio thread: {error}"));
            }
            for job in jobs {
                job();
            }
        });
        if let Err(error) = thread {
            log(format!("Could not start the audio thread: {error}"));
        }
        sender
    });

    let (reply, result) = mpsc::sync_channel(1);
    let _ = jobs.send(Box::new(move || {
        let _ = reply.send(work());
    }));
    result.recv().unwrap_or_default()
}

struct Found {
    endpoint: Endpoint,
    id: String,
    control: Option<IKsControl>,
}

fn find(device_name: &str) -> impl Iterator<Item = Found> {
    let wanted = device_name.to_lowercase();
    enumerate(&mut Vec::new()).into_iter().filter(move |found| found.endpoint.name.to_lowercase().contains(&wanted))
}

fn send_one_shot(device_name: &str, command: KSPROPERTY_BTAUDIO) -> usize {
    let property = KSIDENTIFIER {
        Anonymous: KSIDENTIFIER_0 {
            Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: command.0 as u32, Flags: KSPROPERTY_TYPE_GET },
        },
    };
    let action = if command == KSPROPERTY_ONESHOT_RECONNECT { "Connect" } else { "Disconnect" };

    let mut sent = 0;
    for found in find(device_name) {
        let Some(control) = found.control else { continue };
        let size = size_of::<KSIDENTIFIER>() as u32;
        let result = unsafe { control.KsProperty(&property, size, std::ptr::null_mut(), 0, &mut 0) };
        log(format!("{action} → {}: {}", found.endpoint.name, hex(&result)));
        sent += result.is_ok() as usize;
    }
    sent
}

fn make_default(device_name: &str) -> bool {
    let Some(Found { endpoint, id, .. }) = find(device_name)
        .filter(|found| found.endpoint.is_output && found.endpoint.is_active)
        .min_by_key(|found| !found.endpoint.is_stereo)
    else {
        return false;
    };

    let Some(policy) = policy_config() else { return false };
    let id = HSTRING::from(id);
    let results = [eConsole, eMultimedia].map(|role| policy.set_default_endpoint(&id, role));
    log(format!("Set default speaker: {} ({}, {})", endpoint.name, hex(&results[0]), hex(&results[1])));
    results.iter().all(Result::is_ok)
}

fn hide_inputs(device_name: &str) -> bool {
    let Some(policy) = policy_config() else { return false };
    let mut hidden = false;
    for Found { endpoint, id, .. } in find(device_name).filter(|f| !f.endpoint.is_output && f.endpoint.is_active) {
        let result = policy.set_endpoint_visibility(&HSTRING::from(id), false);
        log(format!("Hide microphone: {} ({})", endpoint.name, hex(&result)));
        hidden |= result.is_ok();
    }
    hidden
}

fn policy_config() -> Option<IPolicyConfig> {
    unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) }
        .inspect_err(|error| log(format!("Could not open the sound settings: {error}")))
        .ok()
}

fn enumerate(trace: &mut Vec<String>) -> Vec<Found> {
    let mut all = Vec::new();
    if let Err(error) = try_enumerate(trace, &mut all) {
        log(format!("Could not list the audio devices: {error}"));
    }
    all
}

fn try_enumerate(trace: &mut Vec<String>, all: &mut Vec<Found>) -> Result<()> {
    let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
    for flow in [eRender, eCapture] {
        let states = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
        let devices = unsafe { enumerator.EnumAudioEndpoints(flow, states) }?;
        for i in 0..unsafe { devices.GetCount() }? {
            match unsafe { devices.Item(i) }.and_then(|device| describe(&enumerator, &device, flow, trace)) {
                Ok(found) => all.extend(found),
                Err(error) => log(format!("Skipping an endpoint: {error}")),
            }
        }
    }
    Ok(())
}

/// `None`: not a Bluetooth endpoint.
fn describe(
    enumerator: &IMMDeviceEnumerator,
    device: &IMMDevice,
    flow: EDataFlow,
    trace: &mut Vec<String>,
) -> Result<Option<Found>> {
    let topology: IDeviceTopology = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    let Ok(connector) = (unsafe { topology.GetConnector(0) }) else { return Ok(None) };
    // The id of the driver filter behind the endpoint contains BTHENUM (music) or BTHHFENUM (calls).
    let Ok(adapter) = take_string(unsafe { connector.GetDeviceIdConnectedTo() }) else { return Ok(None) };
    let kind = adapter.to_uppercase();
    if !kind.contains("BTH") {
        return Ok(None);
    }

    let id = take_string(unsafe { device.GetId() })?;
    let name = friendly_name(device).unwrap_or_else(|| id.clone());
    let is_output = flow == eRender;
    trace.push(format!("── {name} ({}) · {adapter}", if is_output { "render" } else { "capture" }));
    let control = control_of(enumerator, &connector, trace);

    let endpoint = Endpoint {
        name,
        is_output,
        is_active: unsafe { device.GetState() }? == DEVICE_STATE_ACTIVE,
        is_stereo: kind.contains("BTHENUM") && !kind.contains("BTHHFENUM"),
        can_connect: control.is_some(),
    };
    Ok(Some(Found { endpoint, id, control }))
}

/// Goes from the endpoint to the Bluetooth filter at the other end of its connector, opens that filter as a device,
/// and asks the device for IKsControl. The short way, IPart::Activate(IKsControl), fails with E_NOINTERFACE on
/// Windows 11.
fn control_of(enumerator: &IMMDeviceEnumerator, connector: &IConnector, trace: &mut Vec<String>) -> Option<IKsControl> {
    let mut step = |name: &str, code: String| trace.push(format!("   {name}: {code}"));

    let other = unsafe { connector.GetConnectedTo() };
    step("GetConnectedTo", hex(&other));
    let part = other.ok()?.cast::<IPart>();
    step("IPart", hex(&part));
    let topology = unsafe { part.ok()?.GetTopologyObject() };
    step("GetTopologyObject", hex(&topology));
    let filter = take_string(unsafe { topology.ok()?.GetDeviceId() });
    step("Filter", format!("{} {}", hex(&filter), filter.as_deref().unwrap_or_default()));
    let device = unsafe { enumerator.GetDevice(&HSTRING::from(filter.ok()?)) };
    step("GetDevice(filter)", hex(&device));
    let control = unsafe { device.ok()?.Activate::<IKsControl>(CLSCTX_ALL, None) };
    step("IMMDevice.Activate(IKsControl)", hex(&control));
    control.ok()
}

fn friendly_name(device: &IMMDevice) -> Option<String> {
    const FRIENDLY_NAME: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    let value = unsafe { device.OpenPropertyStore(STGM_READ).ok()?.GetValue(&FRIENDLY_NAME).ok()? };
    Some(value.to_string()).filter(|name| !name.is_empty())
}

fn take_string(text: Result<PWSTR>) -> Result<String> {
    let text = text?;
    unsafe {
        let copy = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.as_ptr().cast()));
        Ok(copy)
    }
}

fn hex<T>(result: &Result<T>) -> String {
    let code = result.as_ref().map_or_else(|error| error.code(), |_| HRESULT(0));
    format!("0x{:08X}", code.0)
}

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Undocumented, but in place since Windows 7: the interface the Sound settings use to change the default device and to
/// disable one.
/// Written out by hand because `#[interface]` only works with windows-core as a direct dependency.
#[repr(transparent)]
#[derive(Clone)]
struct IPolicyConfig(IUnknown);

unsafe impl Interface for IPolicyConfig {
    type Vtable = PolicyConfigMethods;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}

/// The order is the binary interface. Methods the app does not call are only placeholders of the right size.
#[repr(C)]
#[allow(non_snake_case)]
struct PolicyConfigMethods {
    base: IUnknown_Vtbl,
    GetMixFormat: usize,
    GetDeviceFormat: usize,
    ResetDeviceFormat: usize,
    SetDeviceFormat: usize,
    GetProcessingPeriod: usize,
    SetProcessingPeriod: usize,
    GetShareMode: usize,
    SetShareMode: usize,
    GetPropertyValue: usize,
    SetPropertyValue: usize,
    SetDefaultEndpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    SetEndpointVisibility: unsafe extern "system" fn(*mut c_void, PCWSTR, BOOL) -> HRESULT,
}

impl IPolicyConfig {
    fn set_default_endpoint(&self, id: &HSTRING, role: ERole) -> Result<()> {
        unsafe { (self.vtable().SetDefaultEndpoint)(self.as_raw(), PCWSTR(id.as_ptr()), role) }.ok()
    }

    fn set_endpoint_visibility(&self, id: &HSTRING, visible: bool) -> Result<()> {
        unsafe { (self.vtable().SetEndpointVisibility)(self.as_raw(), PCWSTR(id.as_ptr()), visible.into()) }.ok()
    }
}
