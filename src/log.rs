//! Appends to BtSwitch.log next to the program. Never logs the secret.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LOCK: Mutex<()> = Mutex::new(());

/// Next to the program, or in %LOCALAPPDATA%\\BtSwitch if that folder is read-only.
pub fn path() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let beside = std::env::current_exe()
            .map(|p| p.with_file_name("BtSwitch.log"))
            .unwrap_or_else(|_| "BtSwitch.log".into());
        if OpenOptions::new().create(true).append(true).open(&beside).is_ok() {
            return beside;
        }
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("BtSwitch");
        let _ = fs::create_dir_all(&folder);
        folder.join("BtSwitch.log")
    })
    .clone()
}

fn now() -> String {
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn write(text: &str) {
    let _guard = LOCK.lock();
    let path = path();
    if fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} {}\r", now(), text.replace('\n', " | "));
    }
}
