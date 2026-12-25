//! What the launcher looks like: the frame that is always there, and the pages inside it.
use crate::game::Build;
use crate::scene::Parts;
use crate::server::{self, Change};
use crate::settings::{Prompts, Server};
use crate::style::{self, *};
use crate::{progress, record, update, Event, Going, Launcher, Screen, Status, JUST_NOW, PROJECT_PAGE, SCREENS};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder,
    ViewportCommand,
};
use std::time::Duration;

impl Screen {
    fn name(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Record => "Record",
            Self::Characters => "Characters",
            Self::Progress => "Progress",
            Self::Servers => "Servers",
            Self::Settings => "Settings",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Home,
            Self::Record => Icon::Record,
            Self::Characters => Icon::Hero,
            Self::Progress => Icon::Progress,
            Self::Servers => Icon::Servers,
            Self::Settings => Icon::Settings,
        }
    }
}

fn within<R>(ui: &mut Ui, area: Rect, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(area), body).inner
}

/// What the strip at the bottom says.
struct Now {
    line: String,
    note: String,
    color: Color32,
    /// How far something is that takes a moment.
    busy: Option<f32>,
    /// How full the bar is.
    done: f32,
}

impl Launcher {
    pub fn draw(&mut self, ui: &mut Ui, all: Rect) {
        let ctx = ui.ctx().clone();
        style::set_pad(&ctx, self.controller.in_use());
        let parts = Parts::of(all, self.updater.button().is_some());
        let moving = self.settings.motion && self.is_watched(&ctx);
        self.scene.show(ui, &self.paints, all, &parts, moving);
        let asked = self.trouble.is_some();
        ui.add_enabled_ui(!asked, |ui| {
            self.head(ui, &parts);
            // A wide window leaves room at both sides instead of stretching every line.
            let room = parts.body.shrink2(if parts.small { vec2(8.0, 8.0) } else { vec2(16.0, 14.0) });
            let room = Rect::from_center_size(room.center(), vec2(room.width().min(1400.0), room.height()));
            match self.screen {
                Screen::Home => self.home(ui, &parts),
                Screen::Characters => self.characters(ui, room),
                Screen::Progress => {
                    let halves = self.scene.halves(ui.painter(), &self.paints, room);
                    if self.progress.show(ui, &self.paints, halves) {
                        self.show_screen(&ctx, Screen::Record);
                    }
                }
                Screen::Servers => self.servers(ui, room),
                Screen::Record => {
                    self.recorder.use_game(&self.settings.game);
                    let more = self.recorder.show(ui, &self.paints, &self.scene, room, &self.progress);
                    self.main = self.recorder.main.or(self.main);
                    if more {
                        self.progress.show_wanted();
                        self.show_screen(&ctx, Screen::Progress);
                    }
                }
                Screen::Settings => self.options(ui, room),
            }
            self.foot(ui, &parts);
        });
        if asked {
            self.trouble(ui, all);
        } else if let Some(text) = self.message.clone() {
            self.toast(ui, parts.foot.top(), all, &text);
        }
        self.paints.grain(ui.painter(), all, 23);
    }

    /// The logo, the names of the pages, and the window's own three buttons. All of it moves the window.
    fn head(&mut self, ui: &mut Ui, parts: &Parts) {
        let drag = ui.interact(Rect::from_min_max(parts.head.min, parts.tabs.max), ui.scope_id().with("top"), Sense::CLICK | Sense::DRAG);
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.settings.maximized));
        } else if drag.drag_started() && !self.settings.full_screen {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let shape = self.logo.resolution_vec2();
        let left = parts.head.left() + if parts.small { 12.0 } else { 22.0 };
        // In a big window the logo has the room up to the first button.
        let wide = if parts.small { 0.74 * parts.head.height() * shape.x / shape.y } else { (parts.tabs.left() - left - 24.0).min(234.0) };
        let size = vec2(wide, wide * shape.y / shape.x);
        let at = Rect::from_min_size(pos2(left, parts.head.center().y - size.y / 2.0 + 1.0), size);
        ui.painter().image(self.logo.id(), at, style::whole(), Color32::from_rgb(246, 240, 226));

        within(ui, Rect::from_min_size(parts.head.right_top() + vec2(-104.0, 7.0), vec2(93.0, 22.0)), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if style::corner(ui, &self.paints, Corner::Close) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                let big = self.settings.maximized || self.settings.full_screen;
                if style::corner(ui, &self.paints, if big { Corner::Restore } else { Corner::Maximise }) {
                    if self.settings.full_screen {
                        self.full_screen(ui.ctx(), false);
                    } else {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!big));
                    }
                }
                if style::corner(ui, &self.paints, Corner::Minimise) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            });
        });
        self.tabs(ui, parts);
    }

    fn tabs(&mut self, ui: &mut Ui, parts: &Parts) {
        let wide = parts.tabs.width() / SCREENS.len() as f32;
        let size = if parts.small { 12.0f32.min(wide * 0.13) } else { 14.0f32.min(wide * 0.125) };
        for (i, screen) in SCREENS.into_iter().enumerate() {
            let rect = Rect::from_min_size(parts.tabs.min + vec2(wide * i as f32, 0.0), vec2(wide, parts.tabs.height()));
            let here = self.screen == screen;
            let r = style::tab(ui, &self.paints, rect, screen.icon(), screen.name(), here, size);
            if screen == Screen::Record && self.recorder.is_recording() {
                style::light_dot(ui.painter(), rect.right_top() + vec2(-17.0, 17.0), RED);
            }
            if r.clicked() && !here {
                self.show_screen(&ui.ctx().clone(), screen);
                self.land = self.controller.in_use();
            }
        }
        // Only there when there is something new, so it is noticed.
        if let Some((label, note, on)) = self.updater.button() {
            let rect = Rect::from_min_size(parts.tabs.right_top(), vec2(wide, parts.tabs.height()));
            let r = style::tab_of(ui, &self.paints, rect, style::Icon::Update, &label, true, size, mix(GREEN, VOID, 0.38)).on_hover_text(note);
            if r.clicked() && on {
                self.message = None;
                let outcome = self.updater.press(ui.ctx(), self.is_busy());
                self.updated(&ui.ctx().clone(), outcome);
            }
        }
    }

    fn now(&self) -> Now {
        let (server, status) = self.selected();
        let own = server.is_here() && server::folder().is_some();
        let now = |line: &str, note: &str, color| Now { line: line.to_owned(), note: note.to_owned(), color, busy: None, done: if color == RED { 0.0 } else { 1.0 } };
        let busy = |line: &str, done: f32| Now { line: line.to_owned(), note: "Changed your mind? Hit Stop.".to_owned(), color: CYAN, busy: Some(done), done };
        if self.settings.game.is_none() {
            return now("Can't find DCUO on this PC", "Pick its folder in Settings.", RED);
        }
        if let Some(game) = self.running.as_ref().filter(|g| !g.process.is_up()) {
            return busy("Starting DCUO...", 0.55 + 0.43 * (1.0 - (-game.since.elapsed().as_secs_f32() / 5.0).exp()));
        }
        if self.running.is_some() {
            return now("DCUO is running", if own { "F9 in the game opens the dev menu." } else { "Have fun." }, GREEN);
        }
        match self.going {
            Going::Asking => return busy(&format!("Connecting to {}...", server.name), 0.12),
            // It can't tell how far it is, so this only gets slower and slower.
            Going::Loading(since) => return busy("Loading the world...", 0.12 + 0.42 * (1.0 - (-since.elapsed().as_secs_f32() / 4.0).exp())),
            Going::Nowhere => {}
        }
        let ready = |note: &str| now("Ready to play", note, GREEN);
        match (&self.local, status) {
            (Some(s), _) if own && !s.ready() => busy("Loading the world...", 0.5),
            _ if own => ready(if self.listed && self.characters.is_empty() { "Make your first hero." } else { "" }),
            (_, Status::Online(t)) => ready(&format!("{} answers in {} ms.", server.name, t.as_millis().max(1))),
            (_, Status::Checking) => busy(&format!("Checking {}...", server.name), 0.3),
            (_, Status::Offline) => now(&format!("{} is offline", server.name), "Pick another server, or try again later.", RED),
        }
    }

    /// Always there: how it stands with the bar below it, and Play beside them. All of it in the middle of the window.
    fn foot(&mut self, ui: &mut Ui, parts: &Parts) {
        let (at, small) = (parts.foot, parts.small);
        let now = self.now();
        // In line with the page above: Play below the cards at the right, the rest below the news and the picture.
        let side = if small { 140.0 } else { side_of(at.width()) };
        let all = at.shrink2(vec2(if small { 13.0 } else { 15.0 }, 0.0));
        let size = if small { vec2(140.0, 46.0) } else { vec2((side - 24.0).min(240.0), 56.0) };
        let button = Rect::from_center_size(pos2(all.right() - side / 2.0, at.center().y + 1.0), size);
        // Play turns into Stop as soon as something is on its way.
        let (what, can) = if self.running.is_some() || self.going != Going::Nowhere { (Big::Stop, !self.just_started()) } else { (Big::Play, self.can_play()) };
        let r = style::play(ui, &self.paints, button, what, can);
        if can {
            self.main = self.main.or(Some(r.id));
        }
        if self.just_started() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if r.clicked() {
            let ctx = ui.ctx().clone();
            match what {
                Big::Play => self.start(&ctx),
                Big::Stop => self.stop(),
            }
        }

        let (left, right) = (all.left() + 1.0, all.right() - side - if small { 14.0 } else { 13.0 });
        let (up, down) = (at.center().y - if small { 12.0 } else { 16.0 }, at.center().y + if small { 13.0 } else { 15.0 });
        let thick = if small { 8.5 } else { 11.0 };
        let bar = Rect::from_min_max(pos2(left + 1.0, down - thick), pos2(right - 1.0, down + thick));
        let shine = now.busy.map(|_| (ui.input(|i| i.time) * 0.7).fract() as f32);
        let color = match now.color { GREEN => GREEN, GOLD => GOLD, _ => mix(BLUE, CYAN, 0.35) };
        style::power_bar(ui.painter(), &self.paints, bar, now.done, color, shine);
        if shine.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }

        let paint = ui.painter();
        style::light_dot(paint, pos2(left + 7.0, up), now.color);
        let font = strong(if small { 14.5 } else { 16.0 });
        let used = paint.layout_no_wrap(now.line.clone(), font.clone(), WHITE).size().x + 22.0;
        let mut end = right;
        if !small {
            // The server Play goes to, at the end of the line.
            let start = self.pick_server(ui, pos2(right - 2.0, up));
            end = style::write(ui.painter(), pos2(start - 9.0, up), Align2::RIGHT_CENTER, "Server", text(14.5), SOFT).left() - 20.0;
        }
        let paint = ui.painter();
        style::short(paint, pos2(left + 22.0, up), &now.line, font, WHITE, end - left - 22.0);
        // What else there is to say, if it fits.
        let room = end - left - used - 14.0;
        if self.controller.in_use() && self.running.is_none() && !small && room > 320.0 {
            self.hints(ui, pos2(left + used + 18.0, up));
        } else if room > 104.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(now.note.clone(), text(14.0), SOFT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let note = paint.layout_job(job);
            // Beside the server it would read as if it belonged to it.
            let x = if small { right - note.size().x } else { left + used + 14.0 };
            paint.galley(pos2(x, up - note.size().y / 2.0), note, SOFT);
        }
    }

    /// The name of the server with an arrow, ending at a point, and the list of all of them when it is clicked. Says where
    /// it begins.
    fn pick_server(&mut self, ui: &Ui, end: Pos2) -> f32 {
        let mut picked = self.settings.selected;
        let name = ui.painter().layout_no_wrap(self.settings.servers[picked].name.clone(), strong(14.5), WHITE);
        let left = end.x - 17.0 - name.size().x;
        let r = ui.interact(Rect::from_min_max(pos2(left - 6.0, end.y - 14.0), end + vec2(4.0, 14.0)), ui.scope_id().with("server"), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Server"));
        let color = mix(WHITE, CYAN, style::lit(ui, &r));
        let paint = ui.painter();
        paint.galley_with_override_text_color(pos2(left, end.y - name.size().y / 2.0), name, color);
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
        let turn = if open { -1.0 } else { 1.0 };
        paint.add(egui::Shape::convex_polygon(vec![end + vec2(-10.0, -2.5 * turn), end + vec2(0.0, -2.5 * turn), end + vec2(-5.0, 3.0 * turn)], mix(CYAN, WHITE, 0.15), Stroke::NONE));
        let mut more = false;
        egui::Popup::menu(&r).align(egui::RectAlign::TOP_END).gap(10.0).frame(egui::Frame::NONE).show(|ui| {
            style::list(ui, &self.paints, 208.0, |ui| {
                for (i, s) in self.settings.servers.iter().enumerate() {
                    let lamp = match self.status.get(i) {
                        _ if s.is_here() => if server::folder().is_some() { GREEN } else { RED },
                        Some(Status::Online(_)) => GREEN,
                        Some(Status::Offline) => RED,
                        _ => DIM,
                    };
                    if style::choice(ui, &self.paints, &s.name, Some(lamp), i == picked).clicked() {
                        picked = i;
                    }
                }
                more = style::choice(ui, &self.paints, "Add a server", None, false).clicked();
            });
        });
        if more {
            self.show_screen(&ui.ctx().clone(), Screen::Servers);
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
        if picked != self.settings.selected {
            self.settings.selected = picked;
            self.save();
        }
        left
    }

    /// What the buttons of the controller do here.
    fn hints(&self, ui: &Ui, at: Pos2) {
        let ps = match self.settings.prompts {
            Prompts::Xbox => false,
            Prompts::Ps4 | Prompts::Ps5 => true,
            _ => self.controller.name().is_some_and(|n| n.starts_with("PS")),
        };
        let paint = ui.painter();
        let mut x = at.x;
        for (glyph, what) in [(Glyph::Confirm, "Select"), (Glyph::Back, "Back"), (Glyph::Shoulders, "Switch page"), (Glyph::Start, "Play")] {
            if glyph == Glyph::Back && self.screen == Screen::Home && self.trouble.is_none() {
                continue;
            }
            let end = style::glyph(paint, pos2(x, at.y), glyph, ps);
            x = style::write(paint, pos2(end + 6.0, at.y), Align2::LEFT_CENTER, what, text(14.0), SOFT).right() + 16.0;
        }
    }

    /// The first page: the picture with why recording matters in the middle, the news at its left, the hero and the goal
    /// at its right.
    fn home(&mut self, ui: &mut Ui, parts: &Parts) {
        let body = Rect::from_min_max(parts.body.min + vec2(1.0, 0.0), parts.body.max - vec2(1.0, 0.0));
        if parts.small {
            let high = (body.height() * 0.52).max(118.0);
            let (picture, below) = body.split_top_bottom_at_y(body.top() + high);
            self.poster(ui, picture, true);
            if below.height() > 40.0 {
                within(ui, below.shrink2(vec2(13.0, 8.0)), |ui| self.news(ui));
            }
            return;
        }
        let gap = 12.0;
        let room = body.shrink2(vec2(14.0, 14.0));
        let side = side_of(body.width() + 2.0);
        let (news, rest) = room.split_left_right_at_x(room.left() + side);
        let (middle, right) = rest.split_left_right_at_x(rest.right() - side);
        style::card(ui.painter(), &self.paints, news);
        within(ui, Rect::from_min_max(news.min + vec2(16.0, 9.0), news.max - vec2(9.0, 11.0)), |ui| {
            let top = style::heading(ui, "News");
            if self.live.reached {
                style::live(ui, top.with_max_x(top.right() - 8.0));
            }
            ui.add_space(5.0);
            self.news(ui);
        });
        self.poster(ui, middle.shrink2(vec2(gap, 1.0)), false);
        // A hero with nothing to tell but where they are needs less room than the goal with all its parts.
        let (hero, goal) = right.split_top_bottom_at_y(right.top() + if right.height() > 640.0 { 336.0 } else { (right.height() * 0.42).max(190.0) });
        self.hero_card(ui, hero.with_max_y(hero.bottom() - gap / 2.0));
        self.goal_card(ui, goal.with_min_y(goal.top() + gap / 2.0));
    }

    /// The newest is at the top, and that is what you see when you come here.
    fn news(&self, ui: &mut Ui) {
        let mut list = ScrollArea::vertical().id_salt("news").auto_shrink([false, false]);
        if self.arrived.is_some_and(|t| t.elapsed() < JUST_NOW) {
            list = list.vertical_scroll_offset(0.0);
        }
        list.show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 12.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for item in &self.news {
                ui.label(RichText::new(&item.day).font(strong(13.5)).color(if item.day.starts_with("Still") { GOLD } else { CYAN }));
                ui.label(RichText::new(&item.title).font(strong(16.5)).color(WHITE));
                ui.label(RichText::new(&item.words).size(14.5).color(mix(SOFT, WHITE, 0.25)));
                ui.add_space(12.0);
            }
        });
    }

    /// The key art, and the one thing we'd like everybody to do.
    fn poster(&mut self, ui: &mut Ui, at: Rect, small: bool) {
        let recording = self.recorder.is_recording();
        let (name, words, press) = if recording {
            ("You're recording", "Play DCUO like normal. Hit Stop when you're done.", "Open Record")
        } else {
            ("Help bring DCUO to the community", "Turn on Record, then play the official game. What you play there can be built here.", "Record")
        };
        let button = vec2(if recording { 176.0 } else { 132.0 }, 41.0);
        let wide = if small { at.width() - button.x - 46.0 } else { (at.width() - 50.0).min(430.0) };
        let mut job = egui::text::LayoutJob::simple(words.to_owned(), text(if small { 14.0 } else { 15.5 }), mix(SOFT, WHITE, 0.7), wide);
        job.halign = if small { Align::LEFT } else { Align::Center };
        let words = ui.painter().layout_job(job);
        let paint = ui.painter().clone();
        let place = if small {
            let top = at.bottom() - 10.0 - words.size().y;
            self.scene.banner(&paint, &self.paints, at, 0.0, (top - 44.0).max(at.top()));
            style::shaded(&paint, pos2(at.left() + 13.0, top - 14.0), Align2::LEFT_CENTER, name, title(18.0), WHITE);
            paint.galley(pos2(at.left() + 13.0, top), words, WHITE);
            Rect::from_min_size(pos2(at.right() - 13.0 - button.x, at.bottom() - 10.0 - button.y), button)
        } else {
            let middle = at.center().x;
            let place = Rect::from_center_size(pos2(middle, at.bottom() - 20.0 - button.y / 2.0), button);
            let top = place.top() - 13.0 - words.size().y;
            self.scene.banner(&paint, &self.paints, at, 11.0, (top - 112.0).max(at.top()));
            style::shaded(&paint, pos2(middle, top - 21.0), Align2::CENTER_CENTER, name, title(26.0), WHITE);
            paint.galley(pos2(middle, top), words, WHITE);
            place
        };
        let r = within(ui, place, |ui| ui.with_layout(Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| style::button(ui, &self.paints, press, if recording { Kind::Stop } else { Kind::Main }, true)).inner);
        if r.clicked() {
            self.show_screen(&ui.ctx().clone(), Screen::Record);
        }
    }

    fn hero_card(&mut self, ui: &mut Ui, at: Rect) {
        style::card(ui.painter(), &self.paints, at);
        let hero = self.characters.iter().find(|c| c.last).or(self.characters.first()).cloned();
        let open = within(ui, at.shrink2(vec2(16.0, 9.0)), |ui| {
            style::heading(ui, if hero.as_ref().is_some_and(|c| c.last) { "Last played" } else { "Your hero" });
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(2.0);
            let Some(c) = hero else {
                if self.listed {
                    ui.label("No hero yet. Hit Play and make one.");
                }
                return false;
            };
            let wide = ui.available_width();
            let (line, _) = ui.allocate_exact_size(vec2(wide, 27.0), Sense::hover());
            style::short(ui.painter(), line.left_center(), &c.name, title(22.0), WHITE, wide);
            ui.label(RichText::new(format!("Level {} {}", c.level, c.power)).font(strong(15.0)).color(CYAN));
            ui.add(egui::Label::new(RichText::new(&c.place).size(14.5)).truncate());
            if !c.mission.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(&c.mission).font(strong(14.5)));
                ui.label(RichText::new(&c.step).size(14.5).color(SOFT));
            }
            if at.bottom() - ui.cursor().top() > 150.0 {
                ui.add_space(8.0);
                for (name, value) in [("Health", grouped(c.health)), ("Power", grouped(c.power_pool)), ("Cash", format!("${}", grouped(c.cash)))] {
                    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                    style::write(ui.painter(), line.left_center(), Align2::LEFT_CENTER, name, text(14.5), SOFT);
                    style::write(ui.painter(), line.right_center(), Align2::RIGHT_CENTER, &value, strong(14.5), WHITE);
                }
            }
            card_button(ui, &self.paints, at, "Characters")
        });
        if open {
            self.show_screen(&ui.ctx().clone(), Screen::Characters);
        }
    }

    fn goal_card(&mut self, ui: &mut Ui, at: Rect) {
        style::card(ui.painter(), &self.paints, at);
        let open = within(ui, at.shrink2(vec2(16.0, 9.0)), |ui| {
            let top = style::heading(ui, "We're building");
            if self.live.reached {
                style::live(ui, top);
            }
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add_space(2.0);
            let Some((goal, n)) = self.progress.first_goal() else { return false };
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            style::short(ui.painter(), line.left_center(), &goal.title, strong(17.0), WHITE, line.width());
            ui.add_space(3.0);
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            progress::meter(ui.painter(), bar.shrink2(vec2(3.0, 1.5)), n);
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{} of {} work, {} are being built", n.works, n.all, n.building)).size(14.5));
            ui.add_space(5.0);
            let room = ((at.bottom() - 54.0 - ui.cursor().top()) / 25.0).max(0.0) as usize;
            for t in goal.things.iter().take(room) {
                let (line, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                progress::sign(ui.painter(), line.left_center() + vec2(9.0, 0.0), t.state);
                style::short(ui.painter(), line.left_center() + vec2(26.0, 0.0), &t.name, text(14.5), if t.state == progress::State::Works { WHITE } else { SOFT }, line.width() - 26.0);
                r.on_hover_text(&t.name);
            }
            card_button(ui, &self.paints, at, "All Progress")
        });
        if open {
            self.show_screen(&ui.ctx().clone(), Screen::Progress);
        }
    }

    /// Covers everything until it is dealt with.
    fn trouble(&mut self, ui: &mut Ui, all: Rect) {
        let Some(trouble) = &self.trouble else { return };
        let (name, words, again, log) = (trouble.title, trouble.text.clone(), trouble.again, trouble.log.clone());
        ui.painter().rect_filled(all, 0, dark(190));
        let wide = 480f32.min(all.width() - 30.0);
        let galley = ui.painter().layout(words, text(15.5), WHITE, wide - 48.0);
        let rect = Rect::from_center_size(all.center(), vec2(wide, 152.0 + galley.size().y));
        let paint = ui.painter();
        paint.add(egui::Shape::convex_polygon(cut(rect.expand(3.0), 13.0), VOID, Stroke::NONE));
        paint.add(self.paints.plate(&cut(rect, 12.0), NAVY, Stroke::new(1.8, Color32::from_rgb(196, 96, 80))));
        let bar = Rect::from_min_size(rect.min, vec2(wide, 46.0));
        let c = 12.0;
        let top = vec![pos2(bar.left() + c, bar.top()), pos2(bar.right() - c, bar.top()), pos2(bar.right(), bar.top() + c), bar.right_bottom(), bar.left_bottom(), pos2(bar.left(), bar.top() + c)];
        paint.add(self.paints.plate(&top, Color32::from_rgb(150, 48, 40), Stroke::new(1.8, Color32::from_rgb(196, 96, 80))));
        style::shaded(paint, bar.left_center() + vec2(20.0, 1.0), Align2::LEFT_CENTER, name, title(19.0), WHITE);
        paint.galley(pos2(rect.left() + 24.0, bar.bottom() + 20.0), galley, WHITE);
        let (mut close, mut retry, mut read) = (false, false, false);
        within(ui, Rect::from_min_max(pos2(rect.left() + 20.0, rect.bottom() - 62.0), rect.max - vec2(22.0, 16.0)), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if again {
                    let b = style::button(ui, &self.paints, "Try Again", Kind::Main, true);
                    (self.main, retry) = (Some(b.id), b.clicked());
                }
                let b = style::button(ui, &self.paints, "Close", Kind::Plain, true);
                if !again {
                    self.main = Some(b.id);
                }
                close = b.clicked();
                if log.is_some() {
                    read = style::button(ui, &self.paints, "Copy Log", Kind::Plain, true).clicked();
                }
            });
        });
        self.land |= self.controller.in_use() && ui.memory(|m| m.focused()).is_none();
        if read {
            ui.ctx().copy_text(log.unwrap_or_default());
        }
        if close || retry {
            self.trouble = None;
        }
        if retry {
            let ctx = ui.ctx().clone();
            self.start(&ctx);
        }
    }

    /// A word about something that didn't work, until the next thing is done.
    fn toast(&mut self, ui: &mut Ui, above: f32, all: Rect, what: &str) {
        let galley = ui.painter().layout(what.to_owned(), text(15.0), WHITE, 560f32.min(all.width() - 80.0));
        let size = galley.size() + vec2(46.0, 20.0);
        let rect = Rect::from_min_size(pos2(all.center().x - size.x / 2.0, above - size.y - 10.0), size);
        let paint = ui.painter();
        paint.add(self.paints.plate(&cut(rect, 7.0), NAVY, Stroke::new(1.8, GOLD)));
        style::light_dot(paint, pos2(rect.left() + 16.0, rect.center().y), GOLD);
        paint.galley(rect.min + vec2(30.0, 10.0), galley, WHITE);
        if ui.interact(rect, ui.scope_id().with("toast"), Sense::click()).clicked() {
            self.message = None;
        }
    }

    fn characters(&mut self, ui: &mut Ui, room: Rect) {
        let Some(c) = self.character().cloned() else {
            self.scene.panel(ui.painter(), &self.paints, room);
            within(ui, room.shrink(20.0), |ui| {
                ui.label(RichText::new("No characters yet").font(title(20.0)));
                ui.label("Hit Play and make one. It's saved on this PC and shows up here.");
            });
            return;
        };
        let [names, sheet] = self.scene.halves(ui.painter(), &self.paints, room);
        within(ui, names, |ui| {
            ScrollArea::vertical().id_salt("characters").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let mut show = None;
                for c in &self.characters {
                    if style::entry(ui, &self.paints, &c.name, &format!("Level {} {}", c.level, c.power), if c.testing { Mark::Lamp(GOLD) } else { Mark::None }, Some(c.slot) == self.shown).clicked() {
                        show = Some(c.slot);
                    }
                }
                if show.is_some() {
                    self.show_character(show);
                }
            });
        });
        within(ui, sheet, |ui| {
            ScrollArea::vertical().id_salt("sheet").auto_shrink([false, false]).show(ui, |ui| self.sheet(ui, &c));
        });
    }

    /// What there is to know about a character, and what can be done with it outside the game.
    fn sheet(&mut self, ui: &mut Ui, c: &server::Character) {
        ui.set_max_width(ui.available_width() - 10.0);
        let wide = ui.available_width();
        let (line, _) = ui.allocate_exact_size(vec2(wide, 30.0), Sense::hover());
        style::short(ui.painter(), line.left_center(), &c.name, title(25.0), WHITE, line.width());
        ui.label(RichText::new(format!("Level {} {} {}", c.level, c.power, c.team.to_lowercase())).font(strong(16.0)).color(CYAN));
        ui.add_space(5.0);
        let (bar, _) = ui.allocate_exact_size(vec2(wide, 17.0), Sense::hover());
        let [have, need] = c.xp;
        style::bar(ui.painter(), bar.shrink2(vec2(3.0, 1.0)), if need > 0 { have as f32 / need as f32 } else { 0.0 }, mix(BLUE, CYAN, 0.35), None);
        style::note(ui, &if c.level >= 30 { "Top level for now.".to_owned() } else { format!("{} of {} XP to level {}", grouped(have), grouped(need), c.level + 1) });
        ui.add_space(8.0);

        let (mentor, origin) = c.mentor.split_once(" (").map_or((c.mentor.as_str(), ""), |(m, o)| (m, o.trim_end_matches(" Origin)")));
        let build = [("Mentor", mentor.to_owned()), ("Origin", origin.to_owned()), ("Weapon", c.weapon.clone()), ("Movement", c.movement.clone())];
        let numbers = [("Health", grouped(c.health)), ("Power", grouped(c.power_pool)), ("Cash", format!("${}", grouped(c.cash))), ("Skill points", c.skill_points.to_string())];
        let mission = if c.mission.is_empty() { "None".to_owned() } else { c.mission.clone() };
        let story = [("Logged off in", c.place.clone()), ("On mission", mission), ("Next step", c.step.clone()), ("Finished", match c.finished.len() { 0 => "Nothing yet".to_owned(), 1..=3 => c.finished.join(", "), n => format!("{}, and {} more", c.finished[n - 1], n - 1) })];
        let bar = [("On the bar", if c.abilities.is_empty() { "Nothing yet".to_owned() } else { c.abilities.join(", ") })];
        let list = |ui: &mut Ui, name: &str, rows: &[(&str, String)]| {
            style::heading(ui, name);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            for (name, what) in rows.iter().filter(|(_, what)| !what.is_empty()) {
                ui.horizontal_top(|ui| {
                    let (label, _) = ui.allocate_exact_size(vec2(112.0, 25.0), Sense::hover());
                    style::write(ui.painter(), label.left_center(), Align2::LEFT_CENTER, name, text(14.5), SOFT);
                    ui.vertical(|ui| {
                        ui.add_space(3.0);
                        ui.add(egui::Label::new(RichText::new(what).font(strong(15.0)).color(WHITE)).wrap());
                        ui.add_space(3.0);
                    });
                });
            }
        };
        if wide > 500.0 {
            ui.spacing_mut().item_spacing.x = 28.0;
            ui.columns(2, |side| {
                list(&mut side[0], "Build", &build);
                list(&mut side[1], "Stats", &numbers);
            });
        } else {
            list(ui, "Build", &build);
            ui.add_space(8.0);
            list(ui, "Stats", &numbers);
        }
        ui.add_space(10.0);
        list(ui, "Story", &story);
        ui.add_space(10.0);
        list(ui, "Abilities", &bar);
        ui.add_space(14.0);

        let (free, mut change) = (self.running.is_none() && !self.changing, None);
        if c.testing {
            lamp(ui, "You used the dev menu on this one. Its real level, place and missions are saved.", GOLD);
            ui.add_space(3.0);
            if style::button(ui, &self.paints, "Back to Normal", Kind::Main, free).clicked() {
                change = Some(Change::Normal);
            }
            ui.add_space(10.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if style::button(ui, &self.paints, "Copy", Kind::Plain, free).clicked() {
                change = Some(Change::Copy);
            }
            // These two can't be taken back, so they ask first.
            for (name, what) in [("Start Over", Change::StartOver), ("Delete", Change::Delete)] {
                let asked = self.sure == Some(what);
                let label = if asked { format!("Really {}?", name.to_lowercase()) } else { name.to_owned() };
                if style::button(ui, &self.paints, &label, Kind::Plain, free).clicked() {
                    (self.sure, change) = if asked { (None, Some(what)) } else { (Some(what), change) };
                }
            }
        });
        let words = match self.sure {
            _ if self.running.is_some() => "You're in the game right now, so this waits until you're out.",
            Some(Change::StartOver) => "Back to level 1 on Brainiac's ship. Name, look and powers stay.",
            Some(Change::Delete) => "Gone for good, everything it did included.",
            _ => "",
        };
        if !words.is_empty() {
            ui.add_space(3.0);
            ui.label(RichText::new(words).size(14.5).color(GOLD));
        }
        if let Some(what) = change {
            let slot = c.slot;
            (self.changing, self.message) = (true, None);
            self.background(ui.ctx(), move || Some(Event::Characters(server::change(slot, what).map_err(|e| e.to_string()))));
        }
    }

    fn servers(&mut self, ui: &mut Ui, room: Rect) {
        let [names, right] = self.scene.halves(ui.painter(), &self.paints, room);
        within(ui, names, |ui| {
            ScrollArea::vertical().id_salt("servers").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let mut picked = None;
                for (i, server) in self.settings.servers.iter().enumerate() {
                    let on = server.is_here() && self.local.as_ref().is_some_and(server::Running::ready) || matches!(self.status.get(i), Some(Status::Online(_)));
                    let note = if server.is_here() { "Runs on this PC".to_owned() } else { server.host.clone() };
                    if style::entry(ui, &self.paints, &server.name, &note, Mark::Lamp(if on { GREEN } else { DIM }), i == self.settings.selected).clicked() {
                        picked = Some(i);
                    }
                }
                ui.add_space(8.0);
                if self.adding.is_some() {
                    self.add_form(ui);
                } else if style::button(ui, &self.paints, "Add Server", Kind::Plain, true).clicked() {
                    self.adding = Some(Default::default());
                }
                if let Some(i) = picked {
                    self.settings.selected = i;
                    self.save();
                }
            });
        });
        let (server, status) = self.selected();
        within(ui, right, |ui| if server.is_here() { self.own_server(ui) } else { self.other_server(ui, &server, status) });
    }

    fn add_form(&mut self, ui: &mut Ui) {
        let Some((name, address)) = &mut self.adding else { return };
        let field = |text| TextEdit::singleline(text).desired_width(f32::INFINITY).margin(vec2(9.0, 6.0));
        style::boxed(ui, &self.paints, |ui| ui.add(field(name).hint_text("Name")));
        let field = style::boxed(ui, &self.paints, |ui| ui.add(field(address).hint_text("IP or address")));
        let (mut add, mut cancel) = (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)), false);
        ui.horizontal(|ui| {
            add |= style::button(ui, &self.paints, "Add", Kind::Plain, true).clicked();
            cancel = style::button(ui, &self.paints, "Cancel", Kind::Plain, true).clicked();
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

    fn other_server(&mut self, ui: &mut Ui, server: &Server, status: Status) {
        let (state, note, color) = match status {
            Status::Online(t) => ("Online", format!("Answers in {} ms. Hit Play and you're in.", t.as_millis().max(1)), GREEN),
            Status::Checking => ("Checking", "Asking whether it's there.".to_owned(), CYAN),
            Status::Offline => ("Offline", "It isn't answering right now. Whoever runs it may have it switched off.".to_owned(), SOFT),
        };
        ui.label(RichText::new(state).font(title(22.0)).color(color));
        ui.label(note);
        ui.add_space(12.0);
        style::note(ui, &format!("{}, ports {} to {}", server.host, server.first_port, server.last_port));
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if style::button(ui, &self.paints, "Check Again", Kind::Plain, true).clicked() {
                self.last_check = None;
            }
            if style::button(ui, &self.paints, "Remove", Kind::Plain, true).clicked() {
                self.settings.servers.remove(self.settings.selected);
                (self.settings.selected, self.last_check) = (0, None);
                self.save();
            }
        });
    }

    fn own_server(&mut self, ui: &mut Ui) {
        let there = server::folder();
        let (state, note, color) = match &self.local {
            Some(s) if s.ready() => ("Online", "Closing this window shuts it down.", GREEN),
            Some(_) => ("Loading", "Zones, NPCs, missions. A few seconds.", CYAN),
            None if there.is_none() => ("Missing", "Can't find the server folder. Extract the whole download, then run it from there.", RED),
            None => ("Off", "Play switches it on by itself. No subscription, no Daybreak login.", SOFT),
        };
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        style::light_dot(ui.painter(), line.left_center() + vec2(7.0, -1.0), color);
        style::write(ui.painter(), line.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, state, title(22.0), color);
        let on = self.local.is_some();
        within(ui, line, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = if on { style::button(ui, &self.paints, "Stop", Kind::Stop, self.running.is_none()) } else { style::button(ui, &self.paints, "Start", Kind::Main, there.is_some()) };
            if button.sense.senses_click() {
                self.main = Some(button.id);
            }
            if button.clicked() && on {
                self.stop_server();
            } else if button.clicked() {
                let ctx = ui.ctx().clone();
                self.start_server(&ctx);
            }
        }));
        ui.label(note);
        ui.add_space(4.0);
        if style::switch(ui, "Let friends at home join", if self.settings.lan { "Open to this network. One player at a time for now." } else { "Off: only this PC can reach it." }, self.settings.lan, !on) {
            self.settings.lan = !self.settings.lan;
            self.save();
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("What's happening").font(title(15.5)).color(CYAN));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(folder) = there.as_ref().filter(|_| style::pick(ui, &self.paints, "Open Server Folder", false, SOFT)) {
                    record::open(folder.as_os_str());
                }
                if self.everything && style::pick(ui, &self.paints, "Copy", false, SOFT) {
                    ui.ctx().copy_text(self.local.as_ref().map(server::Running::log).unwrap_or_default());
                }
                if style::pick(ui, &self.paints, "Full Log", self.everything, SOFT) {
                    self.everything = !self.everything;
                }
            });
        });
        let area = ui.available_rect_before_wrap();
        ui.painter().add(egui::Shape::convex_polygon(cut(area.shrink(1.0), 9.0), Color32::from_rgb(11, 16, 25), Stroke::new(1.6, Color32::from_rgb(52, 74, 100))));
        within(ui, area.shrink2(vec2(11.0, 9.0)), |ui| if self.everything { self.full_log(ui) } else { self.happening(ui) });
    }

    /// What a player wants to know, one sentence a line, newest at the bottom.
    fn happening(&self, ui: &mut Ui) {
        let news = self.local.as_ref().map(server::Running::news).unwrap_or_default();
        if news.is_empty() {
            ui.label(RichText::new("Nothing yet. Once the server is on, this tells you who logs in, where they go, and which missions they do.").size(14.5).color(SOFT));
            return;
        }
        ScrollArea::vertical().id_salt("happening").stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for n in &news {
                ui.horizontal_top(|ui| {
                    ui.add_sized(vec2(38.0, 17.0), egui::Label::new(RichText::new(&n.time).size(13.5).color(DIM)));
                    let color = if n.text.starts_with("Something broke") { RED } else if n.text.starts_with("Finished") || n.text.contains("is now level") { CYAN } else { WHITE };
                    ui.add(egui::Label::new(RichText::new(&n.text).size(15.0).color(color)).wrap());
                });
            }
        });
    }

    /// Everything the server prints, for finding out what went wrong.
    fn full_log(&self, ui: &mut Ui) {
        let log = self.local.as_ref().map(server::Running::log).unwrap_or_default();
        ScrollArea::vertical().id_salt("log").stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for line in log.lines() {
                // "game [22:26:52.531] [game] text"
                let (role, rest) = line.split_once(" [").unwrap_or(("", line));
                let (time, what) = rest.split_once("] ").unwrap_or(("", rest));
                ui.horizontal_top(|ui| {
                    ui.add_sized(vec2(58.0, 16.0), egui::Label::new(RichText::new(time.split('.').next().unwrap_or("")).monospace().color(DIM)));
                    ui.add_sized(vec2(38.0, 16.0), egui::Label::new(RichText::new(role).monospace().color(BLUE)));
                    ui.add(egui::Label::new(RichText::new(what.trim_start_matches("[game] ")).monospace().color(WHITE)).wrap());
                });
            }
        });
    }

    /// Everything at once, so nothing has to be looked for: side by side when there is room.
    fn options(&mut self, ui: &mut Ui, room: Rect) {
        within(ui, room, |ui| {
            ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if room.width() > 860.0 {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.columns(2, |side| {
                        self.game_options(&mut side[0]);
                        #[cfg(target_os = "linux")]
                        self.linux_options(&mut side[0]);
                        self.controller_options(&mut side[1]);
                        self.launcher_options(&mut side[1]);
                    });
                } else {
                    self.game_options(ui);
                    #[cfg(target_os = "linux")]
                    self.linux_options(ui);
                    self.controller_options(ui);
                    self.launcher_options(ui);
                }
            });
        });
    }

    fn game_options(&mut self, ui: &mut Ui) {
        style::group(ui, &self.paints.clone(), "Your DCUO", |ui| {
            let (words, color) = match (&self.settings.game, &self.build) {
                (None, _) => ("Not found. Install it, or pick the folder it's in.", RED),
                (_, None) => ("Checking...", DIM),
                (_, Some(Ok(Build::Supported))) => ("Found, and good to go.", GREEN),
                (_, Some(Ok(Build::Other))) => ("Found. The server hasn't been tested on this patch yet. Recording works.", GREEN),
                (_, Some(Ok(Build::Unknown))) => ("Found, but it's a new patch. Playing and recording need an app update first.", GOLD),
                (_, Some(Err(_))) => ("Couldn't be read. Pick the folder again.", RED),
            };
            lamp(ui, words, color);
            if let Some(folder) = &self.settings.game {
                ui.add(egui::Label::new(RichText::new(folder.display().to_string()).size(14.0).color(SOFT)).truncate());
            }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let pick = style::button(ui, &self.paints, "Pick Folder", Kind::Plain, true);
                self.main = Some(pick.id);
                if pick.clicked() {
                    self.background(ui.ctx(), || Some(Event::Picked(rfd::FileDialog::new().set_title("Pick your DC Universe Online folder").pick_folder())));
                }
                if let Some(folder) = self.settings.game.as_ref().filter(|_| style::button(ui, &self.paints, "Open Folder", Kind::Plain, true).clicked()) {
                    record::open(folder.as_os_str());
                }
            });
        });
    }

    #[cfg(target_os = "linux")]
    fn linux_options(&mut self, ui: &mut Ui) {
        use crate::proton;
        style::group(ui, &self.paints.clone(), "Linux", |ui| {
            let automatic = proton::choose(&self.protons, None, self.settings.wayland).map(|p| format!("Automatic ({})", p.name)).unwrap_or("None installed".into());
            let mut chosen = self.settings.proton.clone().filter(|c| self.protons.iter().any(|p| p.name == *c));
            let before = chosen.clone();
            let shown = chosen.clone().unwrap_or(automatic.clone());
            ui.label(RichText::new("Proton").font(strong(16.0)));
            style::boxed(ui, &self.paints, |ui| egui::ComboBox::from_id_salt("proton").width(ui.available_width().min(420.0)).height(300.0).selected_text(RichText::new(shown).font(strong(15.0))).show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, None, automatic);
                for p in &self.protons {
                    ui.selectable_value(&mut chosen, Some(p.name.clone()), format!("{}{}", p.name, if p.wayland { "  (has Wayland)" } else { "" }));
                }
            }).response);
            if chosen != before {
                self.settings.proton = chosen;
                self.save();
            }
            style::note(ui, "Runs the Windows version of DCUO. Automatic is fine unless something acts up.");
            ui.add_space(6.0);

            let can = crate::game::own_screen().is_some();
            let note = match (can, self.settings.wayland) {
                (_, true) => "With Wayland on, the game goes full screen by itself.",
                (true, _) => "Gives the game its own screen, so the mouse can't slip out.",
                _ => "Install gamescope to use this. It keeps the mouse in the game.",
            };
            let can = can && !self.settings.wayland;
            if style::switch(ui, "Start in full screen", note, self.settings.own_screen && can, can) {
                self.settings.own_screen = !self.settings.own_screen;
                self.save();
            }
            let in_use = proton::choose(&self.protons, self.settings.proton.as_deref(), self.settings.wayland);
            let any = self.protons.iter().any(|p| p.wayland);
            let note = match in_use {
                _ if !any => "Needs GE-Proton or Proton-CachyOS. Valve's own Protons can't do this yet.".to_owned(),
                Some(p) if self.settings.wayland && !p.wayland => format!("{} can't do Wayland, so this does nothing right now. Pick Automatic or one that has it.", p.name),
                _ => "Skips X11. Still new in Proton: turn it off if the mouse or the picture acts up.".to_owned(),
            };
            if style::switch(ui, "Use Wayland", &note, self.settings.wayland && any, any) {
                self.settings.wayland = !self.settings.wayland;
                self.save();
            }
            ui.add_space(2.0);
            ui.label(RichText::new("Launch options").font(strong(16.0)));
            let field = style::boxed(ui, &self.paints, |ui| ui.add(TextEdit::singleline(&mut self.settings.flags).desired_width(f32::INFINITY).margin(vec2(11.0, 8.0)).hint_text("PROTON_LOG=1 mangohud %command%")));
            if field.lost_focus() {
                self.save();
            }
            style::note(ui, "Works like the box in Steam. You don't need anything in here to play.");
        });
    }

    fn controller_options(&mut self, ui: &mut Ui) {
        style::group(ui, &self.paints.clone(), "Controller", |ui| {
            match self.controller.name() {
                Some(name) => lamp(ui, &format!("{name} connected. It works in the launcher and in the game, no Steam needed."), GREEN),
                None => lamp(ui, "None found. Plug one in whenever you like, also while you're playing.", DIM),
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Button prompts in the game").font(strong(16.0)));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (label, prompts) in [("Automatic", Prompts::Automatic), ("PS5", Prompts::Ps5), ("PS4", Prompts::Ps4), ("Xbox", Prompts::Xbox), ("Keyboard", Prompts::Keyboard)] {
                    if style::pick(ui, &self.paints, label, self.settings.prompts == prompts, SOFT) {
                        self.settings.prompts = prompts;
                        self.controller.prompts(prompts);
                        self.save();
                    }
                }
            });
            style::note(ui, match self.settings.prompts {
                Prompts::Automatic => "Shows the buttons of whichever controller you pick up.",
                Prompts::Keyboard => "Always shows keyboard keys, even while you use a controller.",
                _ => "Always shows these while you use a controller, whatever kind it is.",
            });
            if self.running.is_some() {
                style::note(ui, "Already playing? Open any menu in the game and the buttons change.");
            }
        });
    }

    fn launcher_options(&mut self, ui: &mut Ui) {
        style::group(ui, &self.paints.clone(), "Launcher", |ui| {
            if style::switch(ui, "Stay up to date", "Gets news, progress and new versions from GitHub.", self.settings.updates, true) {
                self.settings.updates = !self.settings.updates;
                self.save();
                if self.settings.updates {
                    self.updater.look(ui.ctx());
                }
            }
            if style::switch(ui, "Moving background", "Drifts behind the logo. Stops by itself while you play.", self.settings.motion, true) {
                self.settings.motion = !self.settings.motion;
                self.save();
            }
            if style::switch(ui, "Full screen", "F11 does it too.", self.settings.full_screen, true) {
                self.full_screen(ui.ctx(), !self.settings.full_screen);
            }
            ui.add_space(4.0);
            lamp(ui, &format!("Version {}", update::VERSION.trim_start_matches('v')), GREEN);
            ui.horizontal(|ui| {
                if style::button(ui, &self.paints, "What's New", Kind::Plain, true).clicked() {
                    record::open(update::PAGE.as_ref());
                }
                if style::button(ui, &self.paints, "GitHub", Kind::Plain, true).clicked() {
                    record::open(PROJECT_PAGE.as_ref());
                }
            });
        });
    }
}

/// 12345 as 12,345.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    digits.char_indices().flat_map(|(i, c)| (i > 0 && (digits.len() - i).is_multiple_of(3)).then_some(',').into_iter().chain([c])).collect()
}

/// A button in the lower right corner of a card, if there is room below what it says. True when it is clicked.
/// How wide the news and the cards are, in a window this wide.
fn side_of(wide: f32) -> f32 {
    ((wide - 30.0) * 0.235).clamp(216.0, 306.0)
}

fn card_button(ui: &mut Ui, paints: &Paints, card: Rect, name: &str) -> bool {
    let place = Rect::from_min_max(pos2(card.left() + 16.0, card.bottom() - 47.0), card.right_bottom() - vec2(16.0, 14.0));
    place.top() > ui.cursor().top() - 6.0 && within(ui, place, |ui| ui.with_layout(Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| style::button(ui, paints, name, Kind::Plain, true).clicked()).inner)
}

fn lamp(ui: &mut Ui, what: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover());
        style::light_dot(ui.painter(), dot.center(), color);
        ui.add(egui::Label::new(what).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_are_readable() {
        assert_eq!([0, 999, 1000, 1234567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn every_page_has_a_name() {
        let names: std::collections::HashSet<_> = SCREENS.iter().map(|s| s.name()).collect();
        assert_eq!(names.len(), SCREENS.len());
    }
}
