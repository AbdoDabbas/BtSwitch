//! Asks the Bluetooth audio driver to connect or disconnect, like the buttons in Windows.
use std::{ffi::c_void, mem};
use windows::core::{Interface, GUID};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::*;

const KSPROPSETID_BT_AUDIO: GUID = GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d);
pub const RECONNECT: u32 = 0;
pub const DISCONNECT: u32 = 1;
const TYPE_GET: u32 = 1;

/// Returns how many audio endpoints of the device accepted the request.
pub fn request(name: &str, action: u32) -> windows::core::Result<u32> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = all.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        let wanted = name.to_lowercase();
        let mut accepted = 0;
        for i in 0..list.GetCount()? {
            let endpoint = list.Item(i)?;
            let attempt = || -> windows::core::Result<bool> {
                let store = endpoint.OpenPropertyStore(STGM_READ)?;
                let friendly = store.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                if !friendly.to_lowercase().contains(&wanted) {
                    return Ok(false);
                }
                let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
                let part: IPart = topology.GetConnector(0)?.GetConnectedTo()?.cast()?;
                let id = part.GetTopologyObject()?.GetDeviceId()?;
                let device = all.GetDevice(id);
                CoTaskMemFree(Some(id.0 as *const c_void));
                let control: IKsControl = device?.Activate(CLSCTX_ALL, None)?;
                let mut property: KSIDENTIFIER = mem::zeroed();
                property.Anonymous.Anonymous.Set = KSPROPSETID_BT_AUDIO;
                property.Anonymous.Anonymous.Id = action;
                property.Anonymous.Anonymous.Flags = TYPE_GET;
                let mut returned = 0;
                control.KsProperty(&property, mem::size_of::<KSIDENTIFIER>() as u32,
                    std::ptr::null_mut(), 0, &mut returned)?;
                Ok(true)
            };
            match attempt() {
                Ok(true) => accepted += 1,
                Ok(false) => {}
                Err(e) => crate::log::write(&format!("audio endpoint {i}: {e}")),
            }
        }
        Ok(accepted)
    }
}
