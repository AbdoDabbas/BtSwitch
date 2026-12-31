//! Background threads that talk to the other PC.
use crate::app::{app, lock, system_error, App, OtherPc};
use crate::config::Config;
use crate::i18n::{Message, Text};
use crate::link::{self, AskError, Kind, Peer};
use crate::switching;
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

const PING_EVERY: Duration = Duration::from_secs(10);
const RECONNECT_AFTER: Duration = Duration::from_secs(3);
const DIAL_LIMIT: Duration = Duration::from_secs(3);
/// Protects the home PC from a flood of unauthenticated connections.
const MAX_HANDSHAKES: usize = 8;

pub fn start(config: &Config) -> Result<(), Message> {
    if !config.is_home() {
        thread::spawn(stay_connected_to_home);
        return Ok(());
    }
    let listener =
        TcpListener::bind(("0.0.0.0", config.port)).map_err(|e| system_error(format!("Port {}: {e}", config.port)))?;
    thread::spawn(move || accept_connections(listener));
    thread::spawn(|| loop {
        thread::sleep(PING_EVERY);
        let _ = ask(app(), "ping", "");
    });
    Ok(())
}

/// Opens a connection to the home PC.
pub fn dial(config: &Config) -> Option<TcpStream> {
    let address = (config.server.as_str(), config.port).to_socket_addrs().ok()?.next()?;
    TcpStream::connect_timeout(&address, DIAL_LIMIT).ok()
}

/// Home PC: sends a command to the work PC.
pub fn ask(app: &App, command: &str, argument: &str) -> Result<(), Message> {
    let mut agent = lock(&app.agent);
    let peer = agent.as_mut().ok_or(Text::OtherNotConnected)?;
    let start = Instant::now();
    let answer = peer.ask(command, argument);
    let outcome = match &answer {
        Ok(()) => "OK",
        Err(AskError::Remote(e) | AskError::Lost(e)) => e,
    };
    if command != "ping" || answer.is_err() {
        log!(
            "sent {command} '{argument}': {outcome} ({} ms)",
            start.elapsed().as_millis()
        );
    }
    match answer {
        Ok(()) => Ok(()),
        Err(AskError::Remote(e)) => Err(Message::from_other_pc(app.other_name(), &Message::decode(&e))),
        Err(AskError::Lost(_)) => {
            *agent = None;
            drop(agent);
            let lost = Message::new(Text::LostOther).with(app.other_name());
            app.set_peer(None, lost.clone());
            Err(lost)
        }
    }
}

// ---------- home PC ----------

fn accept_connections(listener: TcpListener) {
    static HANDSHAKES: AtomicUsize = AtomicUsize::new(0);
    for stream in listener.incoming().flatten() {
        if HANDSHAKES.fetch_add(1, Ordering::SeqCst) >= MAX_HANDSHAKES {
            HANDSHAKES.fetch_sub(1, Ordering::SeqCst);
            continue; // dropping the stream closes it
        }
        // One thread each, so a slow or hostile client cannot block the others.
        thread::spawn(move || {
            let accepted = welcome(stream);
            HANDSHAKES.fetch_sub(1, Ordering::SeqCst);
            if let Some((peer, ip)) = accepted {
                handle(peer, ip);
            }
        });
    }
}

/// Checks the password of a new connection.
fn welcome(stream: TcpStream) -> Option<(Peer, IpAddr)> {
    static LAST_REJECTED: Mutex<Option<IpAddr>> = Mutex::new(None);
    let ip = stream.peer_addr().ok()?.ip();
    match Peer::accept(stream, &app().config().secret, &app().own_name()) {
        Ok(peer) => {
            *lock(&LAST_REJECTED) = None;
            Some((peer, ip))
        }
        Err(e) => {
            log!("rejected {ip}: {e}");
            if lock(&LAST_REJECTED).replace(ip) != Some(ip) {
                app().notify(Message::new(Text::Rejected).with(ip));
            }
            None
        }
    }
}

fn handle(peer: Peer, ip: IpAddr) {
    match peer.kind {
        Kind::Pull => {
            log!("pull request from {} ({ip})", peer.name);
            switching::answer_pull(peer);
        }
        Kind::Agent => {
            // an agent sends "name TAB version"
            let (name, version) = peer.name.split_once('\t').unwrap_or((&peer.name, "?"));
            log!("agent {name}, version {version}");
            let other = OtherPc {
                name: name.to_string(),
                ip: ip.to_string(),
            };
            *lock(&app().agent) = Some(peer);
            app().set_peer(Some(other), Text::NothingYet);
            let _ = ask(app(), "ping", ""); // tells the work PC that it was accepted
        }
    }
}

// ---------- work PC ----------

fn stay_connected_to_home() {
    loop {
        let problem = serve_home_once();
        app().set_peer(None, problem);
        thread::sleep(RECONNECT_AFTER);
    }
}

/// Runs one connection until it ends and returns why it ended.
fn serve_home_once() -> Message {
    let app = app();
    let config = app.config();
    let Some(stream) = dial(&config) else {
        return Message::new(Text::Unreachable).with(format!("{}:{}", config.server, config.port));
    };
    let ip = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let own_name = format!("{}\t{}", app.own_name(), env!("CARGO_PKG_VERSION"));
    let ended = link::serve(
        stream,
        &config.secret,
        &own_name,
        |name| {
            let other = OtherPc {
                name: name.to_string(),
                ip: ip.clone(),
            };
            app.set_peer(Some(other), Text::NothingYet)
        },
        |command, device| {
            *lock(&app.last_seen) = Instant::now();
            switching::execute(command, device).map_err(|e| e.encode())
        },
    );
    log!("connection to home PC ended: {ended:?}");
    Message::new(Text::Closed).with(ip)
}
