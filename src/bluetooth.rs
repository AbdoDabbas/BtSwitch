//! Connecting and disconnecting the headset in Windows.
//!
//! Only one operation runs at a time (`OPERATION`). The slow way of
//! disconnecting switches audio services off, which Windows remembers, so
//! every path here makes sure they can be switched on again.
use crate::audio::{self, Action};
use crate::i18n::{Message, Text};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};
use std::{mem, ptr, thread};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::Bluetooth::*;
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_FOUND, ERROR_SERVICE_DOES_NOT_EXIST};

const AUDIO_SERVICES: [u128; 2] = [
    0x0000110b_0000_1000_8000_00805f9b34fb, // A2DP (stereo)
    0x0000111e_0000_1000_8000_00805f9b34fb, // Hands-Free (microphone)
];

static OPERATION: Mutex<()> = Mutex::new(());
/// Headset whose services this run switched off and has not switched on again.
static SWITCHED_OFF: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn is_busy() -> bool {
    matches!(OPERATION.try_lock(), Err(TryLockError::WouldBlock))
}

// ---------- paired devices ----------

fn name_of(device: &BLUETOOTH_DEVICE_INFO) -> String {
    let length = device
        .szName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(device.szName.len());
    String::from_utf16_lossy(&device.szName[..length])
}

fn paired_devices() -> Vec<BLUETOOTH_DEVICE_INFO> {
    let mut found = Vec::new();
    unsafe {
        let mut search: BLUETOOTH_DEVICE_SEARCH_PARAMS = mem::zeroed();
        search.dwSize = mem::size_of_val(&search) as u32;
        search.fReturnAuthenticated = 1;
        search.fReturnRemembered = 1;
        search.fReturnConnected = 1;
        let mut device: BLUETOOTH_DEVICE_INFO = mem::zeroed();
        device.dwSize = mem::size_of_val(&device) as u32;
        let handle = BluetoothFindFirstDevice(&search, &mut device);
        if handle.is_null() {
            return found;
        }
        loop {
            found.push(device);
            if BluetoothFindNextDevice(handle, &mut device) == 0 {
                break;
            }
        }
        BluetoothFindDeviceClose(handle);
    }
    found
}

/// Paired audio devices (major device class 4 = audio/video).
pub fn audio_names() -> Vec<String> {
    paired_devices()
        .iter()
        .filter(|d| (d.ulClassofDevice >> 8) & 0x1f == 4)
        .map(name_of)
        .collect()
}

fn find(name: &str) -> Result<BLUETOOTH_DEVICE_INFO, Message> {
    let all = paired_devices();
    all.iter()
        .find(|d| name_of(d).eq_ignore_ascii_case(name))
        .copied()
        .ok_or_else(|| {
            log!("paired devices: {:?}", all.iter().map(name_of).collect::<Vec<_>>());
            Message::new(Text::NotPaired).with(name)
        })
}

fn is_connected(name: &str) -> bool {
    find(name).is_ok_and(|d| d.fConnected != 0)
}

fn wait_until_connected_is(name: &str, expected: bool, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if is_connected(name) == expected {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

// ---------- radio ----------

/// Turns the Bluetooth radio on if it is off.
pub fn ensure_on() -> Result<(), Message> {
    match turn_radio_on() {
        Ok(true) => Ok(()),
        other => {
            log!("could not turn radio on: {other:?}");
            Err(Text::RadioOff.into())
        }
    }
}

/// `Ok(false)` means Windows refused to switch the radio on.
fn turn_radio_on() -> windows::core::Result<bool> {
    for radio in Radio::GetRadiosAsync()?.get()? {
        if radio.Kind()? != RadioKind::Bluetooth || radio.State()? == RadioState::On {
            continue;
        }
        log!("radio is off, turning on");
        Radio::RequestAccessAsync()?.get()?;
        radio.SetStateAsync(RadioState::On)?.get()?;
        if radio.State()? != RadioState::On {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(500)); // connecting retries if Windows is not ready yet
    }
    Ok(true)
}

// ---------- services and driver ----------

/// Switches the audio services of the headset on or off (about 3 s each).
///
/// Switching on succeeds if at least one service works. Switching off must
/// succeed for all of them, otherwise the headset would be half connected.
fn set_services(device: &BLUETOOTH_DEVICE_INFO, enable: bool) -> Result<(), Message> {
    let mut succeeded = 0;
    let mut error = None;
    for id in AUDIO_SERVICES {
        let service = GUID::from_u128(id);
        let start = Instant::now();
        let code = unsafe { BluetoothSetServiceState(ptr::null_mut(), device, &service, u32::from(enable)) };
        log!(
            "service {:04x} enable={enable} result={code} {} ms",
            (id >> 96) as u32,
            start.elapsed().as_millis()
        );
        match code {
            0 | ERROR_INVALID_PARAMETER => succeeded += 1, // 87: already in that state
            ERROR_NOT_FOUND if !enable => succeeded += 1,  // already off
            ERROR_SERVICE_DOES_NOT_EXIST => {}             // headset without this service
            other => error = Some(other),
        }
    }
    if !enable && succeeded > 0 {
        *lock(&SWITCHED_OFF) = Some(name_of(device)); // even if only one of them went off
    }
    let ok = if enable { succeeded > 0 } else { error.is_none() };
    if !ok {
        let code = error.unwrap_or(ERROR_SERVICE_DOES_NOT_EXIST);
        return Err(Message::new(Text::BluetoothError).with(code));
    }
    if enable {
        *lock(&SWITCHED_OFF) = None;
    }
    Ok(())
}

/// Asks the audio driver. False if it has no endpoint for this headset.
fn ask_driver(name: &str, action: Action) -> bool {
    let others: Vec<String> = paired_devices().iter().map(name_of).collect();
    let start = Instant::now();
    let result = audio::request(name, &others, action);
    log!(
        "driver {action:?}: {result:?} endpoints, {} ms",
        start.elapsed().as_millis()
    );
    result.is_ok_and(|accepted| accepted > 0)
}

// ---------- public operations ----------

pub fn disconnect(name: &str) -> Result<(), Message> {
    let _only_one = lock(&OPERATION);
    let start = Instant::now();
    let device = find(name)?;
    log!("disconnect '{name}', connected={}", device.fConnected != 0);

    // Fast: drop the audio link and leave the services alone.
    if device.fConnected != 0
        && ask_driver(name, Action::Disconnect)
        && wait_until_connected_is(name, false, Duration::from_secs(4))
    {
        log!("disconnected (driver) in {} ms", start.elapsed().as_millis());
        return Ok(());
    }

    // Slow: switch the services off.
    let result = set_services(&device, false);
    if result.is_err() {
        let _ = set_services(&device, true); // undo, do not leave it half off
    }
    log!("disconnect done: {result:?} in {} ms", start.elapsed().as_millis());
    result
}

/// Succeeds only when Windows really reports the headset as connected.
pub fn connect(name: &str) -> Result<(), Message> {
    ensure_on()?;
    let _only_one = lock(&OPERATION);
    let start = Instant::now();
    let device = find(name)?;
    log!("connect '{name}', connected={}", device.fConnected != 0);
    match try_to_connect(name, &device) {
        Some(way) => {
            log!("connected ({way}) in {} ms", start.elapsed().as_millis());
            Ok(())
        }
        None => {
            log!("connect failed after {} ms", start.elapsed().as_millis());
            Err(Text::ConnectFailed.into())
        }
    }
}

/// Tries the cheapest way first. Returns the way that worked.
fn try_to_connect(name: &str, device: &BLUETOOTH_DEVICE_INFO) -> Option<&'static str> {
    let connected_within = |seconds| wait_until_connected_is(name, true, Duration::from_secs(seconds));

    // 1. The driver alone: works while the services are still on.
    if ask_driver(name, Action::Connect) && connected_within(5) {
        return Some("driver");
    }
    // 2. The services were switched off by a slow disconnect.
    let _ = set_services(device, true);
    if connected_within(3) {
        return Some("enable");
    }
    // 3. Reinstall the services, then retry. Always ends with "switch on".
    let _ = set_services(device, false);
    thread::sleep(Duration::from_secs(1));
    for _attempt in 0..3 {
        if set_services(device, true).is_ok() && connected_within(5) {
            return Some("reinstall");
        }
        if ask_driver(name, Action::Connect) && connected_within(5) {
            return Some("retry");
        }
    }
    None
}

/// Switches the services back on, for a headset that Windows no longer uses.
pub fn repair(name: &str) -> Result<(), Message> {
    ensure_on()?;
    let _only_one = lock(&OPERATION);
    log!("repair '{name}'");
    set_services(&find(name)?, true)
}

/// Called on exit, so closing the program never leaves the headset switched off.
pub fn restore_on_exit() {
    let _only_one = lock(&OPERATION);
    let switched_off = lock(&SWITCHED_OFF).clone();
    let Some(name) = switched_off else { return };
    if let Err(e) = find(&name).and_then(|device| set_services(&device, true)) {
        log!("could not restore '{name}' on exit: {}", e.english());
    }
}
