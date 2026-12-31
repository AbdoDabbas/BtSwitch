//! Moving the headset. The rule: if a step fails, give the headset back
//! to the PC that had it.
use crate::app::{app, system_error, App};
use crate::i18n::{Message, Text};
use crate::{bluetooth, link, network};
use std::thread;
use std::time::Duration;

/// Pause between one PC letting go and the other one connecting.
const HANDOVER_PAUSE: Duration = Duration::from_millis(300);

/// The button: bring the headset to the PC this is running on.
pub fn bring_headset_here() {
    thread::spawn(|| {
        let app = app();
        log!("button: bring headphones here");
        let Ok(_one_at_a_time) = app.switching.try_lock() else {
            return app.info(Text::AlreadyMoving);
        };
        app.info(Text::Moving);
        let result = if app.config().is_home() {
            on_home(app)
        } else {
            on_work(app)
        };
        match result {
            Ok(()) => app.info(Text::MovedHere),
            Err(e) => app.notify(e),
        }
    });
}

fn chosen_device(app: &App) -> Result<String, Message> {
    let device = app.config().device;
    if device.is_empty() {
        return Err(Text::ChooseHeadsetFirst.into());
    }
    Ok(device)
}

/// Home PC: take the headset from the work PC.
fn on_home(app: &App) -> Result<(), Message> {
    let device = chosen_device(app)?;
    bluetooth::ensure_on()?; // fail now, before the other PC lets go
    match network::ask(app, "release", &device) {
        Ok(()) => thread::sleep(HANDOVER_PAUSE),
        Err(e) => app.notify(e), // the work PC may be off: try to connect anyway
    }
    bluetooth::connect(&device).inspect_err(|_| {
        if let Err(e) = network::ask(app, "connect", &device) {
            log!("could not give the headset back: {}", e.english());
        }
    })
}

/// Home PC: hand the headset to the work PC (it asked for it).
pub fn send_to_work(app: &App) -> Result<(), Message> {
    let device = chosen_device(app)?;
    network::ask(app, "ping", "")?; // do not disconnect unless the work PC is there
    bluetooth::disconnect(&device)?;
    thread::sleep(HANDOVER_PAUSE);
    network::ask(app, "connect", &device).inspect_err(|_| {
        if let Err(e) = bluetooth::connect(&device) {
            log!("could not take the headset back: {}", e.english());
        }
    })
}

/// Answers a pull request from the work PC.
pub fn answer_pull(mut peer: link::Peer) {
    let app = app();
    let result = match app.switching.try_lock() {
        Ok(_one_at_a_time) => send_to_work(app),
        Err(_) => Err(Text::OtherBusy.into()),
    };
    log!("pull result: {result:?}");
    if let Err(e) = peer.reply(&result.map_err(|e| e.encode())) {
        log!("could not answer pull request: {e}");
    }
}

/// Work PC: ask the home PC to send the headset here.
fn on_work(app: &App) -> Result<(), Message> {
    bluetooth::ensure_on()?; // fail now, before the other PC lets go
    let config = app.config();
    let unreachable = || Message::new(Text::Unreachable).with(&config.server);
    let stream = network::dial(&config).ok_or_else(unreachable)?;
    let answer = link::pull(stream, &config.secret, &app.own_name()).map_err(|e| {
        log!("pull request failed: {e}");
        Message::new(Text::NoAnswer)
    })?;
    answer.map_err(|line| Message::decode(&line))
}

/// Work PC: executes a command that the home PC sent.
pub fn execute(command: &str, device: &str) -> Result<(), Message> {
    let action = match command {
        "connect" => bluetooth::connect,
        "release" => bluetooth::disconnect,
        "ping" => return Ok(()),
        _ => return Err(system_error(format!("unknown command '{command}', update both PCs"))),
    };
    log!("received {command} '{device}'");
    app().remember_device(device); // so "repair" knows the headset on this PC too
    let result = action(device);
    log!("answering {command}: {result:?}");
    result
}

/// The "repair" menu item: switch the headset's services on again on this PC.
pub fn repair_headset() {
    thread::spawn(|| {
        let app = app();
        let result = chosen_device(app).and_then(|device| bluetooth::repair(&device));
        match result {
            Ok(()) => app.info(Text::Repaired),
            Err(e) => app.notify(e),
        }
    });
}
