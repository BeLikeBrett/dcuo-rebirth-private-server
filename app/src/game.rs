//! Finds the player's own installed game, checks its version and starts it against a private server.
//! Game files are only ever read.
use sha2::{Digest, Sha256};
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::{fs, io};
use crate::locate::exe;
#[cfg(not(windows))]
use crate::locate::{libraries, steam_roots};

const APP_ID: &str = "24200";
/// Fingerprints of the patches the private server has been tested with: October 1 and December 1, 2026.
const SUPPORTED: [&str; 2] = ["a5a14396497bd05336e0", "5138121473841e2edd43"];

/// Where a server on this computer takes commands from the in-game developer menu.
const MENU: &str = "127.0.0.1:20790";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Build {
    Supported,
    /// Not tested with the server, but its messages have the numbers we know.
    Other,
    /// A patch with new message numbers: neither the server nor the recorder can deal with it yet.
    Unknown,
}

pub fn build(game: &Path) -> io::Result<Build> {
    let exe = fs::read(exe(game))?;
    Ok(if is_tested(&exe) { Build::Supported } else if crate::clean::Numbering::of(&exe).is_some() { Build::Other } else { Build::Unknown })
}

pub fn is_tested(exe: &[u8]) -> bool {
    let hex: String = Sha256::digest(exe).iter().map(|b| format!("{b:02x}")).collect();
    SUPPORTED.iter().any(|s| hex.starts_with(s))
}

pub struct Launch<'a> {
    pub game: &'a Path,
    pub host: &'a str,
    pub ports: (u16, u16),
    pub session: &'a str,
}

impl Launch<'_> {
    fn args(&self) -> Vec<String> {
        vec![
            "-installed".into(),
            "-language=en_US".into(),
            "-sessiontype=31".into(),
            format!("-sessionid={}", self.session),
            // The crash reporter would otherwise call the official one.
            "-recapserverip=127.0.0.1".into(),
            format!("-loginserver={}:{}-{}", self.host, self.ports.0, self.ports.1),
            "-STEAM_ENABLED".into(),
        ]
    }

    pub fn start(&self) -> io::Result<Child> {
        let exe = crate::play::prepare(&exe(self.game))?;
        let mut command = self.command(&exe)?;
        if matches!(self.host, "127.0.0.1" | "localhost") {
            command.env("DCUO_MENU", MENU);
        }
        // Wine calls the whole computer "Z:".
        if let Some(file) = crate::pad::file() {
            command.env("DCUO_PAD", format!("{}{}", if cfg!(windows) { "" } else { "Z:" }, file.display()));
        }
        command.args(self.args())
            .current_dir(exe.parent().unwrap_or(self.game))
            .env("SteamAppId", APP_ID)
            .env("SteamGameId", APP_ID)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn()
    }

    #[cfg(windows)]
    fn command(&self, exe: &Path) -> io::Result<Command> {
        Ok(Command::new(exe))
    }

    #[cfg(not(windows))]
    fn command(&self, exe: &Path) -> io::Result<Command> {
        let missing = |what: &str| io::Error::new(io::ErrorKind::NotFound, what.to_owned());
        let proton = proton().ok_or_else(|| missing("Proton isn't installed. In Steam, install \"Proton Experimental\"."))?;
        let steam = steam_roots().into_iter().next().ok_or_else(|| missing("Steam isn't installed."))?;
        let library = self.game.ancestors().nth(2).ok_or_else(|| missing("The game isn't in a Steam library."))?;
        let prefix = library.join("compatdata").join(APP_ID);
        if !prefix.is_dir() {
            return Err(missing("Start the game once from Steam first, so Steam can set it up."));
        }
        let mut command = Command::new(proton);
        command.arg("run").arg(exe)
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam)
            .env("STEAM_COMPAT_DATA_PATH", prefix)
            // Lets PlayStation controllers show up as the Xbox type the game understands.
            .env("PROTON_DISABLE_HIDRAW", "0x054C/0x05C4,0x054C/0x09CC,0x054C/0x0BA0,0x054C/0x0CE6,0x054C/0x0DF2")
            // Wine has its own controller library and has to be told to use the one beside the game (see play.rs).
            .env("WINEDLLOVERRIDES", std::env::var("WINEDLLOVERRIDES").into_iter().chain(["xinput1_3=n,b".into()]).collect::<Vec<String>>().join(";"));
        Ok(command)
    }
}

/// Proton Experimental if present, else the newest-looking official Proton.
#[cfg(not(windows))]
fn proton() -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = libraries().iter()
        .filter_map(|l| fs::read_dir(l.join("steamapps/common")).ok())
        .flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("Proton"))
        .map(|e| e.path().join("proton")).filter(|p| p.is_file())
        .collect();
    found.sort();
    found.iter().find(|p| p.to_string_lossy().contains("Experimental")).or(found.last()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_line_only_names_the_private_server() {
        let l = Launch { game: Path::new("/g"), host: "10.0.0.5", ports: (7775, 7778), session: "ABCDEFGHJKLMNPQR" };
        let line = l.args().join(" ");
        assert!(line.contains("-loginserver=10.0.0.5:7775-7778"));
        assert!(line.contains("-recapserverip=127.0.0.1"));
        assert!(!line.to_lowercase().contains("daybreak"));
    }
}
