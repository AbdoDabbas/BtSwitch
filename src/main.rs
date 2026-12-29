#![windows_subsystem = "windows"]
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod bluetooth;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod log;
mod link;
#[cfg(windows)]
mod settings;

fn main() {
    #[cfg(windows)]
    app::start();
}
