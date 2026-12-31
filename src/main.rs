//! BtSwitch moves one Bluetooth headset between two PCs.
//!
//! - "home" PC: listens on the network (`server` is empty in its settings).
//! - "work" PC: connects to the home PC (`server` holds the home PC's address).
//!
//! Where to look:
//! | file           | what it does                                   |
//! |----------------|------------------------------------------------|
//! | `app.rs`       | shared state, startup, message loop            |
//! | `switching.rs` | the steps for moving the headset               |
//! | `network.rs`   | background threads that talk to the other PC   |
//! | `link.rs`      | the authenticated protocol                     |
//! | `bluetooth.rs` | turning the headset on and off in Windows      |
//! | `audio.rs`     | the fast connect/disconnect through the driver |
//! | `tray.rs`      | tray icon, menu, popups                        |
//! | `settings.rs`  | the main window                                |
//! | `config.rs`    | `config.ini`                                   |
//! | `i18n.rs`      | all texts in English, Arabic and Turkish       |
#![windows_subsystem = "windows"]
// Only the platform independent modules are built (and tested) outside Windows.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
#[macro_use]
mod log;

mod audio;
mod config;
mod i18n;
mod link;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod bluetooth;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod switching;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    app::start();
}
