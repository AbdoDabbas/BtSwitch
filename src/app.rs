//! Shared state of the running program, startup and shutdown.
use crate::config::{clean_name, Config};
use crate::i18n::{self, Language, Message, Text};
use crate::link::Peer;
use crate::{bluetooth, log, network, settings, tray, win};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use std::{mem, ptr, thread};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = concat!("BtSwitch ", env!("CARGO_PKG_VERSION"));

pub struct App {
    config: Mutex<Config>,
    config_path: PathBuf,
    /// Home PC: the connected work PC.
    pub agent: Mutex<Option<Peer>>,
    /// Held while a switch started on this PC is running.
    pub switching: Mutex<()>,
    /// The other PC while connected.
    peer: Mutex<Option<OtherPc>>,
    /// Name of the other PC, kept after it disconnects.
    other_name: Mutex<String>,
    /// Why we are not connected.
    problem: Mutex<Message>,
    /// Last thing that happened, shown in the main window.
    message: Mutex<Option<Message>>,
    /// Work PC: when the home PC last sent something.
    pub last_seen: Mutex<Instant>,
    /// The hidden window that owns the tray icon.
    window: OnceLock<usize>,
}

#[derive(Clone, PartialEq)]
pub struct OtherPc {
    pub name: String,
    pub ip: String,
}

impl std::fmt::Display for OtherPc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.ip)
    }
}

static APP: OnceLock<App> = OnceLock::new();

/// The running application. Only call after `start` has created it.
pub fn app() -> &'static App {
    APP.get().expect("app() used before start")
}

/// Locks a mutex even if another thread crashed while holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn computer_name() -> String {
    clean_name(&std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into()))
}

fn windows_language() -> Language {
    // the low 10 bits of the id are the primary language
    match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
        0x01 => Language::Arabic,
        0x1f => Language::Turkish,
        _ => Language::English,
    }
}

/// An error text from Windows, shown as it is.
pub fn system_error(error: impl std::fmt::Display) -> Message {
    Message::new(Text::Other).with(error)
}

impl App {
    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    pub fn window(&self) -> HWND {
        *self.window.get().unwrap_or(&0) as HWND
    }

    pub fn set_window(&self, window: HWND) {
        let _ = self.window.set(window as usize);
    }

    /// The name this PC shows to the other one.
    pub fn own_name(&self) -> String {
        let name = self.config().name;
        if name.is_empty() {
            computer_name()
        } else {
            name
        }
    }

    pub fn other_name(&self) -> String {
        lock(&self.other_name).clone()
    }

    /// Logs and shows the text in the main window, without a popup.
    pub fn info(&self, message: impl Into<Message>) {
        let message = message.into();
        log!("{}", message.english());
        *lock(&self.message) = Some(message);
    }

    /// Popup, only for problems the user has to know about.
    pub fn notify(&self, message: impl Into<Message>) {
        let message = message.into();
        tray::popup(&message.to_string());
        self.info(message);
    }

    pub fn message(&self) -> String {
        lock(&self.message).as_ref().map(Message::to_string).unwrap_or_default()
    }

    pub fn status(&self) -> String {
        match &*lock(&self.peer) {
            Some(peer) => Message::new(Text::ConnectedTo).with(peer).to_string(),
            None => Text::NotConnected.get().to_string(),
        }
    }

    /// Records who we are connected to. `problem` explains a `None`.
    pub fn set_peer(&self, peer: Option<OtherPc>, problem: impl Into<Message>) {
        let old = mem::replace(&mut *lock(&self.peer), peer.clone());
        *lock(&self.problem) = problem.into();
        if let Some(peer) = &peer {
            *lock(&self.other_name) = peer.name.clone();
        }
        tray::set_tooltip(&format!("{TITLE}\n{}", self.status()));
        match (old, peer) {
            (old, Some(new)) if old.as_ref() != Some(&new) => self.info(Message::new(Text::NowConnected).with(new)),
            (Some(old), None) => self.info(Message::new(Text::Disconnected).with(old)),
            _ => {}
        }
    }

    /// The "check connection" button. Runs in the background.
    pub fn check_connection(&'static self, popup: bool) {
        thread::spawn(move || {
            self.info(Text::Checking);
            let report = self.connection_report();
            if popup {
                self.notify(report);
            } else {
                self.info(report);
            }
        });
    }

    fn connection_report(&self) -> Message {
        let peer = lock(&self.peer).clone();
        let Some(peer) = peer else {
            return lock(&self.problem).clone();
        };
        if !self.config().is_home() {
            let seconds = lock(&self.last_seen).elapsed().as_secs();
            return Message::new(Text::LastMessage).with(peer).with(seconds);
        }
        let start = Instant::now();
        match network::ask(self, "ping", "") {
            Ok(()) => Message::new(Text::Replied).with(peer).with(start.elapsed().as_millis()),
            Err(e) => e,
        }
    }

    /// Remembers the headset and saves it to config.ini.
    pub fn remember_device(&self, name: &str) {
        let mut config = lock(&self.config);
        if config.device == name {
            return;
        }
        config.device = name.to_string();
        let saved = config.save(&self.config_path);
        drop(config);
        if let Err(e) = saved {
            self.notify(system_error(e));
        }
    }

    /// True while the headset is being moved: not a good moment to quit.
    fn is_moving_headset(&self) -> bool {
        matches!(self.switching.try_lock(), Err(std::sync::TryLockError::WouldBlock)) || bluetooth::is_busy()
    }

    fn check_can_close(&self) -> Result<(), Message> {
        if self.is_moving_headset() {
            return Err(Text::WaitForSwitch.into());
        }
        Ok(())
    }

    /// The "exit" menu item.
    pub fn quit(&self) {
        if let Err(e) = self.check_can_close() {
            return self.notify(e);
        }
        bluetooth::restore_on_exit();
        self.close_window();
    }

    /// Saves new settings and restarts so that they apply.
    pub fn save_and_restart(&self, config: Config) -> Result<(), Message> {
        self.check_can_close()?;
        config.save(&self.config_path).map_err(system_error)?;
        let exe = std::env::current_exe().map_err(system_error)?;
        std::process::Command::new(exe).spawn().map_err(system_error)?;
        self.close_window();
        Ok(())
    }

    fn close_window(&self) {
        unsafe { DestroyWindow(self.window()) }; // removes the tray icon and ends the message loop
    }

    pub fn open_log(&self) {
        log!("log opened");
        // Full path, so a notepad.exe next to our program is never started instead.
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let notepad = PathBuf::from(windows).join("System32").join("notepad.exe");
        if let Err(e) = std::process::Command::new(notepad).arg(log::path()).spawn() {
            self.notify(system_error(e));
        }
    }
}

pub fn start() {
    i18n::set_language(windows_language()); // until config.ini is read
    std::panic::set_hook(Box::new(|info| log!("crash: {info}")));
    if let Err(e) = run() {
        log!("startup failed: {}", e.english());
        win::message_box(ptr::null_mut(), &e.to_string());
    }
}

/// After "save settings" the previous copy needs a moment to exit.
fn wait_for_single_instance() -> Result<(), Message> {
    for _ in 0..20 {
        if win::claim_single_instance() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err(Text::AlreadyRunning.into())
}

fn run() -> Result<(), Message> {
    wait_for_single_instance()?;
    let config_path = std::env::current_exe()
        .map_err(system_error)?
        .with_file_name("config.ini");
    let config = Config::load(&config_path).map_err(system_error)?;
    i18n::set_language(config.language.unwrap_or_else(windows_language));
    log!(
        "--- start {TITLE} on {}, home={}, server='{}', port={}, device='{}'",
        computer_name(),
        config.is_home(),
        config.server,
        config.port,
        config.device
    );
    APP.get_or_init(|| App {
        config: Mutex::new(config.clone()),
        config_path,
        agent: Mutex::new(None),
        switching: Mutex::new(()),
        peer: Mutex::new(None),
        other_name: Mutex::new(String::new()),
        problem: Mutex::new(Text::NothingYet.into()),
        message: Mutex::new(None),
        last_seen: Mutex::new(Instant::now()),
        window: OnceLock::new(),
    });

    tray::create()?;
    if config.is_ready() {
        network::start(&config)?;
    } else {
        settings::open(); // first run
    }
    tray::register_hotkey();
    log!("ready");
    message_loop();
    Ok(())
}

fn message_loop() {
    unsafe {
        let mut message: MSG = mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            if !settings::handle_keys(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
