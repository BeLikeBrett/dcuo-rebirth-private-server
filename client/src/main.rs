#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop client for private DC Universe Online servers.
mod game;
mod settings;

use eframe::egui::{self, vec2, Align, Button, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui};
use game::Build;
use settings::{Server, Settings};
use std::path::PathBuf;
use std::process::Child;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use dcuo_app::{locate, theme::{self, *}};

const CHECK_EVERY: Duration = Duration::from_secs(15);

enum Event {
    Status(String, Option<Duration>),
    Checked(PathBuf, Result<Build, String>),
    Picked(Option<PathBuf>),
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Checking,
    Online(Duration),
    Offline,
}

struct Client {
    settings: Settings,
    status: Vec<Status>,
    build: Option<Result<Build, String>>,
    running: Option<Child>,
    adding: Option<(String, String)>,
    message: Option<String>,
    last_check: Option<Instant>,
    events: (Sender<Event>, Receiver<Event>),
}

impl Client {
    fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        let mut settings = Settings::load();
        if settings.game.as_ref().is_none_or(|g| !locate::exe(g).is_file()) {
            settings.game = locate::find();
        }
        let mut client = Self {
            status: Vec::new(),
            settings,
            build: None,
            running: None,
            adding: None,
            message: None,
            last_check: None,
            events: channel(),
        };
        client.save();
        client.check_game(ctx);
        client
    }

    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.message = Some(format!("Couldn't save your settings: {e}"));
        }
    }

    /// Runs slow work off the window's thread and wakes the window when it is done.
    fn background(&self, ctx: &egui::Context, work: impl FnOnce() -> Event + Send + 'static) {
        let (send, ctx) = (self.events.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(work());
            ctx.request_repaint();
        });
    }

    fn check_game(&mut self, ctx: &egui::Context) {
        self.build = None;
        if let Some(folder) = self.settings.game.clone() {
            self.background(ctx, move || {
                let result = game::build(&folder).map_err(|e| e.to_string());
                Event::Checked(folder, result)
            });
        }
    }

    fn check_servers(&mut self, ctx: &egui::Context) {
        self.last_check = Some(Instant::now());
        self.status.resize(self.settings.servers.len(), Status::Checking);
        for s in self.settings.servers.clone() {
            self.background(ctx, move || {
                let took = dcuo_net::probe::probe(&s.host, s.first_port..=s.last_port, Duration::from_secs(3));
                Event::Status(s.host, took.ok())
            });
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
                Event::Picked(Some(folder)) => match locate::from_picked(&folder) {
                    Some(found) => {
                        self.settings.game = Some(found);
                        self.message = None;
                        self.save();
                        self.check_game(ctx);
                    }
                    None => self.message = Some("DC Universe Online isn't in that folder. Pick the folder Steam installed it to.".into()),
                },
            }
        }
        if let Some(child) = &mut self.running {
            match child.try_wait() {
                Ok(None) => ctx.request_repaint_after(Duration::from_secs(1)),
                _ => self.running = None,
            }
        }
        if self.last_check.is_none_or(|t| t.elapsed() > CHECK_EVERY) && self.running.is_none() {
            self.check_servers(ctx);
        }
        ctx.request_repaint_after(CHECK_EVERY);
    }

    fn play(&mut self) {
        let Some(folder) = &self.settings.game else { return };
        let s = &self.settings.servers[self.settings.selected];
        let launch = game::Launch { game: folder, host: &s.host, ports: (s.first_port, s.last_port), session: &self.settings.player_key };
        self.message = None;
        match launch.start() {
            Ok(child) => self.running = Some(child),
            Err(e) => self.message = Some(format!("The game didn't start. {e}")),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.label(RichText::new("SERVERS").size(12.0).color(MUTED));
        ui.add_space(8.0);
        let mut picked = None;
        for (i, server) in self.settings.servers.iter().enumerate() {
            let status = self.status.get(i).copied().unwrap_or(Status::Checking);
            if server_row(ui, server, status, i == self.settings.selected).clicked() {
                picked = Some(i);
            }
            ui.add_space(4.0);
        }
        if let Some(i) = picked {
            self.settings.selected = i;
            self.save();
        }
        ui.add_space(6.0);
        if self.adding.is_none() && ui.add(Button::new(RichText::new("+  Add a server").color(SKY)).frame(false)).clicked() {
            self.adding = Some(Default::default());
        }
        self.add_form(ui);
    }

    fn add_form(&mut self, ui: &mut Ui) {
        let Some((name, address)) = &mut self.adding else { return };
        ui.label(RichText::new("Name").color(MUTED));
        ui.add(TextEdit::singleline(name).hint_text("My server").desired_width(f32::INFINITY));
        ui.label(RichText::new("Address").color(MUTED));
        let field = ui.add(TextEdit::singleline(address).hint_text("192.168.1.20").desired_width(f32::INFINITY));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(6.0);
        let (mut add, mut cancel) = (enter, false);
        ui.horizontal(|ui| {
            add |= ui.button("Add server").clicked();
            cancel = ui.add(Button::new("Cancel").frame(false)).clicked();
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

    fn main(&mut self, ui: &mut Ui) {
        let at = self.settings.selected;
        let server = self.settings.servers[at].clone();
        let status = self.status.get(at).copied().unwrap_or(Status::Checking);
        ui.add_space(28.0);
        ui.label(RichText::new(&server.name).size(38.0).strong().color(TEXT));
        let ports = format!("{}:{}-{}", server.host, server.first_port, server.last_port);
        ui.label(RichText::new(ports).monospace().color(MUTED));
        ui.add_space(14.0);
        ui.label(match status {
            Status::Checking => RichText::new("Checking the server…").color(MUTED),
            Status::Online(t) => RichText::new(format!("Online, answered in {} ms", t.as_millis().max(1))).color(GREEN),
            Status::Offline => RichText::new("Not answering. Start the server, then try again.").color(AMBER),
        });
        ui.add_space(26.0);

        let running = self.running.is_some();
        let label = if running { "Game is running" } else { "Play" };
        let ready = !running && self.settings.game.is_some();
        let button = Button::new(RichText::new(label).size(22.0).strong().color(if ready { NIGHT } else { MUTED }))
            .fill(if ready { GOLD } else { PANEL }).corner_radius(CornerRadius::same(6)).min_size(vec2(230.0, 58.0));
        let centred = Layout::centered_and_justified(egui::Direction::TopDown);
        if ui.allocate_ui_with_layout(vec2(230.0, 58.0), centred, |ui| ui.add_enabled(ready, button)).inner.clicked() {
            self.play();
        }
        if let Some(text) = &self.message {
            ui.add_space(12.0);
            ui.label(RichText::new(text).color(AMBER));
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if self.settings.servers.len() > 1 {
                ui.add_space(4.0);
                if ui.add(Button::new(RichText::new("Remove this server").color(MUTED)).frame(false)).clicked() {
                    self.settings.servers.remove(at);
                    self.settings.selected = at.min(self.settings.servers.len() - 1);
                    self.last_check = None;
                    self.save();
                }
            }
            self.game_card(ui);
        });
    }

    fn game_card(&mut self, ui: &mut Ui) {
        let (title, note, color) = match (&self.settings.game, &self.build) {
            (None, _) => ("Game not found", "Install DC Universe Online from Steam, or choose its folder.", AMBER),
            (_, None) => ("Checking your game…", "", MUTED),
            (_, Some(Ok(Build::Supported))) => ("Game ready", "Version from 1 October 2026", GREEN),
            (_, Some(Ok(Build::Other))) => ("Different game version", "Servers are made for the 1 October 2026 version. This one may not connect.", AMBER),
            (_, Some(Err(e))) => ("Couldn't read the game", e.as_str(), AMBER),
        };
        let mut choose = false;
        Frame::new().fill(PANEL).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(14)).show(ui, |ui| {
            let row = vec2(ui.available_width(), 44.0);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                choose = ui.button("Choose folder").clicked();
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.label(RichText::new(title).strong().color(color));
                    if !note.is_empty() {
                        ui.label(RichText::new(note).color(MUTED));
                    }
                });
            });
        });
        if choose {
            let ctx = ui.ctx().clone();
            self.background(&ctx, || Event::Picked(rfd::FileDialog::new().set_title("Choose the DC Universe Online folder").pick_folder()));
        }
    }
}

fn server_row(ui: &mut Ui, server: &Server, status: Status, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let fill = if selected { RAISED } else if response.hovered() { PANEL } else { NIGHT };
    let paint = ui.painter();
    paint.rect_filled(rect, CornerRadius::same(6), fill);
    if response.has_focus() {
        paint.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5, SKY), StrokeKind::Inside);
    }
    let dot = match status {
        Status::Online(_) => GREEN,
        Status::Offline => AMBER,
        Status::Checking => MUTED,
    };
    paint.circle_filled(rect.left_center() + vec2(16.0, 0.0), 4.0, dot);
    let text = paint.with_clip_rect(rect.shrink(8.0));
    let color = if selected { TEXT } else { SOFT };
    text.text(rect.left_center() + vec2(32.0, 0.0), egui::Align2::LEFT_CENTER, &server.name, egui::FontId::proportional(15.0), color);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &server.name));
    response
}

impl eframe::App for Client {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.handle(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        egui::Panel::left("servers").exact_size(230.0).resizable(false).show_separator_line(false)
            .frame(Frame::new().fill(NIGHT).inner_margin(Margin::same(16)))
            .show(ui, |ui| egui::ScrollArea::vertical().show(ui, |ui| self.sidebar(ui)));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(DEEP).inner_margin(Margin::symmetric(32, 18)))
            .show(ui, |ui| {
                theme::skyline(ui.painter(), ui.clip_rect());
                self.main(ui);
            });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("DCUO Rebirth").with_app_id("dcuo-rebirth")
            .with_inner_size([860.0, 540.0]).with_min_inner_size([680.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native("dcuo-rebirth", options, Box::new(|cc| Ok(Box::new(Client::new(&cc.egui_ctx)))))
}
