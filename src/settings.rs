//! The main window: the headset button, live status and settings.
use crate::app::{app, TITLE};
use crate::config::{clean_name, Config, MIN_SECRET_CHARS};
use crate::i18n::{self, Language, Message, Text};
use crate::{bluetooth, switching, win};
use std::cell::Cell;
use std::net::UdpSocket;
use std::ptr;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "BtSwitchSettings";
const WIDTH: i32 = 380;
/// The headset is chosen on the main PC only, so the other window is shorter.
const HEIGHT_MAIN: i32 = 558;
const HEIGHT_OTHER: i32 = 500;
/// Every control is this wide and starts this far from the left.
const MARGIN: i32 = 20;
const FULL: i32 = WIDTH - 2 * MARGIN;
/// Width and second column of two controls that share a row.
const HALF: i32 = (FULL - 10) / 2;
const RIGHT: i32 = MARGIN + HALF + 10;

// static text styles (not exported by the crate's window module)
const SS_LEFT: u32 = 0;
const SS_CENTER: u32 = 1;
const SS_RIGHT: u32 = 2;
const SS_ETCHEDHORZ: u32 = 0x10;

// button numbers
const SAVE: usize = 1; // same as IDOK, so Enter works
const CLOSE: usize = 2; // same as IDCANCEL, so Esc works
const BRING: usize = 3;
const CHECK: usize = 4;
const LOG: usize = 5;

/// Handles of the controls we read or update later.
#[derive(Clone, Copy)]
struct Controls {
    window: HWND,
    name: HWND,
    language: HWND,
    server: HWND,
    port: HWND,
    secret: HWND,
    /// `None` where the headset is not chosen on this PC.
    device: Option<HWND>,
    status: HWND,
    message: HWND,
}

thread_local!(static OPEN: Cell<Option<Controls>> = const { Cell::new(None) });

/// Lets Tab, Enter and Esc work. Call from the message loop.
pub fn handle_keys(message: &MSG) -> bool {
    OPEN.get()
        .is_some_and(|c| unsafe { IsDialogMessageW(c.window, message) != 0 })
}

/// Creates controls inside one window, all with the same font.
struct Builder {
    window: HWND,
    font: HFONT,
}

impl Builder {
    /// `area` is left, top, width, height.
    fn control(&self, class: &str, text: &str, style: u32, extra: u32, area: [i32; 4], id: usize) -> HWND {
        let [x, y, width, height] = area;
        unsafe {
            let control = CreateWindowExW(
                extra,
                win::wide(class).as_ptr(),
                win::wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                self.window,
                id as HMENU,
                win::instance(),
                ptr::null(),
            );
            SendMessageW(control, WM_SETFONT, self.font as WPARAM, 1);
            control
        }
    }

    fn text(&self, text: &str, align: u32, y: i32, height: i32) -> HWND {
        self.control("STATIC", text, align, reading_order(), [MARGIN, y, FULL, height], 0)
    }

    fn button(&self, text: Text, style: u32, area: [i32; 4], id: usize) -> HWND {
        self.control("BUTTON", text.get(), WS_TABSTOP | style, 0, area, id)
    }

    /// A label for the control below it, on the side where the language starts.
    fn label(&self, text: Text, x: i32, y: i32, width: i32) {
        let align = if i18n::language().is_right_to_left() {
            SS_RIGHT
        } else {
            SS_LEFT
        };
        self.control("STATIC", text.get(), align, reading_order(), [x, y, width, 20], 0);
    }

    fn edit(&self, value: &str, x: i32, y: i32, width: i32) -> HWND {
        let style = WS_TABSTOP | ES_AUTOHSCROLL as u32;
        self.control("EDIT", value, style, WS_EX_CLIENTEDGE, [x, y, width, 26], 0)
    }

    /// A label with a full width edit box under it.
    fn field(&self, label: Text, value: &str, y: i32) -> HWND {
        self.label(label, MARGIN, y, FULL);
        self.edit(value, MARGIN, y + 22, FULL)
    }

    /// A drop-down list filled with `items`.
    fn list(&self, kind: i32, items: &[String], x: i32, y: i32, width: i32) -> HWND {
        let style = WS_TABSTOP | WS_VSCROLL | kind as u32;
        let list = self.control("COMBOBOX", "", style, 0, [x, y, width, 200], 0);
        for item in items {
            unsafe { SendMessageW(list, CB_ADDSTRING, 0, win::wide(item).as_ptr() as LPARAM) };
        }
        list
    }
}

fn reading_order() -> u32 {
    if i18n::language().is_right_to_left() {
        WS_EX_RTLREADING
    } else {
        0
    }
}

/// Opens the window, or brings it to the front if it is already open.
pub fn open() {
    if let Some(controls) = OPEN.get() {
        unsafe { SetForegroundWindow(controls.window) };
        return;
    }
    let config = app().config();
    let height = if config.is_home() { HEIGHT_MAIN } else { HEIGHT_OTHER };
    let Some(window) = create_window(height) else { return };
    let controls = build(window, &config);
    OPEN.set(Some(controls));
    refresh(&controls);
    unsafe {
        SetTimer(window, 1, 500, None);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        // first run: start in the settings, otherwise on the main button
        SetFocus(if config.is_ready() {
            GetDlgItem(window, BRING as i32)
        } else {
            controls.server
        });
    }
}

/// An empty, centered window with room for `WIDTH` x `height` of content.
fn create_window(height: i32) -> Option<HWND> {
    win::register_class(CLASS, Some(window_proc), (COLOR_BTNFACE + 1) as usize);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let window = unsafe {
        let mut area = RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: height,
        };
        AdjustWindowRect(&mut area, style, 0);
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        CreateWindowExW(
            0,
            win::wide(CLASS).as_ptr(),
            win::wide(TITLE).as_ptr(),
            style,
            x,
            y,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            win::instance(),
            ptr::null(),
        )
    };
    (!window.is_null()).then_some(window)
}

fn build(window: HWND, config: &Config) -> Controls {
    let font = unsafe {
        CreateFontW(
            -15,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            win::wide("Segoe UI").as_ptr(),
        )
    };
    let ui = Builder { window, font };

    // actions
    let status = ui.text("", SS_CENTER, 12, 22);
    ui.button(Text::BringHere, 0, [MARGIN, 40, FULL, 42], BRING);
    ui.button(Text::CheckConnection, 0, [RIGHT, 90, HALF, 30], CHECK);
    ui.button(Text::OpenLog, 0, [MARGIN, 90, HALF, 30], LOG);
    let message = ui.text("", SS_CENTER, 128, 40);
    ui.control("STATIC", "", SS_ETCHEDHORZ, 0, [MARGIN, 174, FULL, 2], 0);

    // settings
    let name = ui.field(Text::ThisPcName, &app().own_name(), 184);
    let server = ui.field(Text::MainPcAddress, &config.server, 242);
    let secret = ui.field(Text::Password, &config.secret, 300);

    ui.label(Text::Port, MARGIN, 358, HALF);
    let port = ui.edit(&config.port.to_string(), MARGIN, 380, HALF);
    ui.label(Text::LanguageLabel, RIGHT, 358, HALF);
    let languages: Vec<String> = Language::ALL.iter().map(|l| l.native_name().to_string()).collect();
    let language = ui.list(CBS_DROPDOWNLIST, &languages, RIGHT, 380, HALF);
    unsafe { SendMessageW(language, CB_SETCURSEL, i18n::language() as usize, 0) };

    let mut y = 416;
    let device = config.is_home().then(|| {
        ui.label(Text::Headset, MARGIN, y, FULL);
        // editable, so a name can also be typed by hand
        let device = ui.list(CBS_DROPDOWN, &bluetooth::audio_names(), MARGIN, y + 22, FULL);
        unsafe { SetWindowTextW(device, win::wide(&config.device).as_ptr()) };
        y += 58;
        device
    });

    let address = Message::new(Text::ThisPcAddress).with(own_address());
    ui.text(&address.to_string(), SS_CENTER, y + 4, 20);
    ui.button(Text::Save, BS_DEFPUSHBUTTON as u32, [MARGIN, y + 36, HALF, 32], SAVE);
    ui.button(Text::Close, 0, [RIGHT, y + 36, HALF, 32], CLOSE);

    Controls {
        window,
        name,
        language,
        server,
        port,
        secret,
        device,
        status,
        message,
    }
}

fn text_of(control: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
        .trim()
        .to_string()
}

fn own_address() -> String {
    // connect() on UDP sends nothing, it only picks the outgoing interface
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("10.255.255.255:9").and(s.local_addr()))
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "?".into())
}

/// Updates the two live texts, only when they changed (avoids flicker).
fn refresh(controls: &Controls) {
    for (control, text) in [(controls.status, app().status()), (controls.message, app().message())] {
        if text_of(control) != text.trim() {
            unsafe { SetWindowTextW(control, win::wide(&text).as_ptr()) };
        }
    }
}

/// Validates what was typed and restarts with it.
fn save(controls: &Controls) -> Result<(), Message> {
    let old = app().config();
    let selected = unsafe { SendMessageW(controls.language, CB_GETCURSEL, 0, 0) };
    let port = text_of(controls.port).parse().ok().filter(|port| *port != 0);
    let config = Config {
        name: clean_name(&text_of(controls.name)),
        language: usize::try_from(selected)
            .ok()
            .and_then(|i| Language::ALL.get(i).copied()),
        server: text_of(controls.server),
        port: port.ok_or(Text::BadPort)?,
        secret: text_of(controls.secret),
        device: controls.device.map_or(old.device, text_of),
    };
    if !config.is_ready() {
        return Err(Message::new(Text::ShortPassword).with(MIN_SECRET_CHARS));
    }
    app().save_and_restart(config)
}

fn on_button(controls: &Controls, id: usize) {
    match id {
        BRING => switching::bring_headset_here(),
        CHECK => app().check_connection(false),
        LOG => app().open_log(),
        SAVE => {
            if let Err(e) = save(controls) {
                win::message_box(controls.window, &e.to_string());
            }
        }
        CLOSE => unsafe {
            DestroyWindow(controls.window);
        },
        _ => {}
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let controls = OPEN.get().filter(|c| c.window == window);
    match (message, controls) {
        (WM_COMMAND, Some(controls)) => on_button(&controls, w & 0xffff),
        (WM_TIMER, Some(controls)) => refresh(&controls),
        (WM_DESTROY, _) => OPEN.set(None),
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}
