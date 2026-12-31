//! `log!(...)` appends a line to BtSwitch.log. Never log the secret.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const MAX_BYTES: u64 = 1_000_000;

macro_rules! log {
    ($($arg:tt)*) => {
        $crate::log::write(&format!($($arg)*))
    };
}

/// Next to the program, or in %LOCALAPPDATA%\BtSwitch if that folder is read-only.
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

fn timestamp() -> String {
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

pub fn write(text: &str) {
    static ONE_WRITER: Mutex<()> = Mutex::new(());
    let _guard = ONE_WRITER.lock();
    let path = path();
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        // One line per entry, even if the text came with line breaks.
        let _ = writeln!(file, "{} {}\r", timestamp(), text.replace(['\r', '\n'], " | "));
    }
}
