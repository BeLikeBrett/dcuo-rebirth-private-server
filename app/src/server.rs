//! The private server on this computer: starting, watching and stopping it, and moving test characters.
//!
//! The server is the readable Python program in the `server` folder beside this one. It ends by itself
//! when this program does, because it watches the pipe it was started with.
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::{env, fs};

const KEPT_LINES: usize = 400;

/// Areas the server knows, with the names `serve.py place` takes.
pub const PLACES: [(&str, &str); 4] =
    [("ship", "Brainiac's ship"), ("safehouse", "Little Bohemia police station"), ("lab", "Gorilla Grodd's Lab"), ("metropolis", "Metropolis")];

#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct Character {
    pub slot: i64,
    pub name: String,
    pub level: u32,
    pub power: String,
    pub place: String,
}

#[derive(Default)]
struct Output {
    lines: VecDeque<String>,
    ready: bool,
}

pub struct Running {
    child: Child,
    output: Arc<Mutex<Output>>,
}

/// The folder with serve.py: beside this program, or DCUO_SERVER_DIR for people working on it.
pub fn folder() -> Option<PathBuf> {
    let beside = env::current_exe().ok().and_then(|p| Some(p.parent()?.join("server")));
    env::var_os("DCUO_SERVER_DIR").map(PathBuf::from).into_iter().chain(beside).find(|d| d.join("serve.py").is_file())
}

/// Characters are kept with the settings, so a new download doesn't lose them.
pub fn players() -> io::Result<PathBuf> {
    let base = crate::settings::folder().ok_or_else(|| io::Error::other("no folder for saved characters"))?;
    fs::create_dir_all(&base)?;
    Ok(base.join("players.sqlite3"))
}

fn python(server: &Path) -> PathBuf {
    let own = server.with_file_name("python").join(if cfg!(windows) { "python.exe" } else { "bin/python3" });
    if own.is_file() { own } else { PathBuf::from(if cfg!(windows) { "python" } else { "python3" }) }
}

fn command(args: &[&str]) -> io::Result<Command> {
    let server = folder().ok_or_else(|| io::Error::other("The server folder is missing. Unpack the whole download and open the program from there."))?;
    let mut command = Command::new(python(&server));
    // -B: leave no cache files in the folder. The environment must not change which modules load.
    command.arg("-B").arg("serve.py").args(args).arg("--players").arg(players()?).current_dir(&server)
        .env("PYTHONUTF8", "1").env_remove("PYTHONHOME").env_remove("PYTHONPATH");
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

pub fn place(slot: i64, place: &str) -> io::Result<()> {
    run(&["place", &slot.to_string(), place]).map(drop)
}

impl Running {
    pub fn start(game_exe: &Path, lan: bool, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let mut command = command(if lan { &["up", "--lan"] } else { &["up"] })?;
        let mut child = command.env("DCUO_GAME_EXE", game_exe)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let output = Arc::new(Mutex::new(Output::default()));
        let (from, to) = (child.stdout.take().ok_or_else(|| io::Error::other("no output"))?, output.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(from).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                let Ok(mut out) = to.lock() else { return };
                // Every message to and from the game is reported; only the notable lines are worth keeping here.
                let ready = line == "READY";
                if ready {
                    out.ready = true;
                } else if !line.contains("S>C") && !line.contains("C>S") {
                    if out.lines.len() == KEPT_LINES {
                        out.lines.pop_front();
                    }
                    out.lines.push_back(line);
                }
                drop(out);
                if ready {
                    wake();
                }
            }
            wake();
        });
        Ok(Self { child, output })
    }

    pub fn ready(&self) -> bool {
        self.output.lock().is_ok_and(|o| o.ready)
    }

    pub fn log(&self) -> String {
        self.output.lock().map(|o| o.lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }

    /// The last thing it said, once it has ended.
    pub fn ended(&mut self) -> Option<String> {
        self.child.try_wait().ok().flatten()?;
        let last = self.output.lock().ok().and_then(|o| o.lines.iter().rev().find(|l| !l.is_empty()).cloned());
        Some(last.unwrap_or_else(|| "The server stopped.".into()))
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
    fn reads_the_character_list() {
        let text = r#"[{"slot": 2, "name": "Night Heron", "level": 4, "power": "Fire", "place": "Brainiac's ship"}]"#;
        let list: Vec<Character> = serde_json::from_str(text).unwrap();
        assert_eq!((list[0].slot, list[0].level, list[0].name.as_str()), (2, 4, "Night Heron"));
    }
}
