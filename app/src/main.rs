#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! DCUO Rebirth: play on private servers, run one on this computer, and record the official game for the project.
//!
//!     dcuo-rebirth                         the window
//!     dcuo-rebirth clean IN OUT            clean a pcap or pcapng file (Wireshark, tcpdump) so it can be shared
//!     dcuo-rebirth --capture RAW SIGNAL    the recording helper; the window starts it by itself
#[cfg(target_os = "linux")]
mod feed;
mod game;
mod live;
mod news;
mod pad;
mod play;
mod progress;
#[cfg(not(windows))]
mod proton;
mod record;
mod scene;
mod screens;
mod server;
mod settings;
mod style;
mod update;

use eframe::egui::{self, ColorImage, Rect, TextureHandle, Ui, ViewportCommand};
use game::Build;
use pad::Controller;
use progress::Progress;
use record::Recorder;
use recorder::{capture, locate};
use scene::Scene;
use server::Change;
use settings::{Server, Settings};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use style::Paints;
use update::{Outcome, Updater};

/// The size it opens at the first time, and the smallest one it can still be used at.
pub const SIZE: [f32; 2] = [1220.0, 800.0];
const SMALLEST: [f32; 2] = [440.0, 300.0];
/// For this long after arriving the news stays at the top, and the mouse wheel is ignored: on desktops where the wheel
/// also moves between windows, the last bit of that turn ends up in here.
const JUST_NOW: Duration = Duration::from_millis(500);
const CHECK_EVERY: Duration = Duration::from_secs(15);
/// How often to ask for a new version. GitHub allows 60 questions an hour.
const LOOK_EVERY: Duration = Duration::from_secs(20 * 60);
/// How long a server may take to answer, and one on this computer to load.
const ANSWER_WITHIN: Duration = Duration::from_secs(4);
const LOAD_WITHIN: Duration = Duration::from_secs(60);
const PROJECT_PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server";

enum Event {
    Status(String, Option<Duration>),
    /// Whether anybody answered when Play was pressed.
    Answered(bool),
    Checked(PathBuf, Result<Build, String>),
    Picked(Option<PathBuf>),
    Art(ColorImage),
    Print(ColorImage),
    Characters(Result<Vec<server::Character>, String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Checking,
    Online(Duration),
    Offline,
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Home,
    Record,
    Characters,
    Progress,
    Servers,
    Settings,
}

const SCREENS: [Screen; 6] = [Screen::Home, Screen::Record, Screen::Characters, Screen::Progress, Screen::Servers, Screen::Settings];

/// What happens between pressing Play and being in the game.
#[derive(Clone, Copy, PartialEq)]
enum Going {
    Nowhere,
    /// Finding out whether the server answers.
    Asking,
    /// The server on this computer is loading.
    Loading(Instant),
}

/// Something went wrong that the player has to know about before anything else.
struct Trouble {
    title: &'static str,
    text: String,
    /// Offers to try again.
    again: bool,
    /// The server on this computer has more to say about it.
    log: Option<String>,
}

/// The game while it is open.
struct Game {
    process: game::Running,
    since: Instant,
    /// It has a screen of its own (game::own_screen).
    own_screen: bool,
}

struct Launcher {
    screen: Screen,
    /// The lists on GitHub that the first page and the Progress page show.
    live: live::Live,
    news: Vec<news::Item>,
    #[cfg(not(windows))]
    protons: Vec<proton::Proton>,
    settings: Settings,
    status: Vec<Status>,
    build: Option<Result<Build, String>>,
    running: Option<Game>,
    local: Option<server::Running>,
    going: Going,
    /// When Play was pressed last.
    pressed: Option<Instant>,
    /// When the player last came to the first page, or back to the launcher.
    arrived: Option<Instant>,
    /// Since when another window is in front.
    away: Option<Instant>,
    trouble: Option<Trouble>,
    characters: Vec<server::Character>,
    /// Whether they have been read yet.
    listed: bool,
    /// The character that is shown, and what waits for a second click.
    shown: Option<i64>,
    sure: Option<Change>,
    changing: bool,
    recorder: Recorder,
    progress: Progress,
    adding: Option<(String, String)>,
    /// The whole log instead of the news.
    everything: bool,
    message: Option<String>,
    last_check: Option<Instant>,
    logo: TextureHandle,
    paints: Paints,
    scene: Scene,
    updater: Updater,
    /// When it last asked for a new version.
    looked: Instant,
    controller: Controller,
    /// The button a controller starts from, and whether to go there now.
    main: Option<egui::Id>,
    land: bool,
    events: (Sender<Event>, Receiver<Event>),
}

impl Launcher {
    fn new(ctx: &egui::Context) -> Self {
        style::apply(ctx);
        let mut settings = Settings::load();
        if settings.game.as_ref().is_none_or(|g| !locate::exe(g).is_file()) {
            settings.game = locate::find();
        }
        let (updates, prompts) = (settings.updates, settings.prompts);
        let recorder = Recorder::new(ctx, settings.game.clone());
        let live = live::Live::new();
        let mut launcher = Self {
            screen: Screen::Home,
            news: news::items(live.news()),
            #[cfg(not(windows))]
            protons: proton::installed(),
            status: Vec::new(),
            settings,
            build: None,
            running: None,
            local: None,
            going: Going::Nowhere,
            pressed: None,
            arrived: Some(Instant::now()),
            away: None,
            trouble: None,
            characters: Vec::new(),
            listed: server::folder().is_none(),
            shown: None,
            sure: None,
            changing: false,
            recorder,
            progress: Progress::read(live.checklist()),
            live,
            looked: Instant::now(),
            adding: None,
            everything: false,
            message: None,
            last_check: None,
            logo: ctx.load_texture("logo", picture(include_bytes!("../assets/logo.png")).expect("the logo is a valid picture"), egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))),
            paints: Paints::new(ctx),
            scene: Scene::new(),
            updater: Updater::new(ctx, updates),
            controller: Controller::new(ctx, prompts),
            main: None,
            land: false,
            events: channel(),
        };
        launcher.save();
        launcher.check_game(ctx);
        launcher.list_characters(ctx);
        launcher.background(ctx, || scene::load().map(Event::Art));
        launcher.background(ctx, || scene::load_print().map(Event::Print));
        launcher
    }

    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.message = Some(format!("Couldn't save your settings: {e}"));
        }
    }

    /// Runs slow work off the window's thread and wakes the window when it is done.
    fn background(&self, ctx: &egui::Context, work: impl FnOnce() -> Option<Event> + Send + 'static) {
        let (send, ctx) = (self.events.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Some(event) = work() {
                let _ = send.send(event);
                ctx.request_repaint();
            }
        });
    }

    fn check_game(&mut self, ctx: &egui::Context) {
        self.build = None;
        let folder = self.settings.game.clone();
        if let Some(folder) = folder {
            self.background(ctx, move || {
                let result = game::build(&folder).map_err(|e| e.to_string());
                Some(Event::Checked(folder, result))
            });
        }
    }

    fn check_servers(&mut self, ctx: &egui::Context) {
        self.last_check = Some(Instant::now());
        self.status.resize(self.settings.servers.len(), Status::Checking);
        for s in self.settings.servers.clone() {
            self.background(ctx, move || {
                let took = dcuo_net::probe::probe(&s.host, s.first_port..=s.last_port, Duration::from_secs(3));
                Some(Event::Status(s.host, took.ok()))
            });
        }
    }

    fn list_characters(&self, ctx: &egui::Context) {
        if server::folder().is_some() {
            self.background(ctx, || Some(Event::Characters(server::characters().map_err(|e| e.to_string()))));
        }
    }

    fn handle(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.1.try_recv() {
            match event {
                Event::Status(host, took) => {
                    for (s, status) in self.settings.servers.iter().zip(&mut self.status) {
                        if s.host == host {
                            *status = took.map_or(Status::Offline, Status::Online);
                        }
                    }
                }
                Event::Checked(folder, result) if self.settings.game.as_ref() == Some(&folder) => self.build = Some(result),
                Event::Checked(..) | Event::Picked(None) => {}
                Event::Art(picture) => self.scene.set(ctx, picture),
                Event::Print(picture) => self.scene.set_print(ctx, picture),
                Event::Answered(yes) => self.answered(ctx, yes),
                Event::Characters(Ok(list)) => {
                    let new = list.iter().find(|c| self.changing && self.characters.iter().all(|old| old.slot != c.slot)).map(|c| c.slot);
                    let kept = self.shown.filter(|slot| list.iter().any(|c| c.slot == *slot));
                    (self.characters, self.changing, self.listed) = (list, false, true);
                    let last = self.characters.iter().find(|c| c.last).or(self.characters.first()).map(|c| c.slot);
                    let show = new.or(kept).or(last);
                    self.show_character(show);
                }
                Event::Characters(Err(e)) => {
                    (self.changing, self.listed) = (false, true);
                    self.message = Some(format!("That didn't work with your characters: {e}"));
                }
                Event::Picked(Some(folder)) => match locate::from_picked(&folder) {
                    Some(found) => {
                        self.settings.game = Some(found);
                        self.message = None;
                        self.save();
                        self.check_game(ctx);
                    }
                    None => self.message = Some("DCUO isn't in that folder. Pick the one it's installed in.".into()),
                },
            }
        }
        if let Some(game) = &mut self.running {
            match game.process.has_ended() {
                false => ctx.request_repaint_after(Duration::from_secs(1)),
                // Its own screen didn't work on this computer, so it gets an ordinary window.
                _ if game.own_screen && game.since.elapsed() < Duration::from_secs(6) => self.launch(None),
                _ => {
                    if game.since.elapsed() < Duration::from_secs(20) {
                        self.trouble = Some(Trouble {
                            title: "DCUO closed right away",
                            text: "Open it once from Steam or its launcher so it can finish setting up, then try again.".into(), again: true, log: None,
                        });
                    }
                    (self.running, self.last_check) = (None, None);
                    self.shown = None;
                    self.list_characters(ctx);
                }
            }
        }
        if let Some(last) = self.local.as_mut().and_then(server::Running::ended) {
            let playing = self.running.is_some();
            let log = self.local.take().map(|s| s.log());
            (self.going, self.last_check) = (Going::Nowhere, None);
            self.trouble = Some(Trouble {
                title: if playing { "Lost connection" } else { "Can't connect" },
                text: match (playing, last.as_str()) {
                    (true, "") => "Your server stopped while you were playing. Close DCUO, then hit Play again.".into(),
                    (true, why) => format!("Your server stopped while you were playing: {why}"),
                    (false, "") => "Your server didn't start.".into(),
                    (false, why) => format!("Your server didn't start: {why}"),
                },
                again: !playing, log,
            });
        }
        if let Going::Loading(since) = self.going {
            if self.local.as_ref().is_some_and(server::Running::ready) {
                self.last_check = None;
                self.launch(self.screen(ctx));
            } else if since.elapsed() > LOAD_WITHIN {
                self.going = Going::Nowhere;
                self.trouble = Some(Trouble {
                    title: "Can't connect", text: "Your server is taking too long to load.".into(), again: true, log: self.local.take().map(|s| s.log()),
                });
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if self.last_check.is_none_or(|t| t.elapsed() > CHECK_EVERY) && self.running.is_none() {
            self.check_servers(ctx);
        }
        ctx.request_repaint_after(CHECK_EVERY);
        self.recorder.step(ctx);
        if self.settings.updates && self.running.is_none() {
            if self.live.step(ctx) {
                let news = news::items(self.live.news());
                if !news.is_empty() {
                    self.news = news;
                }
                self.progress.renew(self.live.checklist());
            }
            if self.looked.elapsed() > LOOK_EVERY {
                self.looked = Instant::now();
                self.updater.look(ctx);
            }
        }
        let outcome = self.updater.step(ctx, self.is_busy());
        self.updated(ctx, outcome);
    }

    /// Something of ours is running, so its files can't be replaced.
    fn is_busy(&self) -> bool {
        self.running.is_some() || self.local.is_some() || self.recorder.is_busy()
    }

    fn updated(&mut self, ctx: &egui::Context, outcome: Option<Outcome>) {
        match outcome {
            Some(Outcome::Say(text)) => self.message = Some(text),
            Some(Outcome::OpenPage) => {
                record::open(update::PAGE.as_ref());
                self.message = Some("Can't update in this folder. Grab the new version from the page that just opened.".into());
            }
            Some(Outcome::Close) => ctx.send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
    }

    fn show_screen(&mut self, ctx: &egui::Context, screen: Screen) {
        (self.screen, self.message, self.adding, self.sure) = (screen, None, None, None);
        if screen == Screen::Home {
            self.arrived = Some(Instant::now());
        }
        self.progress.close_lists();
        if screen == Screen::Characters {
            self.list_characters(ctx);
        }
        // Steam may have got a new one in the meantime.
        #[cfg(not(windows))]
        if screen == Screen::Settings {
            self.protons = proton::installed();
        }
    }

    /// What a controller does here. Never while the game runs or another window is in front.
    fn control(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if !input.focused {
            self.away.get_or_insert_with(Instant::now);
        } else if self.away.take().is_some_and(|t| t.elapsed() > Duration::from_secs(5)) || ctx.cumulative_frame_nr() == 0 {
            self.arrived = Some(Instant::now());
        }
        if self.arrived.is_some_and(|t| t.elapsed() < JUST_NOW) {
            input.events.retain(|e| !matches!(e, egui::Event::MouseWheel { .. }));
        }
        self.controller.playing(self.running.is_some());
        let pressed = self.controller.step(input.focused && self.running.is_none() && !self.updater.is_swapping(), &mut input.events);
        if pressed.back {
            if egui::Popup::is_any_open(ctx) {
                input.events.push(pad::key(egui::Key::Escape));
            } else {
                self.back(ctx);
                self.land = true;
            }
        }
        if (pressed.previous || pressed.next) && self.trouble.is_none() {
            let at = SCREENS.iter().position(|s| *s == self.screen).unwrap_or(0);
            let to = (at + SCREENS.len() + pressed.next as usize - pressed.previous as usize) % SCREENS.len();
            egui::Popup::close_all(ctx);
            self.show_screen(ctx, SCREENS[to]);
            self.land = true;
        }
        if pressed.start && self.can_play() {
            self.show_screen(ctx, Screen::Home);
            self.land = true;
            self.start(ctx);
        }
        // With nothing picked yet, the first direction picks the big button.
        if ctx.memory(|m| m.focused()).is_none() {
            let before = input.events.len();
            input.events.retain(|e| !pad::is_direction(e));
            self.land |= input.events.len() != before;
        }
    }

    /// One step back: closes what is on top, then returns to the first screen.
    fn back(&mut self, ctx: &egui::Context) {
        if self.trouble.is_some() || self.adding.is_some() || self.message.is_some() || self.sure.is_some() {
            (self.trouble, self.adding, self.message, self.sure) = (None, None, None, None);
        } else if self.screen != Screen::Home {
            self.show_screen(ctx, Screen::Home);
        }
    }

    fn can_play(&self) -> bool {
        self.running.is_none() && self.going == Going::Nowhere && self.settings.game.is_some() && !self.updater.is_swapping()
    }

    fn start_server(&mut self, ctx: &egui::Context) {
        let Some(game) = &self.settings.game else {
            self.message = Some("Your server needs DCUO installed. Pick its folder in Settings.".into());
            return;
        };
        let wake = ctx.clone();
        self.message = None;
        match server::Running::start(&locate::exe(game), self.settings.lan, move || wake.request_repaint()) {
            Ok(s) => self.local = Some(s),
            Err(e) => self.trouble = Some(Trouble { title: "Your server didn't start", text: e.to_string(), again: false, log: None }),
        }
    }

    fn stop_server(&mut self) {
        (self.local, self.going, self.last_check) = (None, Going::Nowhere, None);
        // What was found out before no longer holds.
        for (s, status) in self.settings.servers.iter().zip(&mut self.status) {
            if s.is_here() {
                *status = Status::Offline;
            }
        }
    }

    fn selected(&self) -> (Server, Status) {
        let at = self.settings.selected;
        (self.settings.servers[at].clone(), self.status.get(at).copied().unwrap_or(Status::Checking))
    }

    /// Play. The server is always asked right now: what it said a while ago may no longer be true.
    fn start(&mut self, ctx: &egui::Context) {
        self.pressed = Some(Instant::now());
        (self.trouble, self.message) = (None, None);
        let (server, _) = self.selected();
        match &self.local {
            Some(own) if server.is_here() && own.ready() => self.launch(self.screen(ctx)),
            Some(_) if server.is_here() => self.going = Going::Loading(Instant::now()),
            _ => {
                self.going = Going::Asking;
                // One on this computer answers at once or isn't there.
                let within = if server.is_here() { Duration::from_millis(600) } else { ANSWER_WITHIN };
                self.background(ctx, move || Some(Event::Answered(dcuo_net::probe::probe(&server.host, server.first_port..=server.last_port, within).is_ok())));
            }
        }
    }

    /// Changed your mind: gives up on starting, or closes the game.
    fn stop(&mut self) {
        self.going = Going::Nowhere;
        if let Some(mut game) = self.running.take() {
            game.process.stop();
            (self.last_check, self.shown) = (None, None);
        }
    }

    /// Play turned into Stop just now, so a double click on it doesn't stop what it started.
    fn just_started(&self) -> bool {
        self.pressed.is_some_and(|t| t.elapsed() < Duration::from_millis(900))
    }

    fn answered(&mut self, ctx: &egui::Context, yes: bool) {
        if self.going != Going::Asking {
            return;
        }
        let (server, _) = self.selected();
        self.going = Going::Nowhere;
        if yes {
            self.launch(self.screen(ctx));
        } else if server.is_here() && server::folder().is_some() {
            self.start_server(ctx);
            if self.local.is_some() {
                self.going = Going::Loading(Instant::now());
            }
        } else {
            self.trouble = Some(Trouble {
                title: "Can't connect",
                text: format!("{} isn't answering. It may be offline, or the address changed.", server.name), again: true, log: None,
            });
        }
    }

    /// The screen the launcher is on, for the game's own one.
    fn screen(&self, ctx: &egui::Context) -> Option<(u32, u32)> {
        if !self.settings.own_screen || game::own_screen().is_none() {
            return None;
        }
        let size = ctx.input(|i| i.viewport().monitor_size)? * ctx.pixels_per_point();
        (size.x >= 640.0 && size.y >= 360.0).then(|| (size.x.round() as u32, size.y.round() as u32))
    }

    fn launch(&mut self, screen: Option<(u32, u32)>) {
        self.going = Going::Nowhere;
        let Some(folder) = &self.settings.game else { return };
        let s = &self.settings.servers[self.settings.selected];
        let launch = game::Launch { game: folder, host: &s.host, ports: (s.first_port, s.last_port), session: &self.settings.player_key, screen,
            #[cfg(not(windows))]
            proton: proton::choose(&self.protons, self.settings.proton.as_deref(), self.settings.wayland),
            #[cfg(not(windows))]
            wayland: self.settings.wayland,
            #[cfg(not(windows))]
            flags: proton::Flags::read(&self.settings.flags) };
        self.message = None;
        self.running = None;
        match launch.start() {
            Ok(process) => self.running = Some(Game { process, since: Instant::now(), own_screen: screen.is_some() }),
            Err(e) => self.trouble = Some(Trouble { title: "DCUO didn't start", text: e.to_string(), again: true, log: None }),
        }
    }

    fn show_character(&mut self, slot: Option<i64>) {
        (self.shown, self.sure) = (slot, None);
    }

    fn character(&self) -> Option<&server::Character> {
        self.characters.iter().find(|c| Some(c.slot) == self.shown)
    }

    /// The system can do this too (Win+F and the like), so what counts is what the window says.
    fn full_screen(&mut self, ctx: &egui::Context, on: bool) {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    /// Notes how the window is, for the next time it opens.
    fn remember_window(&mut self, ctx: &egui::Context) {
        let (full, maximized, minimized) = ctx.input(|i| (i.viewport().fullscreen, i.viewport().maximized, i.viewport().minimized));
        self.settings.full_screen = full.unwrap_or(false);
        self.settings.maximized = maximized.unwrap_or(false);
        let size = ctx.content_rect().size() * ctx.zoom_factor();
        if !self.settings.full_screen && !self.settings.maximized && minimized != Some(true) && size.x >= SMALLEST[0] && size.y >= SMALLEST[1] {
            self.settings.size = size.into();
        }
    }
}

/// A bigger window shows more. Only a really big one is enlarged as well, and only a tiny one made smaller.
fn fit(ctx: &egui::Context) {
    let real = ctx.content_rect().size() * ctx.zoom_factor();
    let zoom = |wide: f32, high: f32| (real.x / wide).min(real.y / high);
    let zoom = if zoom(560.0, 370.0) < 1.0 { zoom(560.0, 370.0).max(0.5) } else {
        // Everything grows with the window, but slower and slower: a big screen is there to show more, not to shout.
        let z = zoom(1240.0, 810.0).clamp(1.0, 6.0);
        z.min(1.2) + (z - 1.2).max(0.0) * 0.4
    };
    if (zoom - ctx.zoom_factor()).abs() > 0.004 {
        ctx.set_zoom_factor(zoom);
    }
}

/// The window has no frame of its own to pull at, so its outermost points are one.
fn edges(ui: &Ui, all: Rect) {
    use egui::ResizeDirection as To;
    let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let near = |a: f32, b: f32| (a - b).abs() < 5.0;
    let (left, right, top, bottom) = (near(at.x, all.left()), near(at.x, all.right()), near(at.y, all.top()), near(at.y, all.bottom()));
    let (to, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (To::NorthWest, egui::CursorIcon::ResizeNorthWest),
        (_, true, true, _) => (To::NorthEast, egui::CursorIcon::ResizeNorthEast),
        (true, _, _, true) => (To::SouthWest, egui::CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (To::SouthEast, egui::CursorIcon::ResizeSouthEast),
        (true, ..) => (To::West, egui::CursorIcon::ResizeWest),
        (_, true, ..) => (To::East, egui::CursorIcon::ResizeEast),
        (_, _, true, _) => (To::North, egui::CursorIcon::ResizeNorth),
        (.., true) => (To::South, egui::CursorIcon::ResizeSouth),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(to));
    }
}

fn picture(bytes: &[u8]) -> Option<ColorImage> {
    let picture = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], &picture))
}

impl Launcher {
    fn is_watched(&self, ctx: &egui::Context) -> bool {
        self.running.is_none() && ctx.input(|i| i.viewport().focused.unwrap_or(true) && i.viewport().minimized != Some(true))
    }
}

impl eframe::App for Launcher {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        fit(ctx);
        self.remember_window(ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.full_screen(ctx, !self.settings.full_screen);
        }
        self.handle(ctx);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.control(ctx, input);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let all = ui.max_rect();
        self.main = None;
        if self.updater.is_swapping() {
            ui.disable();
        }
        self.draw(ui, all);
        if let Some(main) = self.main.filter(|_| std::mem::take(&mut self.land)) {
            ui.memory_mut(|m| m.request_focus(main));
        }
        if !self.settings.full_screen && !self.settings.maximized {
            edges(ui, all);
        }
        // Everything stands still when nobody is looking, and while the game needs the computer.
        if self.settings.motion && self.is_watched(ui.ctx()) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.recorder.window_closing();
        #[cfg(target_os = "linux")]
        feed::remove();
        let _ = self.settings.save();
    }
}

fn window() -> eframe::Result {
    let last = Settings::load();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("DCUO Rebirth").with_app_id("dcuo-rebirth")
            .with_inner_size(last.size).with_min_inner_size(SMALLEST).with_decorations(false)
            .with_maximized(last.maximized).with_fullscreen(last.full_screen)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("the icon is a valid picture")),
        ..Default::default()
    };
    eframe::run_native("dcuo-rebirth", options, Box::new(|cc| Ok(Box::new(Launcher::new(&cc.egui_ctx)))))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["--capture", raw, signal] => capture::helper(raw.as_ref(), signal.as_ref()),
        ["clean", input, output] => recorder::session::clean_file(input.as_ref(), output.as_ref(), None).map(|r| r.print()),
        _ => window().map_err(|e| std::io::Error::other(e.to_string())),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
