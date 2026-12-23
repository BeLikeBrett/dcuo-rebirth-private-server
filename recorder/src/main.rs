#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Records DC Universe Online world data for the DCUO Rebirth private server, without private details.
//!
//!     dcuo-recorder                      the window
//!     dcuo-recorder clean IN OUT         clean a pcap or pcapng file (Wireshark, tcpdump)
//!     dcuo-recorder --capture RAW SIGNAL the recording helper; the window starts it by itself
mod capfile;
mod capture;
mod clean;

use capture::Recording;
use dcuo_app::{locate, theme::{self, *}};
use dcuo_net::cipher::Cipher;
use eframe::egui::{self, vec2, Button, CornerRadius, Frame, Layout, Margin, RichText, Ui};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const SEND_PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new?template=recording.yml";
const NO_GAME: &str = "DC Universe Online isn't installed here, or its files can't be read. The recorder needs your own copy to understand the recording.";

const CARD_HEIGHT: f32 = 168.0;

struct Report {
    file: PathBuf,
    kept: usize,
    minutes: f64,
    megabytes: f64,
    dropped: Vec<(&'static str, usize)>,
}

enum Phase {
    Ready,
    Recording(Recording, Instant),
    Cleaning(Receiver<Result<Report, String>>),
    Done(Report),
}

/// Cleans one capture and writes the file to share.
fn clean_file(input: &Path, output: &Path) -> io::Result<Report> {
    let other = |e: &str| io::Error::other(e.to_owned());
    let exe = locate::find().and_then(|g| fs::read(locate::exe(&g)).ok()).ok_or_else(|| other(NO_GAME))?;
    let mut cleaner = clean::Cleaner::new(Cipher::from_game(&exe).ok_or_else(|| other("This version of the game is new to the recorder. Check for a recorder update."))?);
    capfile::read(BufReader::new(File::open(input)?), |d| cleaner.packet(d))?;
    let cleaned = cleaner.finish();
    if cleaned.messages.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "No game data was recorded. Start recording before you open the game, then enter the world."));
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

fn open(target: &std::ffi::OsStr) {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(target).spawn();
}

struct App {
    phase: Phase,
    message: Option<String>,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        let mut app = Self { phase: Phase::Ready, message: None };
        // A recording left behind by a crash or power cut is finished now.
        if capture::raw_file().ok().and_then(|p| fs::metadata(p).ok()).is_some_and(|m| m.len() > 24) {
            app.clean(ctx);
        }
        app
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

    fn step(&mut self, ctx: &egui::Context) {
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
                            "Recording needs your permission to read network traffic. Press Start and allow it.".into()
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

    fn body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (title, note) = match &self.phase {
            Phase::Ready => ("Record your play".to_owned(), "Press Start, then open the game and play as usual. Missions, alerts, raids and open-world fights all help.".to_owned()),
            Phase::Recording(r, since) => {
                let clock = since.elapsed().as_secs();
                let time = format!("{}:{:02}:{:02}", clock / 3600, clock / 60 % 60, clock % 60);
                let note = if cfg!(windows) {
                    "Open the game now if you haven't yet. Press Stop when you're finished playing.".to_owned()
                } else if r.bytes() == 0 {
                    "Waiting for the game. Open it now.".to_owned()
                } else {
                    format!("Recording the game, {:.1} MB so far. Press Stop when you're finished playing.", r.bytes() as f64 / 1e6)
                };
                (time, note)
            }
            Phase::Cleaning(_) => ("Removing private details…".to_owned(), "This takes a few seconds.".to_owned()),
            Phase::Done(r) => {
                let removed: usize = r.dropped.iter().map(|(_, n)| n).sum();
                (format!("{:.0} minutes saved", r.minutes.max(1.0)), format!("{} messages, {:.1} MB. {removed} private messages were removed.", r.kept, r.megabytes))
            }
        };
        ui.add_space(18.0);
        ui.label(RichText::new(title).size(36.0).strong());
        ui.add_space(4.0);
        ui.label(RichText::new(note).color(SOFT));
        ui.add_space(22.0);

        let label = match &self.phase {
            Phase::Ready => "Start recording",
            Phase::Recording(..) => "Stop",
            Phase::Cleaning(_) => "",
            Phase::Done(_) => "Send it on GitHub",
        };
        if !label.is_empty() && gold_button(ui, label) {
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
        if let Phase::Done(r) = &self.phase {
            ui.add_space(8.0);
            ui.label(RichText::new("Your browser opens the form and the folder opens beside it. Drag the file onto the form.").color(MUTED));
            ui.add_space(10.0);
            for (reason, n) in &r.dropped {
                ui.label(RichText::new(format!("Removed {n}: {reason}")).color(MUTED).size(13.5));
            }
            ui.add_space(8.0);
            if ui.button("Record again").clicked() {
                self.phase = Phase::Ready;
            }
        }
        if let Some(text) = &self.message {
            ui.add_space(12.0);
            ui.label(RichText::new(text).color(AMBER));
        }
        if !matches!(self.phase, Phase::Done(_)) {
            ui.add_space((ui.available_height() - CARD_HEIGHT).max(14.0));
            privacy_card(ui);
        }
        self.step(&ctx);
    }
}

fn gold_button(ui: &mut Ui, label: &str) -> bool {
    let size = vec2(260.0, 58.0);
    let button = Button::new(RichText::new(label).size(21.0).strong().color(NIGHT)).fill(GOLD).corner_radius(CornerRadius::same(6)).min_size(size);
    ui.allocate_ui_with_layout(size, Layout::centered_and_justified(egui::Direction::TopDown), |ui| ui.add(button)).inner.clicked()
}

fn privacy_card(ui: &mut Ui) {
    Frame::new().fill(PANEL).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("What gets saved").strong().color(GREEN));
        ui.label(RichText::new("Enemies, objectives, items and fights. Only DC Universe Online is recorded.").color(SOFT));
        ui.add_space(8.0);
        ui.label(RichText::new("What gets removed").strong().color(AMBER));
        ui.label(RichText::new("Your login, chat, mail, friends, league, and every player's name, including yours.").color(SOFT));
        ui.add_space(8.0);
        ui.label(RichText::new("Nothing is sent by itself. You choose what to share.").color(MUTED));
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(Frame::new().fill(DEEP).inner_margin(Margin::symmetric(34, 22))).show(ui, |ui| {
            theme::skyline(ui.painter(), ui.clip_rect());
            self.body(ui);
        });
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // The file stays, and is cleaned the next time the recorder opens.
        if let Phase::Recording(r, _) = &self.phase {
            r.ask_to_stop();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["--capture", raw, signal] => capture::helper(raw.as_ref(), signal.as_ref()),
        ["clean", input, output] => clean_file(input.as_ref(), output.as_ref()).map(|r| {
            println!("Saved {}: {} messages, {:.1} minutes, {:.1} MB", r.file.display(), r.kept, r.minutes, r.megabytes);
            r.dropped.iter().for_each(|(reason, n)| println!("  removed {n}: {reason}"));
        }),
        _ => window().map_err(|e| io::Error::other(e.to_string())),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn window() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("DCUO Rebirth Recorder").with_app_id("dcuo-recorder")
            .with_inner_size([720.0, 520.0]).with_min_inner_size([600.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("dcuo-recorder", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}
