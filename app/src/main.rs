#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! DCUO Rebirth: play on private servers, run one on this computer, and record the official game for the project.
//!
//!     dcuo-rebirth                         the window
//!     dcuo-rebirth clean IN OUT            clean a pcap or pcapng file (Wireshark, tcpdump) so it can be shared
//!     dcuo-rebirth --capture RAW SIGNAL    the recording helper; the window starts it by itself
mod capfile;
mod capture;
mod clean;
mod game;
mod locate;
mod pad;
mod play;
mod record;
mod server;
mod settings;
mod update;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, Ui,
    UiBuilder, ViewportCommand,
};
use game::Build;
use look as theme;
use look::*;
use pad::Controller;
use record::Recorder;
use server::Change;
use settings::{Server, Settings};
use std::path::PathBuf;
use std::process::Child;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use update::{Outcome, Updater};

/// The size the screens are drawn for, and the smallest one they can still be read at.
const SIZE: [f32; 2] = [1000.0, 660.0];
const SMALLEST: [f32; 2] = [640.0, 424.0];
const CHECK_EVERY: Duration = Duration::from_secs(15);
const PROJECT_PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server";

enum Event {
    Status(String, Option<Duration>),
    Checked(PathBuf, Result<Build, String>),
    Picked(Option<PathBuf>),
    Art(ColorImage),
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
    Play,
    Server,
    Record,
}

const SCREENS: [Screen; 3] = [Screen::Play, Screen::Server, Screen::Record];

struct Launcher {
    screen: Screen,
    settings: Settings,
    status: Vec<Status>,
    build: Option<Result<Build, String>>,
    running: Option<(Child, Instant)>,
    local: Option<server::Running>,
    /// Play was pressed before the server on this computer was up.
    play_when_ready: bool,
    characters: Vec<server::Character>,
    /// The character that is shown, the level its slider is at, and what waits for a second click.
    shown: Option<i64>,
    level: u32,
    sure: Option<Change>,
    changing: bool,
    recorder: Recorder,
    adding: Option<(String, String)>,
    message: Option<String>,
    last_check: Option<Instant>,
    art: Option<TextureHandle>,
    logo: TextureHandle,
    updater: Updater,
    controller: Controller,
    /// The big button of the screen, if it can be pressed, and whether a controller should land on it next.
    main: Option<egui::Id>,
    land: bool,
    events: (Sender<Event>, Receiver<Event>),
}

impl Launcher {
    fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        let mut settings = Settings::load();
        if settings.game.as_ref().is_none_or(|g| !locate::exe(g).is_file()) {
            settings.game = locate::find();
        }
        let updates = settings.updates;
        let mut launcher = Self {
            screen: Screen::Play,
            status: Vec::new(),
            settings,
            build: None,
            running: None,
            local: None,
            play_when_ready: false,
            characters: Vec::new(),
            shown: None,
            level: 1,
            sure: None,
            changing: false,
            recorder: Recorder::new(ctx),
            adding: None,
            message: None,
            last_check: None,
            art: None,
            logo: ctx.load_texture("logo", picture(include_bytes!("../assets/logo.png")).expect("the logo is a valid picture"), Default::default()),
            updater: Updater::new(ctx, updates),
            controller: Controller::new(ctx),
            main: None,
            land: false,
            events: channel(),
        };
        launcher.save();
        launcher.check_game(ctx);
        launcher.list_characters(ctx);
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
        if let Some(folder) = folder.clone() {
            self.background(ctx, move || {
                let result = game::build(&folder).map_err(|e| e.to_string());
                Some(Event::Checked(folder, result))
            });
        }
        self.background(ctx, move || art(folder).map(Event::Art));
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
                Event::Art(image) => self.art = Some(ctx.load_texture("art", image, Default::default())),
                Event::Characters(Ok(list)) => {
                    let new = list.iter().find(|c| self.changing && self.characters.iter().all(|old| old.slot != c.slot)).map(|c| c.slot);
                    let kept = self.shown.filter(|slot| list.iter().any(|c| c.slot == *slot));
                    (self.characters, self.changing) = (list, false);
                    let show = new.or(kept).or(self.characters.first().map(|c| c.slot));
                    self.show_character(show);
                }
                Event::Characters(Err(e)) => {
                    self.changing = false;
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
        if let Some((child, since)) = &mut self.running {
            match child.try_wait() {
                Ok(None) => ctx.request_repaint_after(Duration::from_secs(1)),
                _ => {
                    if since.elapsed() < Duration::from_secs(20) {
                        self.message = Some("DCUO closed right after it started. Open it once from Steam or its launcher so it can finish setting up, then try again.".into());
                    }
                    (self.running, self.last_check) = (None, None);
                    self.list_characters(ctx);
                }
            }
        }
        if let Some(last) = self.local.as_mut().and_then(server::Running::ended) {
            (self.local, self.play_when_ready, self.last_check) = (None, false, None);
            self.message = Some(format!("Server went down. {last}"));
        }
        if self.play_when_ready && self.local.as_ref().is_some_and(server::Running::ready) {
            self.play_when_ready = false;
            self.last_check = None;
            self.launch();
        }
        if self.last_check.is_none_or(|t| t.elapsed() > CHECK_EVERY) && self.running.is_none() {
            self.check_servers(ctx);
        }
        ctx.request_repaint_after(CHECK_EVERY);
        self.recorder.step(ctx);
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
        (self.screen, self.message) = (screen, None);
        if screen == Screen::Server {
            self.list_characters(ctx);
        }
    }

    /// What a controller does here. Never while the game runs or another window is in front.
    fn control(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let pressed = self.controller.step(input.focused && self.running.is_none() && !self.updater.is_swapping(), &mut input.events);
        if pressed.back {
            if egui::Popup::is_any_open(ctx) {
                input.events.push(pad::key(egui::Key::Escape));
            } else if self.adding.is_some() || self.message.is_some() {
                (self.adding, self.message, self.land) = (None, None, true);
            } else if self.screen != Screen::Play {
                self.show_screen(ctx, Screen::Play);
                self.land = true;
            }
        }
        if pressed.previous || pressed.next {
            let at = SCREENS.iter().position(|s| *s == self.screen).unwrap_or(0);
            let to = (at + SCREENS.len() + pressed.next as usize - pressed.previous as usize) % SCREENS.len();
            egui::Popup::close_all(ctx);
            self.show_screen(ctx, SCREENS[to]);
            self.land = true;
        }
        if pressed.start {
            self.show_screen(ctx, Screen::Play);
            self.land = true;
            if self.can_play() {
                self.start(ctx);
            }
        }
        // With nothing picked yet, the first direction picks the big button.
        if ctx.memory(|m| m.focused()).is_none() {
            let before = input.events.len();
            input.events.retain(|e| !pad::is_direction(e));
            self.land |= input.events.len() != before;
        }
    }

    fn can_play(&self) -> bool {
        self.running.is_none() && !self.play_when_ready && self.settings.game.is_some() && !self.updater.is_swapping()
    }

    fn start_server(&mut self, ctx: &egui::Context) {
        let Some(game) = &self.settings.game else {
            self.message = Some("Your server needs DCUO installed. Pick its folder below.".into());
            return;
        };
        let wake = ctx.clone();
        self.message = None;
        match server::Running::start(&locate::exe(game), self.settings.lan, move || wake.request_repaint()) {
            Ok(s) => self.local = Some(s),
            Err(e) => self.message = Some(format!("Server didn't start. {e}")),
        }
    }

    fn selected(&self) -> (Server, Status) {
        let at = self.settings.selected;
        (self.settings.servers[at].clone(), self.status.get(at).copied().unwrap_or(Status::Checking))
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (server, status) = self.selected();
        let ready = self.local.as_ref().is_some_and(server::Running::ready) || matches!(status, Status::Online(_));
        if server.is_here() && !ready && server::folder().is_some() {
            if self.local.is_none() {
                self.start_server(ctx);
            }
            self.play_when_ready = self.local.is_some();
        } else {
            self.launch();
        }
    }

    fn launch(&mut self) {
        let Some(folder) = &self.settings.game else { return };
        let s = &self.settings.servers[self.settings.selected];
        let launch = game::Launch { game: folder, host: &s.host, ports: (s.first_port, s.last_port), session: &self.settings.player_key };
        self.message = None;
        match launch.start() {
            Ok(child) => self.running = Some((child, Instant::now())),
            Err(e) => self.message = Some(format!("DCUO didn't start. {e}")),
        }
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

    fn header(&mut self, ui: &mut Ui, all: Rect) {
        let area = Rect::from_min_size(all.min, vec2(all.width(), 92.0));
        let drag = ui.interact(area, ui.scope_id().with("header"), Sense::CLICK | Sense::DRAG);
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.settings.maximized));
        } else if drag.drag_started() && !self.settings.full_screen {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let size = self.logo.resolution_vec2() * (430.0 / self.logo.resolution_vec2().x);
        let at = Rect::from_center_size(pos2(all.center().x, 50.0), size);
        ui.painter().image(self.logo.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        within(ui, Rect::from_min_size(all.right_top() + vec2(-128.0, 10.0), vec2(118.0, 22.0)), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if theme::window_button(ui, Corner::Close) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                let full = self.settings.full_screen;
                if theme::window_button(ui, if full { Corner::Window } else { Corner::FullScreen }) {
                    self.full_screen(ui.ctx(), !full);
                }
                if theme::window_button(ui, Corner::Minimise) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            });
        });
        within(ui, Rect::from_min_size(all.min + vec2(12.0, 10.0), vec2(250.0, 60.0)), |ui| self.version(ui));
        let server = self.local.as_ref().map(|s| if s.ready() { GREEN } else { AMBER });
        let recording = self.recorder.is_recording().then_some(RED);
        within(ui, Rect::from_min_size(pos2(all.center().x - 227.0, 94.0), vec2(460.0, 32.0)), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (screen, name, dot) in [(Screen::Play, "Play", None), (Screen::Server, "Server", server), (Screen::Record, "Record", recording)] {
                    if theme::tab(ui, name, self.screen == screen, dot) {
                        self.show_screen(ui.ctx(), screen);
                    }
                }
            });
        });
    }

    /// The version in the corner, and the update when there is one.
    fn version(&mut self, ui: &mut Ui) {
        ui.menu_button(RichText::new(update::VERSION).size(12.0), |ui| {
            if ui.checkbox(&mut self.settings.updates, "Check for updates").changed() {
                self.save();
                if self.settings.updates {
                    self.updater.look(ui.ctx());
                }
            }
            if ui.button("What's New").clicked() {
                record::open(update::PAGE.as_ref());
            }
        });
        let Some((label, on)) = self.updater.button() else { return };
        if theme::small_button(ui, &label, 170.0, on, PLAY) {
            self.message = None;
            let outcome = self.updater.press(ui.ctx(), self.is_busy());
            self.updated(&ui.ctx().clone(), outcome);
        }
    }

    fn play(&mut self, ui: &mut Ui, all: Rect) {
        let inside = theme::window(ui.painter(), Rect::from_center_size(pos2(all.center().x, 366.0 + (all.height() - SIZE[1]) * 0.4), vec2(410.0, 440.0)), "Server Selection");
        let (server, status) = self.selected();
        let (line, color) = match (&self.local, status) {
            (Some(s), _) if server.is_here() && !s.ready() => ("Starting up...".to_owned(), AMBER),
            (Some(_), Status::Offline | Status::Checking) if server.is_here() => ("Online".to_owned(), GREEN),
            (_, Status::Online(t)) => (format!("Online, {} ms", t.as_millis().max(1)), GREEN),
            (_, Status::Checking) => ("Checking...".to_owned(), SOFT),
            (_, Status::Offline) if server.is_here() && server::folder().is_some() => ("Offline. Play boots it up for you.".to_owned(), SOFT),
            (_, Status::Offline) => ("Offline".to_owned(), AMBER),
        };
        let list = Rect::from_min_max(inside.min, inside.max - vec2(0.0, 92.0));
        let room = theme::column(ui.painter(), list, "Select Server");
        within(ui, room, |ui| self.servers(ui));
        within(ui, Rect::from_min_max(pos2(inside.left(), list.bottom()), inside.max), |ui| {
            let (label, ready) = if self.running.is_some() {
                ("In Game", false)
            } else if self.play_when_ready {
                ("Starting...", false)
            } else {
                ("Play", self.can_play())
            };
            ui.vertical_centered(|ui| {
                let button = theme::main_button(ui, label, ready, PLAY);
                self.main = button.sense.senses_click().then_some(button.id);
                if button.clicked() {
                    let ctx = ui.ctx().clone();
                    self.start(&ctx);
                }
                ui.label(RichText::new(line).size(12.5).color(color));
            });
        });
    }

    fn servers(&mut self, ui: &mut Ui) {
        let mut picked = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, server) in self.settings.servers.iter().enumerate() {
                let dot = match self.status.get(i) {
                    Some(Status::Online(_)) => GREEN,
                    Some(Status::Offline) => MUTED,
                    _ => AMBER,
                };
                let note = if server.is_here() { "Runs on your own PC".to_owned() } else { format!("{}:{}", server.host, server.first_port) };
                if theme::row(ui, &server.name, &note, dot, i == self.settings.selected).clicked() {
                    picked = Some(i);
                }
            }
            ui.add_space(4.0);
            if self.adding.is_some() {
                self.add_form(ui);
            } else {
                ui.horizontal(|ui| {
                    if ui.button("Add Server").clicked() {
                        self.adding = Some(Default::default());
                    }
                    if !self.selected().0.is_here() && ui.button("Remove").clicked() {
                        self.settings.servers.remove(self.settings.selected);
                        (self.settings.selected, self.last_check) = (0, None);
                        self.save();
                    }
                });
            }
        });
        if let Some(i) = picked {
            self.settings.selected = i;
            self.save();
        }
    }

    fn add_form(&mut self, ui: &mut Ui) {
        let Some((name, address)) = &mut self.adding else { return };
        ui.add(TextEdit::singleline(name).hint_text("Name").desired_width(f32::INFINITY));
        let field = ui.add(TextEdit::singleline(address).hint_text("IP or address").desired_width(f32::INFINITY));
        let (mut add, mut cancel) = (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)), false);
        ui.horizontal(|ui| {
            add |= ui.button("Add").clicked();
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            self.adding = None;
        } else if add {
            match Server::parse(name, address) {
                Ok(server) => {
                    self.settings.servers.push(server);
                    self.settings.selected = self.settings.servers.len() - 1;
                    (self.adding, self.message, self.last_check) = (None, None, None);
                    self.save();
                }
                Err(e) => self.message = Some(e.into()),
            }
        }
    }

    fn server(&mut self, ui: &mut Ui, all: Rect) {
        let inside = theme::window(ui.painter(), wide(all), "Your Server");
        let (left, right) = split(inside);
        let room = theme::column(ui.painter(), Rect::from_min_max(left.min, left.max - vec2(0.0, 96.0)), "Characters");
        within(ui, room, |ui| self.characters(ui));
        let room = theme::column(ui.painter(), Rect::from_min_max(pos2(left.left(), left.bottom() - 86.0), left.max), "Log");
        within(ui, room, |ui| {
            let log = self.local.as_ref().map(server::Running::log).unwrap_or_default();
            ScrollArea::both().id_salt("log").min_scrolled_height(20.0).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(log).monospace().color(SOFT)).extend());
            });
        });
        let there = server::folder();
        let (title, note, color) = match &self.local {
            Some(s) if s.ready() => ("Online", "Hit Play and you're in. Closing this window shuts it down.", GREEN),
            Some(_) => ("Starting up...", "Loading zones and NPCs, give it a few seconds.", AMBER),
            None if there.is_none() => ("Missing", "Can't find the server folder. Extract the whole download, then run it from there.", AMBER),
            None => ("Offline", "Runs on your PC. No subscription, no Daybreak login.", MUTED),
        };
        let room = theme::column(ui.painter(), Rect::from_min_max(right.min, right.max - vec2(0.0, 78.0)), "Status");
        within(ui, room, |ui| {
            ui.label(RichText::new(title).font(theme::square(24.0)).color(color));
            ui.label(note);
            ui.add_space(10.0);
            if ui.add_enabled(self.local.is_none(), egui::Checkbox::new(&mut self.settings.lan, "Open to other PCs on my network")).changed() {
                self.save();
            }
            if self.settings.lan {
                ui.label(RichText::new("One player at a time for now.").size(12.5).color(MUTED));
            }
            ui.add_space(12.0);
            theme::heading(ui, "Mod it");
            ui.label("It's all Python and JSON. Change a file, restart, see it in game.");
            if there.is_some() && ui.button("Open Server Folder").clicked() {
                record::open(there.as_ref().unwrap().as_os_str());
            }
        });
        within(ui, Rect::from_min_max(pos2(right.left(), right.bottom() - 74.0), right.max), |ui| {
            let on = self.local.is_some();
            let button = if on { theme::main_button(ui, "Stop", self.running.is_none(), DANGER) } else { theme::main_button(ui, "Start", there.is_some(), PLAY) };
            self.main = button.sense.senses_click().then_some(button.id);
            if button.clicked() && on {
                (self.local, self.play_when_ready, self.last_check) = (None, false, None);
            } else if button.clicked() {
                let ctx = ui.ctx().clone();
                self.start_server(&ctx);
            }
        });
    }

    fn show_character(&mut self, slot: Option<i64>) {
        (self.shown, self.sure) = (slot, None);
        self.level = self.character().map_or(1, |c| c.level);
    }

    fn character(&self) -> Option<&server::Character> {
        self.characters.iter().find(|c| Some(c.slot) == self.shown)
    }

    fn characters(&mut self, ui: &mut Ui) {
        let Some(c) = self.character().cloned() else {
            ui.label("No characters yet. Hit Play and make one.");
            return;
        };
        let all = ui.max_rect();
        let names = Rect::from_min_size(all.min, vec2(168.0, all.height()));
        within(ui, names, |ui| {
            ScrollArea::vertical().id_salt("characters").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                let mut show = None;
                for c in &self.characters {
                    if theme::choice(ui, &c.name, &format!("Level {} {}", c.level, c.power), Some(c.slot) == self.shown) {
                        show = Some(c.slot);
                    }
                }
                if show.is_some() {
                    self.show_character(show);
                }
            });
        });
        let sheet = Rect::from_min_max(pos2(names.right() + 14.0, all.top()), all.max);
        within(ui, sheet, |ui| self.sheet(ui, &c));
    }

    /// What there is to know about a character, and what can be done with it outside the game.
    fn sheet(&mut self, ui: &mut Ui, c: &server::Character) {
        let fact = |ui: &mut Ui, name: &str, text: &str| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            let paint = ui.painter().with_clip_rect(rect);
            paint.text(rect.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), MUTED);
            paint.text(rect.left_center() + vec2(74.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(&c.name).font(theme::square(18.0)).color(TEXT));
        ui.label(RichText::new(format!("Level {} {}", c.level, c.power)).color(SOFT));
        ui.add_space(3.0);
        fact(ui, "Mentor", &c.mentor);
        fact(ui, "Weapon", &c.weapon);
        fact(ui, "Movement", &c.movement);
        fact(ui, "Health", &format!("{}, power {}", c.health, c.power_pool));
        fact(ui, "Cash", &format!("${}", c.cash));
        fact(ui, "Logged off", &c.place);
        let mission = if c.mission.is_empty() { "None yet".to_owned() } else { format!("{}: {}", c.mission, c.step) };
        fact(ui, "Mission", &mission);
        ui.add_space(6.0);
        let (free, mut change) = (self.running.is_none() && !self.changing, None);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().slider_width = (ui.available_width() - 160.0).max(60.0);
            ui.add_enabled(free, egui::Slider::new(&mut self.level, 1..=30));
            if theme::small_button(ui, "Set Level", 92.0, free && self.level != c.level, theme::PICKED) {
                change = Some(Change::Level(self.level));
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = (ui.available_width() - 16.0) / 3.0;
            if theme::small_button(ui, "Copy", width, free, theme::PICKED) {
                change = Some(Change::Copy);
            }
            // These two can't be taken back, so they ask first.
            for (name, what) in [("Start Over", Change::StartOver), ("Delete", Change::Delete)] {
                let asked = self.sure == Some(what);
                if theme::small_button(ui, if asked { "Sure?" } else { name }, width, free, if asked { DANGER } else { theme::PICKED }) {
                    (self.sure, change) = if asked { (None, Some(what)) } else { (Some(what), change) };
                }
            }
        });
        if self.running.is_some() {
            ui.label(RichText::new("Playing right now. Hit F9 in game for the dev menu.").size(12.0).color(MUTED));
        } else if self.sure == Some(Change::StartOver) {
            ui.label(RichText::new("Back to level 1 on Brainiac's ship. Name, look and powers stay.").size(12.0).color(AMBER));
        }
        if let Some(what) = change {
            let slot = c.slot;
            (self.changing, self.message) = (true, None);
            self.background(ui.ctx(), move || Some(Event::Characters(server::change(slot, what).map_err(|e| e.to_string()))));
        }
    }

    fn footer(&mut self, ui: &mut Ui, all: Rect) {
        let area = Rect::from_min_max(pos2(all.left(), all.bottom() - 52.0), all.max);
        let (title, note, color) = match (&self.settings.game, &self.build) {
            (None, _) => ("DCUO not found", "Install it, or point me to the folder.", AMBER),
            (_, None) => ("Checking your DCUO install...", "", SOFT),
            (_, Some(Ok(Build::Supported))) => ("DCUO found", "Good to go.", GREEN),
            (_, Some(Ok(Build::Other))) => ("DCUO found", "The server hasn't been tested on this patch yet. Recording works.", GREEN),
            (_, Some(Ok(Build::Unknown))) => ("DCUO found", "New patch. Playing and recording need an app update first.", AMBER),
            (_, Some(Err(_))) => ("Couldn't read DCUO", "Pick the folder again.", AMBER),
        };
        let mut choose = false;
        within(ui, area.shrink2(vec2(20.0, 10.0)), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("GitHub").clicked() {
                    record::open(PROJECT_PAGE.as_ref());
                }
                let button = ui.button("Change Folder");
                choose = button.clicked();
                self.main = self.main.or(Some(button.id));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new(title).font(theme::square(14.0)).color(color));
                    ui.label(RichText::new(note).size(13.0).color(SOFT));
                });
            });
        });
        if choose {
            self.background(ui.ctx(), || Some(Event::Picked(rfd::FileDialog::new().set_title("Pick your DC Universe Online folder").pick_folder())));
        }
    }

    /// Full width art along the top, sinking into the dark below.
    fn backdrop(&self, ui: &Ui, all: Rect) {
        let paint = ui.painter();
        paint.rect_filled(all, 0, VOID);
        if let Some(art) = &self.art {
            // In a narrow, tall window it grows past the sides, or the lower half would be empty.
            let (picture, room) = (art.resolution_vec2(), all.size() - vec2(0.0, 40.0));
            let across = room.x / picture.x;
            let size = picture * (room.y / picture.y).clamp(across, across * 1.35); // more, and the heroes are out of sight
            let top = pos2(all.center().x, all.top() + 40.0);
            let at = Rect::from_min_size(top - vec2(size.x / 2.0, 0.0), size);
            paint.image(art.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            theme::fade_down(paint, Rect::from_min_max(pos2(all.left(), all.bottom().min(at.bottom()) - 170.0), pos2(all.right(), all.bottom().min(at.bottom()))), Color32::TRANSPARENT, VOID);
            theme::fade_down(paint, Rect::from_min_size(all.min + vec2(0.0, 40.0), vec2(all.width(), 110.0)), VOID, Color32::TRANSPARENT);
        }
        if self.screen != Screen::Play {
            paint.rect_filled(all, 0, Color32::from_rgba_unmultiplied(4, 14, 30, 120));
        }
    }
}

/// The window of the Server and Record screens.
fn wide(all: Rect) -> Rect {
    let side = ((all.width() - 1100.0) / 2.0).max(40.0);
    Rect::from_min_max(all.min + vec2(side, 140.0), all.max - vec2(side, 62.0))
}

/// The screens are drawn for a window of SIZE. A bigger one shows the same, enlarged.
fn fit(ctx: &egui::Context) {
    let real = ctx.content_rect().size() * ctx.zoom_factor();
    let zoom = (real.x / SIZE[0]).min(real.y / SIZE[1]).clamp(0.5, 6.0);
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

/// Room for a wide column and a narrow one.
fn split(inside: Rect) -> (Rect, Rect) {
    let x = inside.right() - 330.0;
    (Rect::from_min_max(inside.min, pos2(x - 10.0, inside.bottom())), Rect::from_min_max(pos2(x, inside.top()), inside.max))
}

fn within(ui: &mut Ui, area: Rect, body: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(area), body);
}

/// Shows where a controller is, also on the plain buttons and lists.
fn focus_ring(ctx: &egui::Context) {
    if let Some(at) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) {
        let top = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("focus")));
        top.rect_stroke(at.rect.expand(3.0), 2, Stroke::new(2.0, AMBER), egui::StrokeKind::Outside);
    }
}

/// A notice over the screen, just above the bottom.
fn message(ui: &mut Ui, all: Rect, text: &str) {
    let galley = ui.painter().layout(text.to_owned(), FontId::proportional(14.0), AMBER, 720.0);
    let back = Rect::from_center_size(pos2(all.center().x, all.bottom() - 72.0 - galley.size().y / 2.0), galley.size() + vec2(36.0, 18.0));
    ui.painter().rect(back, 1, Color32::from_rgba_unmultiplied(6, 20, 40, 246), Stroke::new(1.0, AMBER), egui::StrokeKind::Inside);
    ui.painter().galley(back.min + vec2(18.0, 9.0), galley, AMBER);
}

fn picture(bytes: &[u8]) -> Option<ColorImage> {
    let picture = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], &picture))
}

/// The big picture: the official launcher's own, read from the player's installed game, or ours if it isn't there.
fn art(game: Option<PathBuf>) -> Option<ColorImage> {
    let own = game.and_then(|g| std::fs::read(g.join("LaunchPad.libs/Web/images/login-background.png")).ok());
    own.and_then(|b| picture(&b)).or_else(|| picture(include_bytes!("../assets/street.jpg")))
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
        self.backdrop(ui, all);
        self.header(ui, all);
        match self.screen {
            Screen::Play => self.play(ui, all),
            Screen::Server => self.server(ui, all),
            Screen::Record => {
                let (left, right) = split(theme::window(ui.painter(), wide(all), "Record"));
                self.recorder.show(ui, left, right);
                self.main = self.recorder.main;
            }
        }
        self.footer(ui, all);
        if let Some(text) = &self.message {
            message(ui, all, text);
        }
        if let Some(main) = self.main.filter(|_| std::mem::take(&mut self.land)) {
            ui.memory_mut(|m| m.request_focus(main));
        }
        if self.controller.in_use() {
            focus_ring(ui.ctx());
        }
        if !self.settings.full_screen && !self.settings.maximized {
            ui.painter().rect_stroke(all, 0, Stroke::new(1.0, Color32::from_rgb(52, 92, 140)), egui::StrokeKind::Inside);
            edges(ui, all);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.recorder.window_closing();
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
        ["clean", input, output] => record::clean_file(input.as_ref(), output.as_ref()).map(|r| r.print()),
        _ => window().map_err(|e| std::io::Error::other(e.to_string())),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
