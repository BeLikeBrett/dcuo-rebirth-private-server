//! One recording, from pressing Record to the file that can be sent.
use crate::capture::{self, Ask, Recording};
use crate::live::{Live, Tally};
use crate::{capfile, clean, locate};
use dcuo_net::cipher::Cipher;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SEND_PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new?template=recording.yml";
pub const NO_GAME: &str = "Can't find DCUO on this PC. The recorder needs your own install to read the recording.";
const NEW_PATCH: &str = "This DCUO patch is newer than the recorder, so your info can't be wiped safely yet. Get the newest version first.";
const NEW_KEY: &str = "Can't read this DCUO patch yet. Let us know on GitHub.";
/// Fingerprints of the patches the private server has been tested with: October 1 and December 1, 2026.
const TESTED: [&str; 2] = ["a5a14396497bd05336e0", "5138121473841e2edd43"];

pub fn is_tested(exe: &[u8]) -> bool {
    let hex: String = Sha256::digest(exe).iter().map(|b| format!("{b:02x}")).collect();
    TESTED.iter().any(|s| hex.starts_with(s))
}

pub struct Report {
    pub file: PathBuf,
    pub kept: usize,
    pub minutes: f64,
    pub megabytes: f64,
    pub dropped: Vec<(&'static str, usize)>,
    pub tally: Tally,
}

impl Report {
    pub fn print(&self) {
        println!("Saved {}: {} messages, {:.1} minutes, {:.1} MB", self.file.display(), self.kept, self.minutes, self.megabytes);
        self.dropped.iter().for_each(|(reason, n)| println!("  removed {n}: {reason}"));
    }

    pub fn wiped(&self) -> usize {
        self.dropped.iter().map(|(_, n)| n).sum()
    }
}

/// What it takes to read a recording: the player's own game, and how its messages are numbered.
struct Game {
    exe: Vec<u8>,
    numbering: clean::Numbering,
    cipher: Cipher,
}

fn read_game(game: Option<&Path>) -> io::Result<Game> {
    let other = |e: &str| io::Error::other(e.to_owned());
    let folder = game.map(Path::to_path_buf).or_else(locate::find).ok_or_else(|| other(NO_GAME))?;
    let exe = fs::read(locate::exe(&folder)).map_err(|_| other(NO_GAME))?;
    // What is private is told by message numbers.
    let numbering = clean::Numbering::of(&exe).ok_or_else(|| other(NEW_PATCH))?;
    let cipher = Cipher::from_game(&exe).ok_or_else(|| other(NEW_KEY))?;
    Ok(Game { exe, numbering, cipher })
}

/// Cleans one capture and writes the file to share.
pub fn clean_file(input: &Path, output: &Path, game: Option<&Path>) -> io::Result<Report> {
    let Game { exe, numbering, cipher } = read_game(game)?;
    let mut cleaner = clean::Cleaner::new(cipher, numbering);
    capfile::read(BufReader::new(File::open(input)?), |d| cleaner.packet(d))?;
    let cleaned = cleaner.finish();
    if cleaned.messages.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "Nothing from DCUO in there. Start recording before you open the game, then load into the world."));
    }
    // Another patch may number its messages differently, so there the cleaner has to have seen whose name to remove.
    if !cleaned.knows_player && !is_tested(&exe) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "Couldn't tell which character is yours, so nothing was saved. Start recording before you log in, then it can wipe your name."));
    }
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    cleaned.write(BufWriter::new(File::create(output)?), &clean::build_id(&exe))?;
    let mut tally = Tally::default();
    cleaned.messages.iter().for_each(|m| tally.add(m.outgoing, &m.data));
    Ok(Report {
        file: output.to_owned(),
        kept: cleaned.messages.len(),
        minutes: cleaned.seconds() / 60.0,
        megabytes: fs::metadata(output)?.len() as f64 / 1e6,
        dropped: cleaned.dropped.into_iter().collect(),
        tally,
    })
}

/// Where finished recordings go: a folder that is easy to find.
pub fn folder() -> io::Result<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
        .ok_or_else(|| io::Error::other("no home folder"))?;
    Ok(Some(home.join("Documents")).filter(|d| d.is_dir()).unwrap_or(home).join("DCUO Rebirth"))
}

fn output_file() -> io::Result<PathBuf> {
    let base = folder()?;
    (1..).map(|n| base.join(format!("recording-{n}.dcuorec.gz"))).find(|p| !p.exists()).ok_or_else(|| io::Error::other("no free name"))
}

/// Opens a folder or a web page the way the desktop does.
pub fn open(target: &std::ffi::OsStr) -> bool {
    use std::process::{Command, Stdio};
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    Command::new(program).arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// How many recordings are in the folder, and their size in MB.
pub fn finished() -> (usize, f64) {
    let files = folder().and_then(fs::read_dir).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".dcuorec.gz"));
    files.filter_map(|f| f.metadata().ok()).fold((0, 0.0), |(n, size), m| (n + 1, size + m.len() as f64 / 1e6))
}

/// A recording that was never cleaned, after a crash or a power cut.
pub fn is_left_over() -> bool {
    !capture::is_running() && capture::raw_file().ok().and_then(|p| fs::metadata(p).ok()).is_some_and(|m| m.len() > 24)
}

pub enum Phase {
    Ready,
    Recording(Recording, Instant),
    Cleaning(Receiver<Result<Report, String>>),
    Done(Report),
}

pub struct Session {
    pub phase: Phase,
    /// What went wrong the last time.
    pub message: Option<String>,
    /// What has been caught so far. Windows only hands over the traffic when recording stops.
    pub live: Option<Live>,
    /// The folder of the game, if the player picked it.
    pub game: Option<PathBuf>,
    ask: Ask,
    looked: Instant,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Session {
    /// `wake` is called when something is ready to be looked at.
    pub fn new(ask: Ask, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { phase: Phase::Ready, message: None, live: None, game: None, ask, looked: Instant::now(), wake: Arc::new(wake) }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Recording(..))
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Recording(..) | Phase::Cleaning(_))
    }

    pub fn start(&mut self) {
        (self.message, self.live) = (None, None);
        match read_game(self.game.as_deref()).and_then(|game| Ok((game, Recording::start(self.ask)?))) {
            Ok((game, r)) => {
                self.live = cfg!(target_os = "linux").then(|| Live::new(game.cipher));
                self.phase = Phase::Recording(r, Instant::now());
            }
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    pub fn stop(&self) {
        if let Phase::Recording(r, _) = &self.phase {
            r.ask_to_stop();
        }
    }

    /// Wipes everything private from what was recorded, and writes the file.
    pub fn clean(&mut self) {
        let (send, receive) = channel();
        let (wake, game) = (self.wake.clone(), self.game.clone());
        std::thread::spawn(move || {
            let result = capture::raw_file().and_then(|raw| {
                let report = output_file().and_then(|out| clean_file(&raw, &out, game.as_deref()));
                // The uncleaned file holds login details, so it goes as soon as it isn't needed.
                // It only stays when cleaning could still work later, such as after a recorder update.
                if report.as_ref().err().is_none_or(|e| e.kind() == io::ErrorKind::NotFound) {
                    fs::remove_file(&raw)?;
                }
                report
            });
            let _ = send.send(result.map_err(|e| e.to_string()));
            wake();
        });
        self.phase = Phase::Cleaning(receive);
    }

    /// To be called about once a second while `is_busy`, or more often.
    pub fn step(&mut self) {
        match &mut self.phase {
            Phase::Recording(r, _) => {
                r.refresh();
                if let Some(live) = self.live.as_mut().filter(|_| self.looked.elapsed() > Duration::from_millis(400)) {
                    self.looked = Instant::now();
                    let _ = live.look(&r.raw);
                }
                if let Some(worked) = r.ended() {
                    if r.bytes() > 0 {
                        self.clean();
                    } else {
                        self.phase = Phase::Ready;
                        self.message = Some(if worked {
                            "Nothing was recorded. Start recording before you open the game.".into()
                        } else {
                            "Recording needs permission to read network traffic. Try again and allow it.".into()
                        });
                    }
                }
            }
            Phase::Cleaning(result) => match result.try_recv() {
                Ok(Ok(report)) => self.phase = Phase::Done(report),
                Ok(Err(e)) => (self.phase, self.message) = (Phase::Ready, Some(e)),
                Err(TryRecvError::Disconnected) => (self.phase, self.message) = (Phase::Ready, Some("Wiping your info didn't work. Nothing was saved.".into())),
                Err(TryRecvError::Empty) => {}
            },
            _ => {}
        }
    }
}
