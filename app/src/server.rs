//! The private server on this computer: starting, watching and stopping it, and its characters.
//!
//! The server is the program `dcuo-server` in the `server` folder beside this one, with everything it knows about the
//! game as files in `server/world`. It ends by itself when this program does, because it watches the pipe it was
//! started with.
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::{env, fs};

const KEPT_LINES: usize = 400;

/// A character and where it was left, as `dcuo-server characters` tells it.
#[derive(Clone, Default, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Character {
    pub slot: i64,
    pub name: String,
    pub level: u32,
    pub power: String,
    pub weapon: String,
    pub movement: String,
    pub mentor: String,
    pub place: String,
    pub health: u64,
    pub power_pool: u64,
    pub cash: u64,
    pub mission: String,
    pub step: String,
    /// "Hero" or "Villain".
    pub team: String,
    /// How far it is into its level, and how much the level takes.
    pub xp: [u64; 2],
    pub skill_points: u64,
    /// What is on its bar, and the missions it finished.
    pub abilities: Vec<String>,
    pub finished: Vec<String>,
    /// The dev menu changed it, and it can go back to how it was.
    pub testing: bool,
    /// The one played last.
    pub last: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    /// As it was before the dev menu.
    Normal,
    StartOver,
    Copy,
    Delete,
}

/// Something that happened, in plain words, and when.
#[derive(Clone, PartialEq, Debug)]
pub struct News {
    pub time: String,
    pub text: String,
}

#[derive(Default)]
struct Output {
    lines: VecDeque<String>,
    news: VecDeque<News>,
    ready: bool,
    /// The last thing it said to whoever started it. What it only writes down is not that.
    last: Option<String>,
}

impl Output {
    /// `said`: the line is for whoever started the server. The rest is what it writes down while it works.
    fn add(&mut self, line: &str, said: bool) {
        if line == "READY" {
            self.ready = true;
        } else if let Some((time, text)) = line.strip_prefix("NEWS ").and_then(|l| l.split_once(' ')) {
            if self.news.len() == KEPT_LINES {
                self.news.pop_front();
            }
            self.news.push_back(News { time: time.into(), text: text.into() });
        } else if !line.is_empty() {
            if self.lines.len() == KEPT_LINES {
                self.lines.pop_front();
            }
            self.lines.push_back(line.into());
            if said {
                self.last = Some(line.into());
            }
        }
    }
}

pub struct Running {
    child: Child,
    output: Arc<Mutex<Output>>,
}

/// The server's program, as it is called on this system.
pub const PROGRAM: &str = if cfg!(windows) { "dcuo-server.exe" } else { "dcuo-server" };

/// The folder with the server: beside this program, or DCUO_SERVER_DIR for people working on it.
pub fn folder() -> Option<PathBuf> {
    let beside = env::current_exe().ok().and_then(|p| Some(p.parent()?.join("server")));
    env::var_os("DCUO_SERVER_DIR").map(PathBuf::from).into_iter().chain(beside).find(|d| d.join(PROGRAM).is_file() && d.join("world").is_dir())
}

/// Characters are kept with the settings, so a new download doesn't lose them.
pub fn players() -> io::Result<PathBuf> {
    let base = crate::settings::folder().ok_or_else(|| io::Error::other("no folder for saved characters"))?;
    fs::create_dir_all(&base)?;
    Ok(base.join("players.sqlite3"))
}

fn command(args: &[&str]) -> io::Result<Command> {
    let server = folder().ok_or_else(|| io::Error::other("The server folder is missing. Unpack the whole download and open the program from there."))?;
    let mut command = Command::new(server.join(PROGRAM));
    command.args(args).arg("--players").arg(players()?).arg("--world").arg(server.join("world")).current_dir(&server);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    Ok(command)
}

fn run(args: &[&str]) -> io::Result<String> {
    let done = command(args)?.stdin(Stdio::null()).output()?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let text = String::from_utf8_lossy(&done.stderr).into_owned();
    Err(io::Error::other(text.lines().last().unwrap_or("the server program failed").to_owned()))
}

pub fn characters() -> io::Result<Vec<Character>> {
    Ok(serde_json::from_str(run(&["characters"])?.trim())?)
}

/// Changes a character that isn't being played, and lists them all again.
pub fn change(slot: i64, change: Change) -> io::Result<Vec<Character>> {
    let slot = slot.to_string();
    let args: &[&str] = match change {
        Change::Normal => &["characters", "normal", &slot],
        Change::StartOver => &["characters", "restart", &slot],
        Change::Copy => &["characters", "copy", &slot],
        Change::Delete => &["characters", "delete", &slot],
    };
    Ok(serde_json::from_str(run(args)?.trim())?)
}

impl Running {
    pub fn start(game_exe: &Path, lan: bool, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let mut command = command(if lan { &["up", "--lan"] } else { &["up"] })?;
        let mut child = command.env("DCUO_GAME_EXE", game_exe)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let output = Arc::new(Mutex::new(Output::default()));
        let wake = Arc::new(wake);
        let pipes: [Option<Box<dyn Read + Send>>; 2] = [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
        for (from, said) in pipes.into_iter().zip([true, false]).filter_map(|(from, said)| Some((from?, said))) {
            let (to, wake) = (output.clone(), wake.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(from).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                    let Ok(mut out) = to.lock() else { return };
                    out.add(&line, said);
                    drop(out);
                    if line == "READY" || line.starts_with("NEWS ") {
                        wake();
                    }
                }
                wake();
            });
        }
        Ok(Self { child, output })
    }

    pub fn ready(&self) -> bool {
        self.output.lock().is_ok_and(|o| o.ready)
    }

    pub fn log(&self) -> String {
        self.output.lock().map(|o| o.lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }

    pub fn news(&self) -> Vec<News> {
        self.output.lock().map(|o| o.news.iter().cloned().collect()).unwrap_or_default()
    }

    /// Why it ended, once it has: empty when it didn't say.
    pub fn ended(&mut self) -> Option<String> {
        self.child.try_wait().ok().flatten()?;
        Some(self.output.lock().ok().and_then(|o| o.last.clone()).unwrap_or_default())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Closing its input asks it to stop, along with the processes it started.
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_it_says_is_a_reason() {
        let mut out = Output::default();
        out.add("    door: PLAYROOMS/MPYR0107/MPYR0107 -> METROPOLIS/MMET101/MMET101", false);
        assert_eq!(out.last, None);
        out.add("Another server is already running on this PC.", true);
        out.add("    mission: The Awakening", false);
        assert_eq!(out.last.as_deref(), Some("Another server is already running on this PC."));
    }

    #[test]
    fn news_and_the_rest_are_kept_apart() {
        let mut out = Output::default();
        for line in ["NEWS 22:41 Night Heron entered Metropolis.", "    hero: Night Heron", "READY"] {
            out.add(line, true);
        }
        assert_eq!(out.news, [News { time: "22:41".into(), text: "Night Heron entered Metropolis.".into() }]);
        assert_eq!((out.lines.len(), out.ready), (1, true));
    }

    #[test]
    fn reads_the_character_list() {
        let text = r#"[{"slot": 2, "name": "Night Heron", "level": 4, "power": "Fire", "place": "Brainiac's ship"}]"#;
        let list: Vec<Character> = serde_json::from_str(text).unwrap();
        assert_eq!((list[0].slot, list[0].level, list[0].name.as_str()), (2, 4, "Night Heron"));
    }
}
