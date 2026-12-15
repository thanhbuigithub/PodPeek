//! Connects and disconnects a paired Bluetooth headset and makes it the default speaker, the way the
//! "Connect" button in Windows Settings does. Every function blocks: do not call them on the UI thread.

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
    let _ = device_name;
    todo!()
}

pub fn disconnect(device_name: &str) -> usize {
    let _ = device_name;
    todo!()
}

/// Makes the headset the default speaker. Returns false while its endpoint is not ready.
pub fn set_default_output(device_name: &str) -> bool {
    let _ = device_name;
    todo!()
}

/// Lists the Bluetooth audio endpoints, connected or not. `trace` receives each step taken to get control of them.
pub fn endpoints(trace: &mut Vec<String>) -> Vec<Endpoint> {
    let _ = trace;
    todo!()
}
