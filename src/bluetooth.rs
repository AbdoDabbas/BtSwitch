use crate::{audio, log};
use std::time::{Duration, Instant};
use std::{mem, ptr, thread};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::Bluetooth::*;

const AUDIO_SERVICES: [u128; 2] = [
    0x0000110b_0000_1000_8000_00805f9b34fb, // A2DP (stereo)
    0x0000111e_0000_1000_8000_00805f9b34fb, // Hands-Free (mic)
];

fn name_of(d: &BLUETOOTH_DEVICE_INFO) -> String {
    let len = d.szName.iter().position(|&c| c == 0).unwrap_or(d.szName.len());
    String::from_utf16_lossy(&d.szName[..len])
}

fn devices() -> Vec<BLUETOOTH_DEVICE_INFO> {
    let mut found = Vec::new();
    unsafe {
        let mut p: BLUETOOTH_DEVICE_SEARCH_PARAMS = mem::zeroed();
        p.dwSize = mem::size_of_val(&p) as u32;
        p.fReturnAuthenticated = 1;
        p.fReturnRemembered = 1;
        p.fReturnConnected = 1;
        let mut d: BLUETOOTH_DEVICE_INFO = mem::zeroed();
        d.dwSize = mem::size_of_val(&d) as u32;
        let find = BluetoothFindFirstDevice(&p, &mut d);
        if !find.is_null() {
            loop {
                found.push(d);
                if BluetoothFindNextDevice(find, &mut d) == 0 {
                    break;
                }
            }
            BluetoothFindDeviceClose(find);
        }
    }
    found
}

/// Paired audio devices (major device class 4 = audio/video).
pub fn audio_names() -> Vec<String> {
    devices().iter().filter(|d| (d.ulClassofDevice >> 8) & 0x1f == 4).map(name_of).collect()
}

/// Turns the Bluetooth radio on if it is off.
pub fn ensure_on() -> Result<(), String> {
    let turn_on = || -> windows::core::Result<bool> {
        let mut changed = false;
        let mut found = false;
        for radio in Radio::GetRadiosAsync()?.get()? {
            if radio.Kind()? != RadioKind::Bluetooth {
                continue;
            }
            found = true;
            if radio.State()? != RadioState::On {
                log::write(&format!("radio is off (state {}), turning on", radio.State()?.0));
                let access = Radio::RequestAccessAsync()?.get()?;
                let set = radio.SetStateAsync(RadioState::On)?.get()?;
                log::write(&format!("radio access {} set {} state {}", access.0, set.0, radio.State()?.0));
                if radio.State()? != RadioState::On {
                    return Ok(false);
                }
                changed = true;
            }
        }
        if !found {
            log::write("no Bluetooth radio reported by Windows");
        }
        if changed {
            thread::sleep(Duration::from_millis(500)); // connect() retries if the stack is not ready
        }
        Ok(true)
    };
    match turn_on() {
        Ok(true) => Ok(()),
        other => {
            log::write(&format!("could not turn radio on: {other:?}"));
            Err("البلوتوث مطفأ ولم أستطع تشغيله، شغله يدويا".into())
        }
    }
}

fn find(name: &str) -> Result<BLUETOOTH_DEVICE_INFO, String> {
    let all = devices();
    let found = all.iter().find(|d| name_of(d).eq_ignore_ascii_case(name)).copied();
    found.ok_or_else(|| {
        log::write(&format!("paired devices: {:?}", all.iter().map(name_of).collect::<Vec<_>>()));
        format!("'{name}' is not paired on this PC")
    })
}

fn is_connected(name: &str) -> bool {
    find(name).is_ok_and(|d| d.fConnected != 0)
}

fn set_services(device: &BLUETOOTH_DEVICE_INFO, enable: bool) -> Result<(), String> {
    let mut any_ok = false;
    let mut last = 0;
    for id in AUDIO_SERVICES {
        let service = GUID::from_u128(id);
        let start = Instant::now();
        let result = unsafe {
            BluetoothSetServiceState(ptr::null_mut(), device, &service, u32::from(enable))
        };
        log::write(&format!("service {:04x} enable={enable} result={result} {} ms",
            (id >> 96) as u32, start.elapsed().as_millis()));
        // 87 on disable = already disabled
        if result == 0 || (!enable && result == 87) {
            any_ok = true;
        } else {
            last = result;
        }
    }
    if any_ok { Ok(()) } else { Err(format!("Bluetooth error {last}")) }
}

fn wait_state(name: &str, connected: bool, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if is_connected(name) == connected {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

/// Asks the audio driver; false if it has no endpoint for this device.
fn ask_driver(name: &str, action: u32) -> bool {
    let what = if action == audio::RECONNECT { "reconnect" } else { "disconnect" };
    let start = Instant::now();
    let result = audio::request(name, action);
    log::write(&format!("driver {what}: {result:?} endpoints, {} ms", start.elapsed().as_millis()));
    result.is_ok_and(|n| n > 0)
}

pub fn disconnect(name: &str) -> Result<(), String> {
    let start = Instant::now();
    let device = find(name)?;
    log::write(&format!("disconnect '{name}', connected={}", device.fConnected != 0));
    // fast way: drop the audio link and leave the services installed
    if device.fConnected != 0
        && ask_driver(name, audio::DISCONNECT)
        && wait_state(name, false, Duration::from_secs(4))
    {
        log::write(&format!("disconnected (driver) in {} ms", start.elapsed().as_millis()));
        return Ok(());
    }
    // slow way, about 3 s per service
    let result = set_services(&device, false);
    log::write(&format!("disconnect done: {result:?}, connected={}, {} ms",
        is_connected(name), start.elapsed().as_millis()));
    result
}

/// Succeeds only when Windows really reports the headphones as connected.
pub fn connect(name: &str) -> Result<(), String> {
    let start = Instant::now();
    ensure_on()?;
    let device = find(name)?;
    log::write(&format!("connect '{name}', connected={}", device.fConnected != 0));
    let done = |way: &str| {
        log::write(&format!("connected ({way}) in {} ms", start.elapsed().as_millis()));
        Ok(())
    };

    // fast way: works while the audio services are still installed
    if ask_driver(name, audio::RECONNECT) && wait_state(name, true, Duration::from_secs(5)) {
        return done("driver");
    }
    // the services were switched off by the slow disconnect
    let _ = set_services(&device, true);
    if wait_state(name, true, Duration::from_secs(3)) {
        return done("enable");
    }
    // slow way: reinstall, then retry
    let _ = set_services(&device, false);
    thread::sleep(Duration::from_secs(1));
    let mut enabled = set_services(&device, true);
    for _ in 0..3 {
        if wait_state(name, true, Duration::from_secs(5)) {
            return done("reinstall");
        }
        if enabled.is_err() {
            enabled = set_services(&device, true);
        }
        ask_driver(name, audio::RECONNECT);
    }
    if wait_state(name, true, Duration::from_secs(5)) {
        return done("last wait");
    }
    log::write(&format!("connect failed after {} ms, services: {enabled:?}", start.elapsed().as_millis()));
    Err("السماعة لم تتصل، تأكد أنها شغالة وقريبة ثم أعد المحاولة".into())
}
