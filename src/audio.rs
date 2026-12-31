//! Asks the Bluetooth audio driver to connect or disconnect, like the
//! buttons in Windows settings. Much faster than switching services.

/// Is this audio endpoint part of the headset `name`?
///
/// Endpoint names look like "Headphones (My Buds Stereo)". `others` are the
/// other paired devices, so that "Buds" never matches the endpoint of "Buds 2".
fn belongs_to(endpoint: &str, name: &str, others: &[String]) -> bool {
    let endpoint = endpoint.to_lowercase();
    let name = name.to_lowercase();
    let longer_match = others
        .iter()
        .map(|other| other.to_lowercase())
        .any(|other| other != name && other.contains(&name) && endpoint.contains(&other));
    endpoint.contains(&name) && !longer_match
}

#[cfg(windows)]
pub use driver::{request, Action};

#[cfg(windows)]
mod driver {
    use std::{ffi::c_void, mem, ptr};
    use windows::core::{Interface, GUID};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::Media::KernelStreaming::*;
    use windows::Win32::System::Com::*;

    const KSPROPSETID_BT_AUDIO: GUID = GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d);
    const KSPROPERTY_TYPE_GET: u32 = 1;

    #[derive(Clone, Copy, Debug)]
    pub enum Action {
        Connect = 0,
        Disconnect = 1,
    }

    /// Releases COM when the function that started it returns.
    struct ComSession(bool);

    impl ComSession {
        fn start() -> Self {
            ComSession(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for ComSession {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Returns how many audio endpoints of the headset accepted the request.
    pub fn request(name: &str, others: &[String], action: Action) -> windows::core::Result<u32> {
        let _com = ComSession::start(); // declared first, so it is dropped last
        let all: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let list = unsafe { all.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))? };
        let mut accepted = 0;
        for i in 0..unsafe { list.GetCount()? } {
            let endpoint = unsafe { list.Item(i)? };
            let result = friendly_name(&endpoint).and_then(|friendly| {
                if !super::belongs_to(&friendly, name, others) {
                    return Ok(false);
                }
                send(&all, &endpoint, action).map(|()| true)
            });
            match result {
                Ok(true) => accepted += 1,
                Ok(false) => {}
                Err(e) => log!("audio endpoint {i}: {e}"),
            }
        }
        Ok(accepted)
    }

    fn friendly_name(endpoint: &IMMDevice) -> windows::core::Result<String> {
        unsafe {
            let store = endpoint.OpenPropertyStore(STGM_READ)?;
            Ok(store.GetValue(&PKEY_Device_FriendlyName)?.to_string())
        }
    }

    /// Follows the endpoint to its driver filter and sends the one-shot request.
    fn send(all: &IMMDeviceEnumerator, endpoint: &IMMDevice, action: Action) -> windows::core::Result<()> {
        unsafe {
            let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
            let part: IPart = topology.GetConnector(0)?.GetConnectedTo()?.cast()?;
            let id = part.GetTopologyObject()?.GetDeviceId()?;
            let device = all.GetDevice(id);
            CoTaskMemFree(Some(id.0 as *const c_void));
            let control: IKsControl = device?.Activate(CLSCTX_ALL, None)?;

            let mut property: KSIDENTIFIER = mem::zeroed();
            property.Anonymous.Anonymous.Set = KSPROPSETID_BT_AUDIO;
            property.Anonymous.Anonymous.Id = action as u32;
            property.Anonymous.Anonymous.Flags = KSPROPERTY_TYPE_GET;
            let mut returned = 0;
            control.KsProperty(
                &property,
                mem::size_of::<KSIDENTIFIER>() as u32,
                ptr::null_mut(),
                0,
                &mut returned,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::belongs_to;

    #[test]
    fn matches_only_its_own_endpoints() {
        let paired = vec!["Buds".to_string(), "Buds 2".to_string()];
        assert!(belongs_to("Headphones (Buds Stereo)", "buds", &paired));
        assert!(!belongs_to("Headphones (Buds 2 Stereo)", "Buds", &paired));
        assert!(belongs_to("Headphones (Buds 2 Stereo)", "Buds 2", &paired));
    }
}
