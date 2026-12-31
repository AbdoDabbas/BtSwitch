//! Small helpers around the Windows API.
use crate::i18n;
use std::ptr;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Rust text to the zero terminated UTF-16 that Windows expects.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Copies text into a fixed size Windows field, cutting it if needed.
pub fn copy_to(target: &mut [u16], text: &str) {
    let room = target.len() - 1;
    for (slot, unit) in target.iter_mut().zip(text.encode_utf16().take(room).chain([0])) {
        *slot = unit;
    }
}

pub fn message_box(owner: HWND, text: &str) {
    let direction = if i18n::language().is_right_to_left() {
        MB_RTLREADING | MB_RIGHT
    } else {
        0
    };
    unsafe {
        MessageBoxW(owner, wide(text).as_ptr(), wide("BtSwitch").as_ptr(), MB_OK | direction);
    }
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(ptr::null()) }
}

/// Registers a window class. Registering the same one again is harmless.
pub fn register_class(name: &str, procedure: WNDPROC, background: usize) {
    let name = wide(name);
    unsafe {
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = procedure;
        class.hInstance = instance();
        class.lpszClassName = name.as_ptr();
        class.hbrBackground = background as _;
        class.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        class.hIcon = LoadIconW(instance(), 1 as _);
        RegisterClassW(&class);
    }
}

/// True if no other copy is running. The claim lasts until the process ends.
pub fn claim_single_instance() -> bool {
    unsafe {
        let handle = CreateMutexW(ptr::null(), 0, wide("Local\\BtSwitch").as_ptr());
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        if taken && !handle.is_null() {
            CloseHandle(handle);
        }
        !taken
    }
}
