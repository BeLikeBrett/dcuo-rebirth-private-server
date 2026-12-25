//! Saved settings: servers, the game folder and this player's key.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::{env, fs, io};

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Server {
    pub name: String,
    pub host: String,
    pub first_port: u16,
    pub last_port: u16,
}

/// The buttons the game shows for a controller.
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Prompts {
    /// Those of the controller in use.
    #[default]
    Automatic,
    Ps5,
    Ps4,
    Xbox,
    Keyboard,
}

impl Prompts {
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Ps5 => "ps5",
            Self::Ps4 => "ps4",
            Self::Xbox => "xbox",
            Self::Keyboard => "keyboard",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub servers: Vec<Server>,
    pub selected: usize,
    pub game: Option<PathBuf>,
    /// 16 characters sent as the session id. Private servers can tell players apart by it.
    pub player_key: String,
    /// Let other computers at home join the server on this one.
    pub lan: bool,
    pub full_screen: bool,
    pub maximized: bool,
    /// The window as it was last time.
    #[serde(rename = "window")]
    pub size: [f32; 2],
    pub prompts: Prompts,
    /// The game starts in full screen, on a display of its own where that is possible.
    pub own_screen: bool,
    /// The Proton version the player picked, by the name of its folder. Linux only, like the next two.
    pub proton: Option<String>,
    pub wayland: bool,
    /// Launch options as in Steam (see proton::Flags).
    pub flags: String,
    /// The lights behind the logo move.
    pub motion: bool,
    /// Ask GitHub for a newer version when the app opens.
    pub updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            servers: vec![Server::new("Your PC", "127.0.0.1")],
            selected: 0,
            game: None,
            player_key: new_key(),
            lan: false,
            full_screen: false,
            maximized: false,
            size: crate::SIZE,
            prompts: Prompts::Automatic,
            own_screen: true,
            proton: None,
            wayland: false,
            flags: String::new(),
            motion: true,
            updates: true,
        }
    }
}

impl Server {
    pub fn new(name: &str, host: &str) -> Self {
        Self { name: name.into(), host: host.into(), first_port: 7775, last_port: 7778 }
    }

    pub fn is_here(&self) -> bool {
        self.host == "127.0.0.1" || self.host == "localhost"
    }

    /// Reads `host`, `host:port` or `host:first-last`.
    pub fn parse(name: &str, address: &str) -> Result<Self, &'static str> {
        let address = address.trim();
        let (host, ports) = address.rsplit_once(':').unwrap_or((address, "7775-7778"));
        // The address goes on the game's command line, so only plain host names pass.
        if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) || host.starts_with('-') {
            return Err("That address doesn't look right. Use something like 192.168.1.20 or play.example.com.");
        }
        let (first, last) = ports.split_once('-').unwrap_or((ports, ports));
        let port = |p: &str| p.parse::<u16>().ok().filter(|&p| p > 0).ok_or("The port must be a number from 1 to 65535.");
        let (first_port, last_port) = (port(first)?, port(last)?);
        if last_port < first_port || last_port - first_port > 16 {
            return Err("The last port must be at most 16 above the first.");
        }
        let name = if name.trim().is_empty() { host } else { name.trim() };
        Ok(Self { name: name.into(), host: host.into(), first_port, last_port })
    }
}

fn new_key() -> String {
    const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).expect("the system has no source of randomness");
    raw.iter().map(|b| LETTERS[(b & 31) as usize] as char).collect()
}

/// Where settings and characters are kept.
pub fn folder() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))
    };
    Some(base?.join("dcuo-rebirth"))
}

fn path() -> Option<PathBuf> {
    Some(folder()?.join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let saved = path().and_then(|p| fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Self>(&b).ok());
        let mut s = saved.unwrap_or_default();
        if s.servers.is_empty() {
            s.servers = Self::default().servers;
        }
        s.selected = s.selected.min(s.servers.len() - 1);
        s
    }

    pub fn save(&self) -> io::Result<()> {
        let path = path().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no settings folder"))?;
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        // Write beside it first, so a crash never leaves half a file.
        let temp = path.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        #[cfg(unix)]
        fs::set_permissions(&temp, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        fs::rename(temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(Server::parse("", "10.0.0.2").unwrap(), Server::new("10.0.0.2", "10.0.0.2"));
        let s = Server::parse("Home", "play.example.com:9000-9003").unwrap();
        assert_eq!((s.first_port, s.last_port, s.name.as_str()), (9000, 9003, "Home"));
        for bad in ["", "a b", "x -sessionid=1", "-x", "h:0", "h:9-1", "h:abc", "h:1-900"] {
            assert!(Server::parse("n", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_are_long_and_different() {
        let (a, b) = (new_key(), new_key());
        assert!(a.len() == 16 && a != b);
    }
}
