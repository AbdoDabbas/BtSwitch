//! Reading and writing `config.ini`.
use crate::i18n::Language;
use std::path::Path;
use std::{fs, io};

pub const DEFAULT_PORT: u16 = 48555;
pub const MIN_SECRET_CHARS: usize = 8;
const MAX_NAME_CHARS: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Name of this PC, shown on the other one. Empty: the Windows computer name.
    pub name: String,
    /// `None`: follow the language of Windows.
    pub language: Option<Language>,
    /// Name of the headset as Windows shows it.
    pub device: String,
    /// Address of the home PC. Empty on the home PC itself.
    pub server: String,
    pub port: u16,
    /// Shared password of the two PCs.
    pub secret: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            name: String::new(),
            language: None,
            device: String::new(),
            server: String::new(),
            port: DEFAULT_PORT,
            secret: String::new(),
        }
    }
}

impl Config {
    pub fn is_home(&self) -> bool {
        self.server.is_empty()
    }

    /// False until the user has chosen a password: no networking before that.
    pub fn is_ready(&self) -> bool {
        self.secret.chars().count() >= MIN_SECRET_CHARS
    }

    fn parse(text: &str) -> Self {
        let mut config = Config::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().to_string();
            match key.trim() {
                "name" => config.name = clean_name(&value),
                "language" => config.language = Language::from_code(&value),
                "device" => config.device = value,
                "server" => config.server = value,
                "port" => config.port = value.parse().unwrap_or(DEFAULT_PORT),
                "secret" => config.secret = value,
                _ => {}
            }
        }
        config
    }

    fn to_text(&self) -> String {
        format!(
            "# These values can be changed in the BtSwitch window\r\n\
             name={}\r\nlanguage={}\r\ndevice={}\r\nserver={}\r\nport={}\r\nsecret={}\r\n",
            self.name,
            self.language.map_or("", Language::code),
            self.device,
            self.server,
            self.port,
            self.secret
        )
    }

    /// A missing file gives the defaults (first run).
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(Config::parse(&text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes a temporary file first, so a crash cannot leave half a config.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, self.to_text())?;
        fs::rename(&temporary, path)
    }
}

/// A PC name travels in the protocol: no tabs or line breaks, not too long.
pub fn clean_name(name: &str) -> String {
    let short: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
    short.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_text_reads_back() {
        let config = Config {
            name: "Office laptop".into(),
            language: Some(Language::Turkish),
            device: "My  Buds".into(),
            server: "10.0.0.2".into(),
            port: 5000,
            secret: "a=b c d e".into(),
        };
        assert_eq!(Config::parse(&config.to_text()), config);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  my\tlaptop\n "), "mylaptop");
        assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME_CHARS);
    }

    #[test]
    fn bad_port_falls_back_to_default() {
        assert_eq!(Config::parse("port=abc").port, DEFAULT_PORT);
    }
}
