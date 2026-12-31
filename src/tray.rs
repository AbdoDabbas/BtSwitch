//! The icon next to the clock: menu, popups, hotkey.
use crate::app::{app, system_error, TITLE};
use crate::i18n::{self, Message, Text};
use crate::{bluetooth, settings, switching, win};
use std::sync::OnceLock;
use std::{mem, ptr};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const CLASS: &str = "BtSwitchWindow";

// menu item numbers
const BRING: usize = 2;
const EXIT: usize = 3;
const CHECK: usize = 4;
const OPEN_WINDOW: usize = 5;
const OPEN_LOG: usize = 6;
const REPAIR: usize = 7;
const FIRST_DEVICE: usize = 100;

/// Creates the hidden window that receives the icon's clicks, then the icon.
pub fn create() -> Result<(), Message> {
    win::register_class(CLASS, Some(window_proc), 0);
    let class = win::wide(CLASS);
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            win::instance(),
            ptr::null(),
        )
    };
    if window.is_null() {
        return Err(system_error("Could not create window"));
    }
    app().set_window(window);
    add_icon();
    Ok(())
}

pub fn register_hotkey() {
    let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    if unsafe { RegisterHotKey(app().window(), 1, modifiers, u32::from(b'H')) } == 0 {
        app().notify(Text::HotkeyTaken);
    }
}

fn icon_data(flags: u32) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = app().window();
    data.uID = 1;
    data.uFlags = flags;
    data
}

fn add_icon() {
    let mut data = icon_data(NIF_ICON | NIF_MESSAGE | NIF_TIP);
    data.uCallbackMessage = TRAY_MESSAGE;
    unsafe {
        data.hIcon = LoadImageW(
            win::instance(),
            1 as _,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        ) as _;
        win::copy_to(&mut data.szTip, &format!("{TITLE}\n{}", app().status()));
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

pub fn set_tooltip(text: &str) {
    let mut data = icon_data(NIF_TIP);
    win::copy_to(&mut data.szTip, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn popup(text: &str) {
    let mut data = icon_data(NIF_INFO);
    win::copy_to(&mut data.szInfoTitle, "BtSwitch");
    win::copy_to(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

unsafe fn item(menu: HMENU, id: usize, text: &str, flags: u32) {
    AppendMenuW(menu, MF_STRING | flags, id, win::wide(text).as_ptr());
}

unsafe fn separator(menu: HMENU) {
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
}

/// Submenu with the paired audio devices, the chosen one is ticked.
unsafe fn add_device_submenu(menu: HMENU, names: &[String], chosen: &str) {
    let submenu = CreatePopupMenu();
    for (i, name) in names.iter().enumerate() {
        let tick = if name.eq_ignore_ascii_case(chosen) {
            MF_CHECKED
        } else {
            0
        };
        item(submenu, FIRST_DEVICE + i, name, tick);
    }
    AppendMenuW(
        menu,
        MF_POPUP,
        submenu as usize,
        win::wide(Text::ChooseHeadset.get()).as_ptr(),
    );
}

unsafe fn show_menu(window: HWND) {
    let config = app().config();
    let names = if config.is_home() {
        bluetooth::audio_names()
    } else {
        Vec::new()
    };

    let menu = CreatePopupMenu();
    item(menu, 0, TITLE, MF_GRAYED);
    item(menu, 0, &app().status(), MF_GRAYED);
    item(menu, CHECK, Text::CheckConnection.get(), 0);
    separator(menu);
    item(menu, BRING, Text::BringHere.get(), 0);
    if config.is_home() {
        add_device_submenu(menu, &names, &config.device);
    }
    item(menu, REPAIR, Text::RepairHeadset.get(), 0);
    separator(menu);
    item(menu, OPEN_WINDOW, Text::OpenWindow.get(), 0);
    item(menu, OPEN_LOG, Text::OpenLog.get(), 0);
    item(menu, EXIT, Text::Exit.get(), 0);

    let mut point = POINT { x: 0, y: 0 };
    GetCursorPos(&mut point);
    SetForegroundWindow(window);
    let direction = if i18n::language().is_right_to_left() {
        TPM_LAYOUTRTL
    } else {
        0
    };
    let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | direction;
    let chosen = TrackPopupMenu(menu, flags, point.x, point.y, 0, window, ptr::null()) as usize;
    DestroyMenu(menu);

    match chosen {
        BRING => switching::bring_headset_here(),
        CHECK => app().check_connection(true),
        REPAIR => switching::repair_headset(),
        OPEN_WINDOW => settings::open(),
        OPEN_LOG => app().open_log(),
        EXIT => app().quit(),
        id if id >= FIRST_DEVICE => {
            if let Some(name) = names.get(id - FIRST_DEVICE) {
                app().remember_device(name);
            }
        }
        _ => {}
    }
}

/// Windows Explorer sends this after it restarts and has lost all tray icons.
fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(win::wide("TaskbarCreated").as_ptr()) })
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Windows sends messages during CreateWindowExW, before the handle is stored.
    if app().window() != window {
        return DefWindowProcW(window, message, w, l);
    }
    match message {
        TRAY_MESSAGE => match l as u32 {
            WM_RBUTTONUP => show_menu(window),
            WM_LBUTTONUP => settings::open(),
            _ => {}
        },
        WM_HOTKEY => switching::bring_headset_here(),
        WM_DESTROY => {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(0));
            PostQuitMessage(0);
        }
        other if other == taskbar_created() => add_icon(),
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}
