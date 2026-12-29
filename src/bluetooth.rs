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
            thread::sleep(Duration::from_secs(3)); // let the stack start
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

pub fn disconnect(name: &str) -> Result<(), String> {
    log::write(&format!("disconnect '{name}', connected={}", is_connected(name)));
    let result = set_services(&find(name)?, false);
    log::write(&format!("disconnect done: {result:?}, connected={}", is_connected(name)));
    result
}

fn wait_connected(name: &str, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if is_connected(name) {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

/// Succeeds only when Windows really reports the headphones as connected.
pub fn connect(name: &str) -> Result<(), String> {
    ensure_on()?;
    let device = find(name)?;
    log::write(&format!("connect '{name}', connected={}", device.fConnected != 0));
    let _ = set_services(&device, false);
    thread::sleep(Duration::from_secs(1));
    let mut enabled = set_services(&device, true);
    for attempt in 1..=3 {
        if wait_connected(name, Duration::from_secs(5)) {
            log::write(&format!("connected (attempt {attempt})"));
            return Ok(());
        }
        if enabled.is_err() {
            enabled = set_services(&device, true);
        }
        match audio::reconnect(name) {
            Ok(n) => log::write(&format!("attempt {attempt}: driver reconnect sent to {n} endpoints")),
            Err(e) => log::write(&format!("attempt {attempt}: driver reconnect failed: {e}")),
        }
    }
    if wait_connected(name, Duration::from_secs(5)) {
        log::write("connected (last wait)");
        return Ok(());
    }
    log::write(&format!("connect failed, services: {enabled:?}"));
    Err("السماعة لم تتصل، تأكد أنها شغالة وقريبة ثم أعد المحاولة".into())
}
