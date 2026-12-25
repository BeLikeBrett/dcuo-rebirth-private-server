//! Finds the player's own installed game, checks its version and starts it against a private server.
//! Game files are only ever read.
use std::path::Path;
#[cfg(not(windows))]
use std::ffi::OsString;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};
use std::{fs, io};
use recorder::locate::exe;
#[cfg(not(windows))]
use recorder::locate::steam_roots;

const APP_ID: &str = "24200";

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
    Ok(if recorder::session::is_tested(&exe) { Build::Supported } else if recorder::clean::Numbering::of(&exe).is_some() { Build::Other } else { Build::Unknown })
}

pub struct Launch<'a> {
    pub game: &'a Path,
    pub host: &'a str,
    pub ports: (u16, u16),
    pub session: &'a str,
    /// The size of the player's screen in pixels, to start the game in full screen on a display of its own (see `own_screen`).
    #[cfg_attr(windows, allow(dead_code))]
    pub screen: Option<(u32, u32)>,
    /// What runs it on Linux, and how.
    #[cfg(not(windows))]
    pub proton: Option<&'a crate::proton::Proton>,
    #[cfg(not(windows))]
    pub wayland: bool,
    #[cfg(not(windows))]
    pub flags: crate::proton::Flags,
}

/// Linux desktops move, resize and overlap windows as they like, and this game copes with none of it: the picture is cut
/// off, the pointer slips onto another monitor, and the camera jumps when it comes back. Gamescope, made for the Steam
/// Deck, gives it a screen of its own that behaves like a single monitor.
#[cfg(not(windows))]
pub fn own_screen() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|folder| folder.join("gamescope")).find(|p| p.is_file())
}

/// Windows already does what the game expects.
#[cfg(windows)]
pub fn own_screen() -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(windows))]
fn screen_args((wide, high): (u32, u32)) -> Vec<String> {
    let mut args = vec!["-f".to_owned()];
    for (size, names) in [(wide, ["-W", "-w"]), (high, ["-H", "-h"])] {
        args.extend(names.into_iter().flat_map(|name| [name.to_owned(), size.to_string()]));
    }
    args.push("--".into());
    args
}

/// The game while it is open.
pub struct Running {
    child: Child,
    #[cfg(target_os = "linux")]
    watch: Watch,
}

impl Running {
    /// The game itself has shown up, not only what starts it.
    pub fn is_up(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.watch.seen.is_some();
        #[cfg(not(target_os = "linux"))]
        true
    }

    /// Ends it now, whatever it is doing.
    pub fn stop(&mut self) {
        // Wine puts the game in a group of its own, apart from what Proton started.
        #[cfg(target_os = "linux")]
        for id in find(&self.watch.mark).chain([-(self.child.id() as i32)]) {
            unsafe { libc::kill(id, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn has_ended(&mut self) -> bool {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return true;
        }
        #[cfg(target_os = "linux")]
        if self.watch.is_over() {
            // The game is gone, but what Proton started around it sometimes hangs and would never end.
            self.stop();
            return true;
        }
        false
    }
}

/// Looks now and then whether the game itself is still there, not only Proton.
#[cfg(target_os = "linux")]
struct Watch {
    mark: String,
    looked: Instant,
    /// When it was last there. Nothing until it has shown up once.
    seen: Option<Instant>,
}

#[cfg(target_os = "linux")]
impl Watch {
    const EVERY: Duration = Duration::from_secs(2);
    const PATIENCE: Duration = Duration::from_secs(7);

    fn is_over(&mut self) -> bool {
        if self.looked.elapsed() < Self::EVERY {
            return false;
        }
        self.looked = Instant::now();
        if find(&self.mark).next().is_some() {
            self.seen = Some(self.looked);
        }
        self.seen.is_some_and(|t| t.elapsed() > Self::PATIENCE)
    }
}

/// What a game is told, so that it can be told from others: "DCUO_START=..." among its environment.
#[cfg(target_os = "linux")]
const MARK: &str = "DCUO_START";

/// The DCUO that was started with this mark.
#[cfg(target_os = "linux")]
fn find(mark: &str) -> impl Iterator<Item = i32> {
    let mark = format!("{MARK}={mark}").into_bytes();
    fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(move |e| {
        let id = e.file_name().to_str()?.parse().ok()?;
        let name = fs::read_to_string(e.path().join("comm")).ok()?;
        let ours = || fs::read(e.path().join("environ")).is_ok_and(|all| all.split(|b| *b == 0).any(|one| one == mark));
        (name.trim_end().eq_ignore_ascii_case("DCGAME.EXE") && ours()).then_some(id)
    })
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

    pub fn start(&self) -> io::Result<Running> {
        let exe = crate::play::prepare(&exe(self.game))?;
        let mut command = self.command(&exe)?;
        if matches!(self.host, "127.0.0.1" | "localhost") {
            command.env("DCUO_MENU", MENU);
        }
        // Wine calls the whole computer "Z:".
        if let Some(file) = crate::pad::file() {
            command.env("DCUO_PAD", format!("{}{}", if cfg!(windows) { "" } else { "Z:" }, file.display()));
        }
        #[cfg(target_os = "linux")]
        if let Some(file) = crate::feed::path() {
            command.env("DCUO_FEED", format!("Z:{}", file.display()));
        }
        command.args(self.args());
        #[cfg(not(windows))]
        command.args(&self.flags.after);
        command
            .current_dir(exe.parent().unwrap_or(self.game))
            .env("SteamAppId", APP_ID)
            .env("SteamGameId", APP_ID)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // A group of its own, so all of it can be ended together.
        #[cfg(target_os = "linux")]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(target_os = "linux")]
        let mark = format!("{}-{}", std::process::id(), std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_millis()));
        #[cfg(target_os = "linux")]
        command.env(MARK, &mark);
        Ok(Running {
            child: command.spawn()?,
            #[cfg(target_os = "linux")]
            watch: Watch { mark, looked: Instant::now(), seen: None },
        })
    }

    #[cfg(windows)]
    fn command(&self, exe: &Path) -> io::Result<Command> {
        Ok(Command::new(exe))
    }

    #[cfg(not(windows))]
    fn command(&self, exe: &Path) -> io::Result<Command> {
        let missing = |what: &str| io::Error::new(io::ErrorKind::NotFound, what.to_owned());
        let proton = self.proton.ok_or_else(|| missing("Proton isn't installed. In Steam, install \"Proton Experimental\"."))?;
        let steam = steam_roots().into_iter().next().ok_or_else(|| missing("Steam isn't installed."))?;
        let library = self.game.ancestors().nth(2).ok_or_else(|| missing("The game isn't in a Steam library."))?;
        let prefix = library.join("compatdata").join(APP_ID);
        if !prefix.is_dir() {
            return Err(missing("Start the game once from Steam first, so Steam can set it up."));
        }
        let wayland = self.wayland && proton.wayland;
        // A game that is on Wayland itself asks for full screen by itself, and is given it.
        let own = self.screen.filter(|_| !wayland).zip(own_screen());
        let mut line: Vec<OsString> = own.into_iter().flat_map(|(size, gamescope)| std::iter::once(gamescope.into_os_string()).chain(screen_args(size).into_iter().map(Into::into))).collect();
        line.extend(self.flags.before.iter().map(Into::into));
        line.push(proton.script.clone().into());
        let mut command = Command::new(&line[0]);
        command.args(&line[1..]);
        if wayland {
            command.env("PROTON_ENABLE_WAYLAND", "1");
        }
        command.envs(self.flags.env.iter().map(|(name, value)| (name, value)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_line_only_names_the_private_server() {
        let l = Launch { game: Path::new("/g"), host: "10.0.0.5", ports: (7775, 7778), session: "ABCDEFGHJKLMNPQR", screen: None,
            #[cfg(not(windows))] proton: None, #[cfg(not(windows))] wayland: false, #[cfg(not(windows))] flags: Default::default() };
        let line = l.args().join(" ");
        assert!(line.contains("-loginserver=10.0.0.5:7775-7778"));
        assert!(line.contains("-recapserverip=127.0.0.1"));
        assert!(!line.to_lowercase().contains("daybreak"));
    }

    #[test]
    #[cfg(not(windows))]
    fn the_games_own_screen_is_as_big_as_the_real_one() {
        assert_eq!(screen_args((2560, 1440)).join(" "), "-f -W 2560 -w 2560 -H 1440 -h 1440 --");
    }
}
