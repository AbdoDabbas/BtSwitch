use crate::{bluetooth, log};
use crate::link::{self, AskError, Server};
use crate::settings;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::{fs, mem, ptr, thread};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const BRING: usize = 2;
const EXIT: usize = 3;
const CHECK: usize = 4;
const SETTINGS: usize = 5;
const OPEN_LOG: usize = 6;
const DEVICE_BASE: usize = 100;
const TITLE: &str = concat!("BtSwitch ", env!("CARGO_PKG_VERSION"));

#[derive(Clone)]
struct Config {
    device: String,
    server: String, // empty on the home PC
    port: u16,
    secret: String,
}

struct App {
    config: Mutex<Config>,
    path: PathBuf,
    agent: Mutex<Option<Server>>,
    busy: Mutex<()>,
    peer: Mutex<Option<String>>, // "NAME (ip)" while connected
    problem: Mutex<String>,      // why we are not connected
    message: Mutex<String>,      // last thing that happened, shown in the window
    last_seen: Mutex<Instant>,   // work PC: last command from the home PC
    window: OnceLock<usize>,
}

static APP: OnceLock<Arc<App>> = OnceLock::new();

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn copy_to(target: &mut [u16], s: &str) {
    let max = target.len() - 1;
    for (t, c) in target.iter_mut().zip(s.encode_utf16().take(max).chain([0])) {
        *t = c;
    }
}

fn message_box(text: &str) {
    unsafe {
        MessageBoxW(ptr::null_mut(), wide(text).as_ptr(), wide("BtSwitch").as_ptr(), MB_OK);
    }
}

fn config_text(c: &Config) -> String {
    format!(
        "# يمكن تعديل هذه القيم من نافذة الإعدادات\r\ndevice={}\r\nserver={}\r\nport={}\r\nsecret={}\r\n",
        c.device, c.server, c.port, c.secret
    )
}

fn load() -> Result<(Config, PathBuf), String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("config.ini");
    let mut c = Config { device: String::new(), server: String::new(), port: 48555, secret: String::new() };
    if path.exists() {
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some((key, value)) = line.split_once('=') {
                let value = value.trim().to_string();
                match key.trim() {
                    "device" => c.device = value,
                    "server" => c.server = value,
                    "port" => c.port = value.parse().unwrap_or(48555),
                    "secret" => c.secret = value,
                    _ => {}
                }
            }
        }
    }
    Ok((c, path))
}

/// Saves the settings window, then restarts so the new values apply.
fn save_settings(v: settings::Values) -> Result<(), String> {
    let app = APP.get().ok_or("not running")?;
    if v.secret.chars().count() < 8 {
        return Err("كلمة السر يجب أن تكون 8 أحرف على الأقل".into());
    }
    let port: u16 = v.port.parse().ok().filter(|p| *p != 0).ok_or("رقم المنفذ غير صحيح")?;
    let c = Config { device: v.device, server: v.server, port, secret: v.secret };
    fs::write(&app.path, config_text(&c)).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe).spawn().map_err(|e| e.to_string())?;
    let window = *app.window.get().ok_or("not running")? as HWND;
    unsafe { DestroyWindow(window) }; // removes the tray icon and quits
    Ok(())
}

unsafe fn open_settings(app: &App) {
    let c = app.config();
    let values = settings::Values { server: c.server, port: c.port.to_string(), secret: c.secret, device: c.device };
    let actions = settings::Actions {
        save: save_settings,
        take: || {
            if let Some(app) = APP.get() {
                take(app);
            }
        },
        check: || {
            if let Some(app) = APP.get().cloned() {
                thread::spawn(move || app.check(false));
            }
        },
        open_log: || {
            if let Some(app) = APP.get() {
                app.open_log();
            }
        },
        status: || match APP.get() {
            Some(app) => (app.status(), app.message.lock().unwrap().clone()),
            None => Default::default(),
        },
    };
    settings::open(TITLE, values, bluetooth::audio_names(), actions);
}

impl App {
    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut n: NOTIFYICONDATAW = unsafe { mem::zeroed() };
        n.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = *self.window.get().unwrap_or(&0) as HWND;
        n.uID = 1;
        n
    }

    /// Log and show in the window, without a popup.
    fn info(&self, text: &str) {
        log::write(text);
        *self.message.lock().unwrap() = text.to_string();
    }

    /// Popup: only for problems the user has to know about.
    fn notify(&self, text: &str) {
        self.info(text);
        let mut n = self.icon_data();
        n.uFlags = NIF_INFO;
        copy_to(&mut n.szInfoTitle, "BtSwitch");
        copy_to(&mut n.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
    }

    fn set_peer(&self, peer: Option<String>, problem: &str) {
        let old = mem::replace(&mut *self.peer.lock().unwrap(), peer.clone());
        *self.problem.lock().unwrap() = problem.to_string();
        let mut n = self.icon_data();
        n.uFlags = NIF_TIP;
        let tip = match &peer {
            Some(p) => format!("{TITLE}\nمتصل: {p}"),
            None => format!("{TITLE}\nغير متصل"),
        };
        copy_to(&mut n.szTip, &tip);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
        match (old, peer) {
            (old, Some(new)) if old.as_ref() != Some(&new) => self.info(&format!("متصل الآن: {new}")),
            (Some(old), None) => self.info(&format!("انقطع الاتصال مع {old}")),
            _ => {}
        }
    }

    fn status(&self) -> String {
        match &*self.peer.lock().unwrap() {
            Some(p) => format!("متصل: {p}"),
            None => "غير متصل".into(),
        }
    }

    fn check(&self, popup: bool) {
        self.info("جاري الفحص...");
        let is_home = self.config().server.is_empty();
        let peer = self.peer.lock().unwrap().clone();
        let text = match peer {
            None => self.problem.lock().unwrap().clone(),
            Some(p) if is_home => {
                let start = Instant::now();
                match self.ask("ping", "") {
                    Ok(()) => format!("{p} يرد خلال {} ms", start.elapsed().as_millis()),
                    Err(e) => e,
                }
            }
            Some(p) => {
                let seconds = self.last_seen.lock().unwrap().elapsed().as_secs();
                format!("متصل: {p}\nآخر رسالة منه قبل {seconds} ثانية")
            }
        };
        if popup {
            self.notify(&text);
        } else {
            self.info(&text);
        }
    }

    fn open_log(&self) {
        log::write("log opened");
        if let Err(e) = std::process::Command::new("notepad.exe").arg(log::path()).spawn() {
            self.notify(&e.to_string());
        }
    }

    fn ask(&self, command: &str, argument: &str) -> Result<(), String> {
        let mut agent = self.agent.lock().unwrap();
        let server = agent.as_mut().ok_or("جهاز الشغل غير متصل")?;
        let start = Instant::now();
        let answer = server.ask(command, argument);
        if command != "ping" || answer.is_err() {
            let outcome = match &answer {
                Ok(()) => "OK".to_string(),
                Err(AskError::Remote(e)) | Err(AskError::Lost(e)) => e.clone(),
            };
            log::write(&format!("sent {command} '{argument}': {outcome} ({} ms)", start.elapsed().as_millis()));
        }
        match answer {
            Ok(()) => Ok(()),
            Err(AskError::Remote(e)) => Err(format!("جهاز الشغل: {e}")),
            Err(AskError::Lost(_)) => {
                *agent = None;
                self.set_peer(None, "انقطع الاتصال");
                Err("انقطع الاتصال بجهاز الشغل".into())
            }
        }
    }

    fn send_to_work(&self) -> Result<(), String> {
        let device = self.config().device;
        if device.is_empty() {
            return Err("اختر السماعة من قائمة الأيقونة أولا".into());
        }
        self.ask("ping", "")?; // do not disconnect unless the other side is there
        bluetooth::disconnect(&device)?;
        thread::sleep(Duration::from_millis(1500));
        if let Err(e) = self.ask("connect", &device) {
            bluetooth::connect(&device)?;
            return Err(e);
        }
        self.info("انتقلت السماعة إلى جهاز الشغل");
        Ok(())
    }

    fn bring_here(&self) -> Result<(), String> {
        let device = self.config().device;
        if device.is_empty() {
            return Err("اختر السماعة من قائمة الأيقونة أولا".into());
        }
        bluetooth::ensure_on()?; // before the other PC lets go
        match self.ask("release", &device) {
            Ok(()) => thread::sleep(Duration::from_millis(1500)),
            Err(e) => self.notify(&e),
        }
        if let Err(e) = bluetooth::connect(&device) {
            let _ = self.ask("connect", &device); // give them back
            return Err(e);
        }
        self.info("السماعة متصلة بهذا الجهاز");
        Ok(())
    }

    /// Work PC: ask the home PC to send the headphones here.
    fn pull_here(&self) -> Result<(), String> {
        bluetooth::ensure_on()?; // before the other PC lets go
        let c = self.config();
        let address = (c.server.as_str(), c.port).to_socket_addrs().ok().and_then(|mut a| a.next());
        let stream = address
            .and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).ok())
            .ok_or("لا أستطيع الوصول إلى جهاز ويندوز 10")?;
        link::pull(stream, &c.secret, &computer_name())
            .map_err(|e| {
                log::write(&format!("pull request failed: {e}"));
                "جهاز ويندوز 10 لم يرد، تأكد من secret والإصدار"
            })??;
        self.info("السماعة متصلة بهذا الجهاز");
        Ok(())
    }

    fn choose_device(&self, name: String) {
        let c = {
            let mut c = self.config.lock().unwrap();
            c.device = name;
            c.clone()
        };
        if let Err(e) = fs::write(&self.path, config_text(&c)) {
            self.notify(&e.to_string());
        }
    }
}

fn run(app: &Arc<App>, action: fn(&App) -> Result<(), String>) {
    let app = app.clone();
    thread::spawn(move || {
        log::write("button: bring headphones here");
        match app.busy.try_lock() {
            Ok(_guard) => {
                app.info("جاري نقل السماعة...");
                if let Err(e) = action(&app) {
                    app.notify(&e);
                }
            }
            Err(_) => app.info("عملية النقل جارية، انتظر قليلا"),
        }
    });
}

fn home(app: Arc<App>, listener: TcpListener) {
    let pinger = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(10));
        let _ = pinger.ask("ping", "");
    });
    thread::spawn(move || {
        let mut rejected: Option<IpAddr> = None; // notify once per address
        for stream in listener.incoming().flatten() {
            let Ok(address) = stream.peer_addr() else { continue };
            let ip = address.ip();
            match Server::accept(stream, &app.config().secret, &computer_name()) {
                Ok(mut server) if server.pull => {
                    log::write(&format!("pull request from {} ({ip})", server.name));
                    let app = app.clone();
                    thread::spawn(move || {
                        let result = match app.busy.try_lock() {
                            Ok(_guard) => app.send_to_work(),
                            Err(_) => Err("جهاز ويندوز 10 مشغول، حاول بعد لحظة".into()),
                        };
                        log::write(&format!("pull result: {result:?}"));
                        if let Err(e) = server.reply(result) {
                            log::write(&format!("could not answer pull request: {e}"));
                        }
                    });
                }
                Ok(server) => {
                    let peer = format!("{} ({ip})", server.name);
                    *app.agent.lock().unwrap() = Some(server);
                    app.set_peer(Some(peer), "");
                    let _ = app.ask("ping", "");
                    rejected = None;
                }
                Err(_) if rejected != Some(ip) => {
                    rejected = Some(ip);
                    app.notify(&format!("محاولة اتصال مرفوضة من {ip}، تأكد من secret والإصدار"));
                }
                Err(_) => {}
            }
        }
    });
}

fn work(app: Arc<App>) {
    thread::spawn(move || loop {
        let c = app.config();
        let address = (c.server.as_str(), c.port).to_socket_addrs().ok().and_then(|mut a| a.next());
        let problem = match address.and_then(|a| TcpStream::connect(a).ok()) {
            None => format!("لا أستطيع الوصول إلى {}:{}، تأكد من العنوان وجدار الحماية والـVPN", c.server, c.port),
            Some(stream) => {
                let ip = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
                let ended = link::serve(
                    stream,
                    &c.secret,
                    &format!("{} v{}", computer_name(), env!("CARGO_PKG_VERSION")),
                    |name| app.set_peer(Some(format!("{name} ({ip})")), ""),
                    |command, device| {
                        *app.last_seen.lock().unwrap() = Instant::now();
                        if command != "ping" {
                            log::write(&format!("received {command} '{device}'"));
                        }
                        let result = match command {
                            "connect" => bluetooth::connect(device),
                            "release" => bluetooth::disconnect(device),
                            _ => Ok(()),
                        };
                        if command != "ping" {
                            log::write(&format!("answering {command}: {result:?}"));
                        }
                        result
                    },
                );
                log::write(&format!("connection to home PC ended: {ended:?}"));
                format!("وصلت إلى {ip} لكن الاتصال أغلق، تأكد من secret والإصدار")
            }
        };
        app.set_peer(None, &problem);
        thread::sleep(Duration::from_secs(3));
    });
}

unsafe fn item(menu: HMENU, id: usize, text: &str, flags: u32) {
    AppendMenuW(menu, MF_STRING | flags, id, wide(text).as_ptr());
}

unsafe fn show_menu(app: &Arc<App>, window: HWND) {
    let c = app.config();
    let menu = CreatePopupMenu();
    item(menu, 0, TITLE, MF_GRAYED);
    item(menu, 0, &app.status(), MF_GRAYED);
    item(menu, CHECK, "افحص الاتصال", 0);
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

    item(menu, BRING, "انقل السماعة إلى هذا الجهاز", 0);
    let mut names = Vec::new();
    if c.server.is_empty() {
        let sub = CreatePopupMenu();
        names = bluetooth::audio_names();
        for (i, name) in names.iter().enumerate() {
            let checked = if name.eq_ignore_ascii_case(&c.device) { MF_CHECKED } else { 0 };
            item(sub, DEVICE_BASE + i, name, checked);
        }
        AppendMenuW(menu, MF_POPUP, sub as usize, wide("اختيار السماعة").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    }
    item(menu, SETTINGS, "فتح الواجهة...", 0);
    item(menu, OPEN_LOG, "فتح السجل", 0);
    item(menu, EXIT, "خروج", 0);

    let mut point = POINT { x: 0, y: 0 };
    GetCursorPos(&mut point);
    SetForegroundWindow(window);
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, point.x, point.y, 0, window, ptr::null()) as usize;
    DestroyMenu(menu);

    match chosen {
        BRING => take(app),
        SETTINGS => open_settings(app),
        OPEN_LOG => app.open_log(),
        CHECK => {
            let app = app.clone();
            thread::spawn(move || app.check(true));
        }
        EXIT => {
            DestroyWindow(window);
        }
        n if n >= DEVICE_BASE => {
            if let Some(name) = names.get(n - DEVICE_BASE) {
                app.choose_device(name.clone());
            }
        }
        _ => {}
    }
}

/// Bring the headphones to the PC this is running on.
fn take(app: &Arc<App>) {
    let action = if app.config().server.is_empty() { App::bring_here } else { App::pull_here };
    run(app, action);
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(app) = APP.get() else { return DefWindowProcW(window, message, w, l) };
    match message {
        TRAY_MESSAGE => match l as u32 {
            WM_RBUTTONUP => show_menu(app, window),
            WM_LBUTTONUP => open_settings(app),
            _ => {}
        },
        WM_HOTKEY => take(app),
        WM_DESTROY => {
            Shell_NotifyIconW(NIM_DELETE, &app.icon_data());
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}

pub fn start() {
    if let Err(e) = try_start() {
        log::write(&format!("startup failed: {e}"));
        message_box(&e);
    }
}

fn try_start() -> Result<(), String> {
    let (config, path) = load()?;
    let is_home = config.server.is_empty();
    log::write(&format!("--- start {TITLE} on {}, role={}, server='{}', port={}, device='{}'",
        computer_name(), if is_home { "home" } else { "work" }, config.server, config.port, config.device));
    std::panic::set_hook(Box::new(|info| log::write(&format!("crash: {info}"))));
    let ready = config.secret.chars().count() >= 8;
    let listener = if ready && is_home {
        // after a restart from the settings window the old process may still hold the port
        let mut tries = 0;
        loop {
            match TcpListener::bind(("0.0.0.0", config.port)) {
                Ok(l) => break Some(l),
                Err(e) if tries == 20 => return Err(format!("Port {}: {e}", config.port)),
                Err(_) => thread::sleep(Duration::from_millis(250)),
            }
            tries += 1;
        }
    } else {
        None
    };
    let app = APP.get_or_init(|| {
        Arc::new(App {
            config: Mutex::new(config),
            path,
            agent: Mutex::new(None),
            busy: Mutex::new(()),
            peer: Mutex::new(None),
            problem: Mutex::new("لم يتصل أي جهاز بعد".into()),
            message: Mutex::new(String::new()),
            last_seen: Mutex::new(Instant::now()),
            window: OnceLock::new(),
        })
    });

    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class = wide("BtSwitchWindow");
        let mut wc: WNDCLASSW = mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0,
            ptr::null_mut(), ptr::null_mut(), instance, ptr::null());
        if window.is_null() {
            return Err("Could not create window".into());
        }
        let _ = app.window.set(window as usize);

        let mut n = app.icon_data();
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = TRAY_MESSAGE;
        n.hIcon = LoadImageW(instance, 1 as _, IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR) as _;
        copy_to(&mut n.szTip, TITLE);
        Shell_NotifyIconW(NIM_ADD, &n);

        match listener {
            Some(listener) => {
                home(app.clone(), listener);
            }
            None if ready => work(app.clone()),
            None => open_settings(app), // first run
        }
        if RegisterHotKey(window, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'H')) == 0 {
            app.notify("Ctrl+Alt+H مستخدم من برنامج آخر");
        }

        let mut message: MSG = mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            if !settings::handle_keys(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}
