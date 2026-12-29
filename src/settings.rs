//! The main window: actions, live status and settings.
use std::cell::RefCell;
use std::net::UdpSocket;
use std::{mem, ptr};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Values {
    pub server: String,
    pub port: String,
    pub secret: String,
    pub device: String,
}

#[derive(Clone, Copy)]
pub struct Actions {
    pub save: fn(Values) -> Result<(), String>,
    pub take: fn(),
    pub check: fn(),
    pub open_log: fn(),
    /// (connection status, last message)
    pub status: fn() -> (String, String),
}

const SAVE: usize = 1; // IDOK, so Enter works
const CANCEL: usize = 2; // IDCANCEL, so Esc works
const TAKE: usize = 3;
const CHECK: usize = 4;
const LOG: usize = 5;

#[derive(Clone, Copy)]
struct Window {
    handle: HWND,
    fields: [HWND; 4],
    status: [HWND; 2],
    actions: Actions,
}

thread_local!(static OPEN: RefCell<Option<Window>> = const { RefCell::new(None) });

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn current() -> Option<Window> {
    OPEN.with(|w| *w.borrow())
}

/// Lets Tab, Enter and Esc work. Call from the message loop.
pub fn handle_keys(message: &MSG) -> bool {
    current().is_some_and(|w| unsafe { IsDialogMessageW(w.handle, message) != 0 })
}

unsafe fn text_of(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    let n = GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..n.max(0) as usize]).trim().to_string()
}

fn own_address() -> String {
    // connect() on UDP sends nothing, it only picks the outgoing interface
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("10.255.255.255:9").and(s.local_addr()))
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "؟".into())
}

unsafe fn refresh(w: &Window) {
    let (connection, message) = (w.actions.status)();
    for (control, text) in w.status.iter().zip([connection, message]) {
        if text_of(*control) != text.trim() {
            SetWindowTextW(*control, wide(&text).as_ptr());
        }
    }
}

pub unsafe fn open(title: &str, values: Values, devices: Vec<String>, actions: Actions) {
    if let Some(w) = current() {
        SetForegroundWindow(w.handle);
        return;
    }
    let instance = GetModuleHandleW(ptr::null());
    let class = wide("BtSwitchSettings");
    let mut wc: WNDCLASSW = mem::zeroed();
    wc.lpfnWndProc = Some(window_proc);
    wc.hInstance = instance;
    wc.lpszClassName = class.as_ptr();
    wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
    wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
    wc.hIcon = LoadIconW(instance, 1 as _);
    RegisterClassW(&wc); // fails harmlessly the second time

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut area = RECT { left: 0, top: 0, right: 380, bottom: 500 };
    AdjustWindowRect(&mut area, style, 0);
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let handle = CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), style,
        (GetSystemMetrics(SM_CXSCREEN) - width) / 2, (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
        width, height, ptr::null_mut(), ptr::null_mut(), instance, ptr::null());
    if handle.is_null() {
        return;
    }

    let font = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    let child = |kind: &str, text: &str, style: u32, extra: u32, y: i32, x: i32, w: i32, h: i32, id: usize| {
        let c = CreateWindowExW(extra, wide(kind).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style,
            x, y, w, h, handle, id as HMENU, instance, ptr::null());
        SendMessageW(c, WM_SETFONT, font as WPARAM, 1);
        c
    };
    let label = |text: &str, y: i32| {
        child("STATIC", text, 2 /* SS_RIGHT */, WS_EX_RTLREADING, y, 20, 340, 20, 0);
    };
    let edit = |text: &str, y: i32| {
        child("EDIT", text, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, y, 20, 340, 26, 0)
    };

    let connection = child("STATIC", "", 1 /* SS_CENTER */, WS_EX_RTLREADING, 12, 20, 340, 22, 0);
    child("BUTTON", "انقل السماعة إلى هذا الجهاز", WS_TABSTOP, 0, 40, 20, 340, 42, TAKE);
    child("BUTTON", "افحص الاتصال", WS_TABSTOP, 0, 90, 195, 165, 30, CHECK);
    child("BUTTON", "فتح السجل", WS_TABSTOP, 0, 90, 20, 165, 30, LOG);
    let message = child("STATIC", "", 1, WS_EX_RTLREADING, 128, 20, 340, 40, 0);
    child("STATIC", "", 0x10 /* SS_ETCHEDHORZ */, 0, 174, 20, 340, 2, 0);

    label("عنوان IP لجهاز ويندوز 10 (فارغ إذا كان هذا هو)", 184);
    let server = edit(&values.server, 206);
    label("المنفذ", 242);
    let port = edit(&values.port, 264);
    label("كلمة السر (نفسها على الجهازين)", 300);
    let secret = edit(&values.secret, 322);
    label("السماعة (تختار على ويندوز 10)", 358);
    let device = child("COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32, 0, 380, 20, 340, 200, 0);
    for name in &devices {
        SendMessageW(device, CB_ADDSTRING, 0, wide(name).as_ptr() as LPARAM);
    }
    SetWindowTextW(device, wide(&values.device).as_ptr());
    label(&format!("عنوان هذا الجهاز: {}", own_address()), 418);
    child("BUTTON", "حفظ الإعدادات", WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 450, 20, 110, 32, SAVE);
    child("BUTTON", "إغلاق", WS_TABSTOP, 0, 450, 140, 110, 32, CANCEL);

    let opened = Window { handle, fields: [server, port, secret, device], status: [connection, message], actions };
    OPEN.with(|w| *w.borrow_mut() = Some(opened));
    refresh(&opened);
    SetTimer(handle, 1, 500, None);
    ShowWindow(handle, SW_SHOW);
    SetForegroundWindow(handle);
    // first run: start in the settings, otherwise on the main button
    let first = if values.secret.is_empty() { server } else { GetDlgItem(handle, TAKE as i32) };
    windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(first);
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_COMMAND if w & 0xffff == SAVE => {
            if let Some(open) = current() {
                let [server, port, secret, device] = open.fields.map(|f| text_of(f));
                if let Err(e) = (open.actions.save)(Values { server, port, secret, device }) {
                    MessageBoxW(window, wide(&e).as_ptr(), wide("BtSwitch").as_ptr(), MB_OK);
                }
            }
        }
        WM_COMMAND if matches!(w & 0xffff, TAKE | CHECK | LOG) => {
            if let Some(open) = current() {
                match w & 0xffff {
                    TAKE => (open.actions.take)(),
                    CHECK => (open.actions.check)(),
                    _ => (open.actions.open_log)(),
                }
                refresh(&open);
            }
        }
        WM_TIMER => {
            if let Some(open) = current() {
                refresh(&open);
            }
        }
        WM_COMMAND if w & 0xffff == CANCEL => {
            DestroyWindow(window);
        }
        WM_DESTROY => OPEN.with(|w| *w.borrow_mut() = None),
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}
