//! The protocol between the two PCs: one text line per message.
//!
//! 1. The work PC dials the home PC.
//! 2. Home sends a nonce: `<random> <home name>`.
//! 3. Work answers `<signature> TAB <kind> TAB <work name>`.
//!    - kind `agent`: stay connected and execute the commands of the home PC.
//!    - kind `pull`: one request, "give me the headset", answered once.
//! 4. For agents, home sends `<number> TAB <command> TAB <argument> TAB <signature>`
//!    and gets back `OK` or an error text.
//!
//! Signatures are HMAC-SHA256 with the shared secret and include the nonce, so
//! old messages cannot be replayed. The traffic is signed but NOT encrypted.
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const MAX_LINE: usize = 4096;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);
/// Home waits this long for a command: connecting a headset can be slow.
const COMMAND_LIMIT: Duration = Duration::from_secs(90);
/// Work PC gives up if the home PC is silent this long (it pings every 10 s).
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const PULL_LIMIT: Duration = Duration::from_secs(150);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sign(secret: &str, data: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key size");
    mac.update(data.as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// Compares in constant time.
fn verify(secret: &str, data: &str, signature: &str) -> bool {
    let expected = sign(secret, data);
    expected.len() == signature.len()
        && expected
            .bytes()
            .zip(signature.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// `OK` or the error on one line.
fn result_line(result: &Result<(), String>) -> String {
    match result {
        Ok(()) => "OK".into(),
        Err(e) => e.replace(['\r', '\n'], " "),
    }
}

fn parse_result(line: String) -> Result<(), String> {
    if line == "OK" {
        Ok(())
    } else {
        Err(line)
    }
}

/// A connection that sends and receives whole lines.
/// Uses a single socket handle: on Windows a cloned handle keeps its own timeout.
struct Lines {
    stream: BufReader<TcpStream>,
}

impl Lines {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_write_timeout(Some(HANDSHAKE_LIMIT))?;
        Ok(Lines {
            stream: BufReader::new(stream),
        })
    }

    fn send(&mut self, line: &str) -> io::Result<()> {
        self.stream.get_mut().write_all(format!("{line}\n").as_bytes())
    }

    /// Reads one line. `limit` is for the whole line, so a sender that trickles
    /// one byte at a time cannot keep us waiting.
    fn receive(&mut self, limit: Duration) -> io::Result<String> {
        let deadline = Instant::now() + limit;
        let mut line = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.stream.get_ref().set_read_timeout(Some(left))?;
            let chunk = self.stream.fill_buf()?;
            if chunk.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let end = chunk.iter().position(|&b| b == b'\n');
            let used = end.map_or(chunk.len(), |i| i + 1);
            line.extend_from_slice(&chunk[..end.unwrap_or(chunk.len())]);
            self.stream.consume(used);
            if line.len() > MAX_LINE {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if end.is_some() {
                return String::from_utf8(line).map_err(|_| io::ErrorKind::InvalidData.into());
            }
        }
    }

    /// Work side of step 3. Returns the nonce.
    fn say_hello(&mut self, secret: &str, kind: &str, name: &str) -> io::Result<String> {
        let nonce = self.receive(HANDSHAKE_LIMIT)?;
        let signature = sign(secret, &format!("hello\t{nonce}\t{kind}\t{name}"));
        self.send(&format!("{signature}\t{kind}\t{name}"))?;
        Ok(nonce)
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Agent,
    Pull,
}

/// Home side of one accepted, authenticated connection.
pub struct Peer {
    pub name: String,
    pub kind: Kind,
    lines: Lines,
    nonce: String,
    secret: String,
    counter: u64,
}

pub enum AskError {
    /// The other PC answered with an error. The connection is still fine.
    Remote(String),
    /// The connection is unusable.
    Lost(String),
}

impl Peer {
    pub fn accept(stream: TcpStream, secret: &str, own_name: &str) -> io::Result<Self> {
        let mut lines = Lines::new(stream)?;
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        let nonce = format!("{} {own_name}", hex(&random));
        lines.send(&nonce)?;

        let answer = lines.receive(HANDSHAKE_LIMIT)?;
        let (signature, rest) = answer.split_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        if !verify(secret, &format!("hello\t{nonce}\t{rest}"), signature) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let (kind, name) = rest.split_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        let kind = match kind {
            "agent" => Kind::Agent,
            "pull" => Kind::Pull,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        Ok(Peer {
            name: name.into(),
            kind,
            lines,
            nonce,
            secret: secret.into(),
            counter: 0,
        })
    }

    /// Answers a pull request.
    pub fn reply(&mut self, result: &Result<(), String>) -> io::Result<()> {
        self.lines.send(&result_line(result))
    }

    /// Sends one command to an agent and waits for its answer.
    pub fn ask(&mut self, command: &str, argument: &str) -> Result<(), AskError> {
        self.counter += 1;
        let data = format!("{}\t{command}\t{argument}", self.counter);
        let signature = sign(&self.secret, &format!("{data}\t{}", self.nonce));
        let answer = self
            .lines
            .send(&format!("{data}\t{signature}"))
            .and_then(|()| self.lines.receive(COMMAND_LIMIT))
            .map_err(|e| AskError::Lost(e.to_string()))?;
        parse_result(answer).map_err(AskError::Remote)
    }
}

/// Work side, agent: executes commands until the connection drops.
/// `connected` is called with the home PC's name after its first valid command.
pub fn serve(
    stream: TcpStream,
    secret: &str,
    own_name: &str,
    connected: impl FnOnce(&str),
    mut execute: impl FnMut(&str, &str) -> Result<(), String>,
) -> io::Result<()> {
    let mut lines = Lines::new(stream)?;
    let nonce = lines.say_hello(secret, "agent", own_name)?;
    let mut connected = Some(connected);
    let mut last_number = 0;
    loop {
        let line = lines.receive(SILENCE_LIMIT)?;
        let (data, signature) = line.rsplit_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        if !verify(secret, &format!("{data}\t{nonce}"), signature) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut parts = data.splitn(3, '\t');
        let (Some(number), Some(command), Some(argument)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let number: u64 = number.parse().map_err(|_| io::ErrorKind::InvalidData)?;
        if number <= last_number {
            return Err(io::ErrorKind::InvalidData.into());
        }
        last_number = number;
        if let Some(notify) = connected.take() {
            notify(nonce.split_once(' ').map_or("", |(_, name)| name));
        }
        lines.send(&result_line(&execute(command, argument)))?;
    }
}

/// Work side, pull: asks the home PC to hand the headset over.
/// The outer error is the network, the inner one is the home PC's answer.
pub fn pull(stream: TcpStream, secret: &str, own_name: &str) -> io::Result<Result<(), String>> {
    let mut lines = Lines::new(stream)?;
    lines.say_hello(secret, "pull", own_name)?;
    lines.receive(PULL_LIMIT).map(parse_result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn listen() -> (TcpListener, std::net::SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        (listener, address)
    }

    fn pair(work_secret: &'static str) -> io::Result<Peer> {
        let (listener, address) = listen();
        thread::spawn(move || {
            let stream = TcpStream::connect(address).unwrap();
            let connected = |name: &str| assert_eq!(name, "HOME-PC");
            let _ = serve(
                stream,
                work_secret,
                "WORK-PC",
                connected,
                |command, argument| match command {
                    "connect" => Err(format!("no device {argument}")),
                    _ => Ok(()),
                },
            );
        });
        Peer::accept(listener.accept()?.0, "secret", "HOME-PC")
    }

    #[test]
    fn commands_and_errors() {
        let mut peer = pair("secret").unwrap();
        assert_eq!((peer.name.as_str(), peer.kind), ("WORK-PC", Kind::Agent));
        assert!(peer.ask("ping", "").is_ok());
        assert!(matches!(peer.ask("connect", "My Buds"), Err(AskError::Remote(e)) if e == "no device My Buds"));
        assert!(peer.ask("release", "My Buds").is_ok());
    }

    #[test]
    fn pull_request_gets_the_answer() {
        let (listener, address) = listen();
        let work = thread::spawn(move || pull(TcpStream::connect(address).unwrap(), "secret", "WORK-PC").unwrap());
        let mut peer = Peer::accept(listener.accept().unwrap().0, "secret", "HOME-PC").unwrap();
        assert_eq!(peer.kind, Kind::Pull);
        peer.reply(&Err("busy".into())).unwrap();
        assert_eq!(work.join().unwrap(), Err("busy".to_string()));
    }

    #[test]
    fn wrong_secret_is_rejected() {
        assert!(pair("other").is_err());
    }

    #[test]
    fn trickling_sender_hits_the_deadline() {
        let (listener, address) = listen();
        thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            while stream.write_all(b"x").is_ok() {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let mut lines = Lines::new(listener.accept().unwrap().0).unwrap();
        let error = lines.receive(Duration::from_millis(200)).unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
    }

    #[test]
    fn oversized_line_is_rejected() {
        let (listener, address) = listen();
        thread::spawn(move || TcpStream::connect(address).unwrap().write_all(&[b'x'; MAX_LINE * 2]));
        let mut lines = Lines::new(listener.accept().unwrap().0).unwrap();
        assert_eq!(
            lines.receive(HANDSHAKE_LIMIT).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
