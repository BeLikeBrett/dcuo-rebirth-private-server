//! The Record screen: record the official game, remove everything private, and offer the file for sharing.
use crate::capture::{self, Recording};
use crate::theme::{self, *};
use crate::{capfile, clean, game, locate};
use dcuo_net::cipher::Cipher;
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Ui, UiBuilder};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const SEND_PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new?template=recording.yml";
const CHECKLIST: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/blob/main/docs/CHECKLIST.md";
const NO_GAME: &str = "Can't find DCUO on this PC. The recorder needs your own install to read the recording.";

pub struct Report {
    file: PathBuf,
    kept: usize,
    minutes: f64,
    megabytes: f64,
    dropped: Vec<(&'static str, usize)>,
}

impl Report {
    pub fn print(&self) {
        println!("Saved {}: {} messages, {:.1} minutes, {:.1} MB", self.file.display(), self.kept, self.minutes, self.megabytes);
        self.dropped.iter().for_each(|(reason, n)| println!("  removed {n}: {reason}"));
    }
}

enum Phase {
    Ready,
    Recording(Recording, Instant),
    Cleaning(Receiver<Result<Report, String>>),
    Done(Report),
}

/// Cleans one capture and writes the file to share.
pub fn clean_file(input: &Path, output: &Path) -> io::Result<Report> {
    let other = |e: &str| io::Error::other(e.to_owned());
    let exe = locate::find().and_then(|g| fs::read(locate::exe(&g)).ok()).ok_or_else(|| other(NO_GAME))?;
    let mut cleaner = clean::Cleaner::new(Cipher::from_game(&exe).ok_or_else(|| other("Can't read this DCUO patch yet. Let us know on GitHub."))?);
    capfile::read(BufReader::new(File::open(input)?), |d| cleaner.packet(d))?;
    let cleaned = cleaner.finish();
    if cleaned.messages.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "Nothing from DCUO in there. Hit Record before you open the game, then load into the world."));
    }
    // Another patch may number its messages differently, so there the cleaner has to have seen whose name to remove.
    if !cleaned.knows_player && !game::is_tested(&exe) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "Couldn't tell which character is yours, so nothing was saved. Hit Record before you log in, then it can wipe your name."));
    }
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    cleaned.write(BufWriter::new(File::create(output)?), &clean::build_id(&exe))?;
    Ok(Report {
        file: output.to_owned(),
        kept: cleaned.messages.len(),
        minutes: cleaned.seconds() / 60.0,
        megabytes: fs::metadata(output)?.len() as f64 / 1e6,
        dropped: cleaned.dropped.into_iter().collect(),
    })
}

/// Where finished recordings go: a folder that is easy to find.
fn output_file() -> io::Result<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
        .ok_or_else(|| io::Error::other("no home folder"))?;
    let base = Some(home.join("Documents")).filter(|d| d.is_dir()).unwrap_or(home).join("DCUO Rebirth");
    (1..).map(|n| base.join(format!("recording-{n}.dcuorec.gz"))).find(|p| !p.exists()).ok_or_else(|| io::Error::other("no free name"))
}

pub fn open(target: &std::ffi::OsStr) {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(target).spawn();
}

pub struct Recorder {
    phase: Phase,
    message: Option<String>,
}

impl Recorder {
    pub fn new(ctx: &egui::Context) -> Self {
        let mut recorder = Self { phase: Phase::Ready, message: None };
        // A recording left behind by a crash or power cut is finished now.
        if capture::raw_file().ok().and_then(|p| fs::metadata(p).ok()).is_some_and(|m| m.len() > 24) {
            recorder.clean(ctx);
        }
        recorder
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Recording(..))
    }

    /// The file stays, and is cleaned the next time the program opens.
    pub fn window_closing(&self) {
        if let Phase::Recording(r, _) = &self.phase {
            r.ask_to_stop();
        }
    }

    fn start(&mut self) {
        self.message = None;
        if locate::find().is_none() {
            self.message = Some(NO_GAME.into());
            return;
        }
        match Recording::start() {
            Ok(r) => self.phase = Phase::Recording(r, Instant::now()),
            Err(e) => self.message = Some(format!("Recording didn't start: {e}")),
        }
    }

    fn clean(&mut self, ctx: &egui::Context) {
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = capture::raw_file().and_then(|raw| {
                let report = output_file().and_then(|out| clean_file(&raw, &out));
                // The uncleaned file holds login details, so it goes as soon as it isn't needed.
                // It only stays when cleaning could still work later, such as after a recorder update.
                if report.as_ref().err().is_none_or(|e| e.kind() == io::ErrorKind::NotFound) {
                    fs::remove_file(&raw)?;
                }
                report
            });
            let _ = send.send(result.map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.phase = Phase::Cleaning(receive);
    }

    pub fn step(&mut self, ctx: &egui::Context) {
        match &mut self.phase {
            Phase::Recording(r, _) => {
                r.refresh();
                ctx.request_repaint_after(Duration::from_secs(1));
                if let Some(worked) = r.ended() {
                    if r.bytes() > 0 {
                        self.clean(ctx);
                    } else {
                        self.phase = Phase::Ready;
                        self.message = Some(if worked {
                            "Nothing was recorded. Start recording before you open the game.".into()
                        } else {
                            "Recording needs permission to read network traffic. Hit Record again and allow it.".into()
                        });
                    }
                }
            }
            Phase::Cleaning(result) => match result.try_recv() {
                Ok(Ok(report)) => self.phase = Phase::Done(report),
                Ok(Err(e)) => (self.phase, self.message) = (Phase::Ready, Some(e)),
                Err(_) => ctx.request_repaint_after(Duration::from_millis(200)),
            },
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui, left: Rect, right: Rect) {
        let room = theme::column(ui.painter(), Rect::from_min_max(left.min, left.max - vec2(0.0, 78.0)), "Record Your Gameplay");
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| self.state(ui));
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_max(pos2(left.left(), left.bottom() - 74.0), left.max)), |ui| self.button(ui));
        let room = theme::column(ui.painter(), right, "Goals");
        ui.scope_builder(UiBuilder::new().max_rect(room), goals);
    }

    fn state(&mut self, ui: &mut Ui) {
        let (title, note) = match &self.phase {
            Phase::Ready => ("Play DCUO, build the server".to_owned(), "Anything you record goes straight into rebuilding the game. Any level, any content.".to_owned()),
            Phase::Recording(r, since) => {
                let clock = since.elapsed().as_secs();
                let note = if cfg!(windows) {
                    "Recording. Open DCUO if you haven't yet.".to_owned()
                } else if r.bytes() == 0 {
                    "Waiting for DCUO. Open it now.".to_owned()
                } else {
                    format!("Recording, {:.1} MB so far.", r.bytes() as f64 / 1e6)
                };
                (format!("{}:{:02}:{:02}", clock / 3600, clock / 60 % 60, clock % 60), note)
            }
            Phase::Cleaning(_) => ("Wiping your info...".to_owned(), "Couple of seconds.".to_owned()),
            Phase::Done(r) => {
                let removed: usize = r.dropped.iter().map(|(_, n)| n).sum();
                (format!("{:.0} minutes saved", r.minutes.max(1.0)), format!("{} messages, {:.1} MB. {removed} private ones wiped.", r.kept, r.megabytes))
            }
        };
        ui.label(RichText::new(title).font(theme::square(22.0)).color(TEXT));
        ui.label(note);
        ui.add_space(10.0);
        if let Phase::Done(r) = &self.phase {
            theme::heading(ui, "Wiped");
            for (reason, n) in &r.dropped {
                ui.label(RichText::new(format!("{n} \u{d7} {reason}")).size(13.0));
            }
            ui.add_space(8.0);
            ui.label("Send opens a GitHub form and the folder with your file. Drag it in and you're done.");
        } else {
            for (n, step) in ["Hit Record, then open DCUO from Steam or its launcher.",
                              "Play like normal. Story, alerts, raids, dailies, whatever.",
                              "Come back and hit Stop. Send it if you want to."].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    let (at, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().text(at.left_center() + vec2(0.0, 1.0), egui::Align2::LEFT_CENTER, n + 1, theme::square(19.0), PICKED[0]);
                    ui.label(step);
                });
            }
            ui.add_space(10.0);
            theme::heading(ui, "Your info stays yours");
            ui.label("Login, chat, mail, friends, league and every player name get wiped before the file is saved. Nothing uploads by itself.");
        }
        if let Some(text) = &self.message {
            ui.add_space(8.0);
            ui.label(RichText::new(text).color(AMBER));
        }
    }

    fn button(&mut self, ui: &mut Ui) {
        let (label, color) = match &self.phase {
            Phase::Ready => ("Record", PLAY),
            Phase::Recording(..) => ("Stop", DANGER),
            Phase::Cleaning(_) => ("Wiping...", PLAY),
            Phase::Done(_) => ("Send", PLAY),
        };
        if theme::main_button(ui, label, !matches!(self.phase, Phase::Cleaning(_)), color).clicked() {
            match &self.phase {
                Phase::Ready => self.start(),
                Phase::Recording(r, _) => r.ask_to_stop(),
                Phase::Done(r) => {
                    open(r.file.parent().unwrap_or(&r.file).as_os_str());
                    open(SEND_PAGE.as_ref());
                }
                Phase::Cleaning(_) => {}
            }
        }
        if matches!(self.phase, Phase::Done(_)) {
            let at = Rect::from_min_size(ui.max_rect().right_bottom() - vec2(130.0, 32.0), vec2(130.0, 30.0));
            if ui.put(at, egui::Button::new("Record Again")).clicked() {
                self.phase = Phase::Ready;
            }
        }
    }
}

/// The project's to-do list in short. The full one is docs/CHECKLIST.md.
fn goals(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 4.0;
    theme::heading(ui, "Story, level 1 to 30");
    for (done, text) in [
        (Some(false), "Superman: Grodd, Metallo, Lex"),
        (None, "Batman: Scarecrow, Joker, T.O. Morrow"),
        (None, "Wonder Woman: Felix Faust, Circe"),
        (None, "Lex Luthor: Power Girl, Steel, Superman"),
        (None, "The Joker: Huntress, Batman, Robin"),
        (None, "Circe: Doctor Fate, Wonder Woman"),
        (None, "The arcs every hero or villain shares"),
    ] {
        theme::goal(ui, done, text);
    }
    ui.add_space(6.0);
    theme::heading(ui, "Powers, one at a time");
    theme::goal(ui, Some(false), "Fire: every ability, tank and DPS");
    theme::goal(ui, None, "Then Ice, Gadgets, Mental, Nature, Sorcery");
    ui.add_space(6.0);
    theme::heading(ui, "Past 30");
    theme::goal(ui, None, "Alerts, duos, raids, vendors, gear");
    ui.add_space(4.0);
    if ui.button("Full Checklist").clicked() {
        open(CHECKLIST.as_ref());
    }
}
