//! Authenticated line protocol. The work PC dials out to the home PC,
//! then the home PC sends commands over that connection.
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn mac(secret: &str, data: &str) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key size");
    m.update(data.as_bytes());
    m
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sign(secret: &str, data: &str) -> String {
    hex(&mac(secret, data).finalize().into_bytes())
}

fn verify(secret: &str, data: &str, signature: &str) -> bool {
    // compare in constant time
    let expected = sign(secret, data);
    expected.len() == signature.len()
        && expected.bytes().zip(signature.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

struct Lines {
    // A single socket handle: on Windows, a timeout set on a cloned handle
    // does not apply to the original one.
    stream: BufReader<TcpStream>,
}

impl Lines {
    fn new(stream: TcpStream, timeout: u64) -> io::Result<Self> {
        stream.set_read_timeout(Some(Duration::from_secs(timeout)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        Ok(Lines { stream: BufReader::new(stream) })
    }

    fn send(&mut self, line: &str) -> io::Result<()> {
        self.stream.get_mut().write_all(format!("{line}\n").as_bytes())
    }

    fn send_result(&mut self, result: Result<(), String>) -> io::Result<()> {
        match result {
            Ok(()) => self.send("OK"),
            Err(e) => self.send(&e.replace(['\r', '\n'], " ")),
        }
    }

    fn hello(&mut self, secret: &str, kind: &str, name: &str) -> io::Result<String> {
        let nonce = self.recv()?;
        let signature = sign(secret, &format!("hello\t{nonce}\t{kind}\t{name}"));
        self.send(&format!("{signature}\t{kind}\t{name}"))?;
        Ok(nonce)
    }

    fn recv(&mut self) -> io::Result<String> {
        let mut line = String::new();
        (&mut self.stream).take(4096).read_line(&mut line)?;
        if !line.ends_with('\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        line.pop();
        Ok(line)
    }
}

/// Home PC side.
pub struct Server {
    /// Computer name the work PC reported.
    pub name: String,
    /// True for a one-off "give me the headphones" request from the work PC.
    pub pull: bool,
    lines: Lines,
    nonce: String,
    secret: String,
    counter: u64,
}

pub enum AskError {
    /// The other PC answered with an error; the connection is still fine.
    Remote(String),
    Lost(String),
}

impl Server {
    pub fn accept(stream: TcpStream, secret: &str, own_name: &str) -> io::Result<Self> {
        let mut lines = Lines::new(stream, 5)?;
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        // Random part plus our name: every later signature covers both.
        let nonce = format!("{} {own_name}", hex(&random));
        lines.send(&nonce)?;
        let answer = lines.recv()?;
        let (signature, rest) = answer.split_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        let (kind, name) = rest.split_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        if !verify(secret, &format!("hello\t{nonce}\t{rest}"), signature) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        lines.stream.get_ref().set_read_timeout(Some(Duration::from_secs(90)))?;
        Ok(Server { name: name.into(), pull: kind == "pull", lines, nonce, secret: secret.into(), counter: 0 })
    }

    /// Answer a pull request.
    pub fn reply(&mut self, result: Result<(), String>) -> io::Result<()> {
        self.lines.send_result(result)
    }

    pub fn ask(&mut self, command: &str, argument: &str) -> Result<(), AskError> {
        self.counter += 1;
        let data = format!("{}\t{command}\t{argument}", self.counter);
        let signature = sign(&self.secret, &format!("{data}\t{}", self.nonce));
        self.lines.send(&format!("{data}\t{signature}")).map_err(|e| AskError::Lost(format!("send: {e}")))?;
        match self.lines.recv() {
            Ok(reply) if reply == "OK" => Ok(()),
            Ok(reply) => Err(AskError::Remote(reply)),
            Err(e) => Err(AskError::Lost(format!("receive: {e}"))),
        }
    }
}

/// Work PC side: runs until the connection drops.
pub fn serve(
    stream: TcpStream,
    secret: &str,
    own_name: &str,
    connected: impl FnOnce(&str),
    mut execute: impl FnMut(&str, &str) -> Result<(), String>,
) -> io::Result<()> {
    let mut lines = Lines::new(stream, 30)?;
    let nonce = lines.hello(secret, "agent", own_name)?;
    let mut connected = Some(connected);
    let mut last = 0u64;
    loop {
        let line = lines.recv()?;
        let (data, signature) = line.rsplit_once('\t').ok_or(io::ErrorKind::InvalidData)?;
        if !verify(secret, &format!("{data}\t{nonce}"), signature) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let parts: Vec<&str> = data.splitn(3, '\t').collect();
        let number: u64 = parts[0].parse().map_err(|_| io::ErrorKind::InvalidData)?;
        if parts.len() != 3 || number <= last {
            return Err(io::ErrorKind::InvalidData.into());
        }
        last = number;
        if let Some(f) = connected.take() {
            f(nonce.split_once(' ').map_or("", |(_, name)| name));
        }
        lines.send_result(execute(parts[1], parts[2]))?;
    }
}

/// Work PC side: ask the home PC to hand the headphones over.
pub fn pull(stream: TcpStream, secret: &str, own_name: &str) -> io::Result<Result<(), String>> {
    let mut lines = Lines::new(stream, 150)?;
    lines.hello(secret, "pull", own_name)?;
    let reply = lines.recv()?;
    Ok(if reply == "OK" { Ok(()) } else { Err(reply) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn pair(client_secret: &'static str) -> io::Result<Server> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        thread::spawn(move || {
            let stream = TcpStream::connect(address).unwrap();
            let _ = serve(stream, client_secret, "WORK-PC", |name| assert_eq!(name, "HOME-PC"), |command, argument| match command {
                "connect" => Err(format!("no device {argument}")),
                _ => Ok(()),
            });
        });
        Server::accept(listener.accept()?.0, "secret", "HOME-PC")
    }

    #[test]
    fn commands_and_errors() {
        let mut server = pair("secret").unwrap();
        assert_eq!(server.name, "WORK-PC");
        assert!(server.ask("ping", "").is_ok());
        assert!(matches!(server.ask("connect", "My Buds"), Err(AskError::Remote(e)) if e == "no device My Buds"));
        assert!(server.ask("release", "My Buds").is_ok());
    }

    #[test]
    fn pull_request_gets_the_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = thread::spawn(move || pull(TcpStream::connect(address).unwrap(), "secret", "WORK-PC").unwrap());
        let mut server = Server::accept(listener.accept().unwrap().0, "secret", "HOME-PC").unwrap();
        assert!(server.pull);
        server.reply(Err("busy".into())).unwrap();
        assert_eq!(client.join().unwrap(), Err("busy".to_string()));
    }

    #[test]
    fn wrong_secret_is_rejected() {
        assert!(pair("other").is_err());
    }
}
