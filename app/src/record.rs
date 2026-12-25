//! The Record screen: record the official game, remove everything private, and offer the file for sharing.
use crate::progress::Progress;
use crate::scene::{Scene, INK, PAPER};
use crate::style::{self, *};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder};
use recorder::capture::Ask;
use recorder::session::{self, finished, folder, Phase, Session, SEND_PAGE};
use std::path::PathBuf;
use std::time::Duration;

/// A place of its own on the page, that moves nothing else.
fn inside(ui: &mut Ui, at: Rect) -> Ui {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(at).id_salt((at.left() as i32, at.top() as i32)));
    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
    ui
}

/// Between the parts of the page.
const GAP: f32 = 12.0;

pub fn open(target: &std::ffi::OsStr) {
    session::open(target);
}

pub struct Recorder {
    session: Session,
    finished: (usize, f64),
    /// The big button, for a controller to start from.
    pub main: Option<egui::Id>,
}

impl Recorder {
    pub fn new(ctx: &egui::Context, game: Option<PathBuf>) -> Self {
        let wake = ctx.clone();
        let mut session = Session::new(Ask::Window, move || wake.request_repaint());
        session.game = game;
        // A recording left behind by a crash or power cut is finished now.
        if session::is_left_over() {
            session.clean();
        }
        Self { session, finished: finished(), main: None }
    }

    /// The player may have picked another folder since.
    pub fn use_game(&mut self, game: &Option<PathBuf>) {
        if self.session.game != *game {
            self.session.game.clone_from(game);
        }
    }

    pub fn is_recording(&self) -> bool {
        self.session.is_recording()
    }

    pub fn is_busy(&self) -> bool {
        self.session.is_busy()
    }

    /// The file stays, and is cleaned the next time the program opens.
    pub fn window_closing(&self) {
        self.session.stop();
    }

    pub fn step(&mut self, ctx: &egui::Context) {
        if self.is_busy() {
            self.session.step();
            if matches!(self.session.phase, Phase::Done(_)) {
                self.finished = finished();
            }
            ctx.request_repaint_after(Duration::from_millis(if self.is_recording() { 1000 } else { 200 }));
        }
    }

    /// True when the player wants to see everything that is missing.
    pub fn show(&mut self, ui: &mut Ui, paints: &Paints, scene: &Scene, room: Rect, progress: &Progress) -> bool {
        // Everything below each other in a narrow window.
        if room.width() < 700.0 {
            return ui.scope_builder(UiBuilder::new().max_rect(room.shrink2(vec2(4.0, 0.0))), |ui| {
                ScrollArea::vertical().id_salt("record").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = GAP;
                    self.main_part(ui, paints, scene, 0.0);
                    let high = Self::poster_height(ui.available_width(), progress, true);
                    let more = self.poster(ui, paints, scene, high, progress);
                    ui.add_space(4.0);
                    more
                }).inner
            }).inner;
        }
        let side = (room.width() * 0.325).clamp(262.0, 430.0);
        let (left, right) = room.split_left_right_at_x(room.right() - side);
        let left = left.with_max_x(left.right() - GAP);
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            ScrollArea::vertical().id_salt("record").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                self.main_part(ui, paints, scene, left.height());
            });
        });
        ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.poster(ui, paints, scene, right.height(), progress)
        }).inner
    }

    /// What to do and how it is going, in the height there is, or in as little as it takes.
    fn main_part(&mut self, ui: &mut Ui, paints: &Paints, scene: &Scene, high: f32) {
        const FACTS: f32 = 130.0;
        let wide = ui.available_width();
        let top = self.banner(ui, paints, scene, if high > 560.0 { 26.0 } else { 16.0 });
        let facts = if wide > 480.0 { FACTS } else { 2.0 * FACTS + GAP };
        let rest = high - top - facts - 2.0 * GAP - 1.0;
        // Beside each other, unless that makes towers of them.
        let beside = wide > 560.0 && rest < wide * 0.80;
        let least = if beside { 210.0 } else { 3.0 * 84.0 + 2.0 * GAP };
        let (steps, _) = ui.allocate_exact_size(vec2(wide, rest.max(least)), Sense::hover());
        self.steps(ui.painter(), paints, steps, beside);
        let (rest, _) = ui.allocate_exact_size(vec2(wide, facts), Sense::hover());
        let (a, b) = if wide > 480.0 {
            let (a, b) = rest.split_left_right_at_fraction(0.60);
            (a.with_max_x(a.right() - GAP / 2.0), b.with_min_x(b.left() + GAP / 2.0))
        } else {
            (rest.with_max_y(rest.top() + FACTS), rest.with_min_y(rest.bottom() - FACTS))
        };
        self.wiped(ui, paints, a);
        self.recordings(ui, paints, b);
    }

    /// What is going on, and the button. Says how high it is.
    fn banner(&mut self, ui: &mut Ui, paints: &Paints, scene: &Scene, margin: f32) -> f32 {
        let (name, note) = self.state();
        let wide = ui.available_width();
        let beside = wide > 470.0;
        let button = vec2(if beside { 172.0 } else { 150.0 }, 56.0);
        let lamp = if self.is_recording() { 34.0 } else { 0.0 };
        let text_wide = if beside { (wide * 0.55).min(560.0) } else { wide - 36.0 };
        let size = |s: f32| s.min(s * (text_wide - lamp) / ui.painter().layout_no_wrap(name.clone(), title(s), WHITE).size().x);
        let head = size(28.0);
        let words = ui.painter().layout(note, text(16.0), mix(SOFT, WHITE, 0.6), text_wide);
        let message = self.session.message.as_ref().map(|m| ui.painter().layout(m.clone(), text(14.5), CYAN, text_wide));
        let text_high = head * 1.25 + 6.0 + words.size().y + message.as_ref().map_or(0.0, |m| m.size().y + 8.0);
        let high = if beside { text_high.max(button.y) + 2.0 * margin } else { text_high + 14.0 + button.y + 2.0 * margin.min(18.0) };
        let (at, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        let paint = ui.painter().clone();
        scene.strip(&paint, paints, at.shrink(0.9), 11.0);
        let left = at.left() + 20.0;
        let mut y = if beside { at.center().y - text_high / 2.0 } else { at.top() + margin.min(18.0) };
        let middle = y + head * 0.62;
        if self.is_recording() {
            let beat = 0.55 + 0.45 * (ui.input(|i| i.time) * 3.0).sin() as f32;
            paints.glow(&paint, Rect::from_center_size(pos2(left + 11.0, middle), vec2(58.0, 58.0)), RED, beat * 0.7);
            paint.circle_filled(pos2(left + 11.0, middle), 9.5, RED);
        }
        style::shaded(&paint, pos2(left + lamp, middle), Align2::LEFT_CENTER, &name, title(head), WHITE);
        y += head * 1.25 + 6.0;
        let below = y + words.size().y + 8.0;
        paint.galley(pos2(left, y), words, WHITE);
        if let Some(message) = message {
            paint.galley(pos2(left, below), message, CYAN);
        }
        let place = if beside {
            Rect::from_center_size(pos2(at.right() - 26.0 - button.x / 2.0, at.center().y), button)
        } else {
            Rect::from_min_size(pos2(left, at.bottom() - margin.min(18.0) - button.y), button)
        };
        self.button(ui, paints, place, beside);
        high
    }

    /// The three steps, as the panels of a comic. The one it is time for is lit.
    fn steps(&self, paint: &egui::Painter, paints: &Paints, room: Rect, beside: bool) {
        let now = match self.session.phase { Phase::Ready => 0, Phase::Recording(..) => 1, _ => 2 };
        let steps = [("Hit Record", "Then open DCUO from Steam or its launcher."),
                     ("Play like normal", "Story, alerts, raids, dailies, whatever. Any level helps."),
                     ("Stop and send it", "Come back and hit Stop. Your info gets wiped, then you can send it.")];
        let across = |high: f32| (high * 1.25).min(room.width() * 0.46);
        let row = (room.height() - 2.0 * GAP) / 3.0;
        let text_wide = if beside { (room.width() - 2.0 * GAP) / 3.0 - 30.0 } else { room.width() - across(row) - 40.0 };
        let steps = steps.map(|(name, words)| (name, paint.layout(words.to_owned(), text(15.0), mix(SOFT, WHITE, 0.4), text_wide)));
        // As much below every picture as the longest one needs, so the names are all on one line.
        let below = steps.iter().map(|(_, w)| w.size().y).fold(0.0, f32::max) + 50.0;
        for (n, (name, words)) in steps.into_iter().enumerate() {
            let lit = n == now;
            let i = n as f32;
            let at = if beside {
                let wide = (room.width() - 2.0 * GAP) / 3.0;
                Rect::from_min_size(pos2(room.left() + i * (wide + GAP), room.top()), vec2(wide, room.height()))
            } else {
                Rect::from_min_size(pos2(room.left(), room.top() + i * (row + GAP)), vec2(room.width(), row))
            };
            style::card(paint, paints, at);
            if lit {
                paint.add(egui::Shape::closed_line(cut(at.shrink(0.8), 9.0), Stroke::new(2.2, CYAN)));
            }
            let frame = if beside {
                Rect::from_min_max(at.min + vec2(9.0, 9.0), pos2(at.right() - 9.0, at.bottom() - below))
            } else {
                Rect::from_min_size(at.min + vec2(8.0, 8.0), vec2(across(row), at.height() - 16.0))
            };
            Self::panel(paint, paints, frame, n, lit);
            let (left, top) = if beside { (at.left() + 15.0, frame.bottom() + 23.0) } else { (frame.right() + 16.0, at.center().y - (words.size().y + 26.0) / 2.0 + 10.0) };
            style::write(paint, pos2(left, top), Align2::LEFT_CENTER, name, title(18.5), WHITE);
            paint.galley(pos2(left, top + 16.0), words, WHITE);
        }
    }

    /// The picture of a step: something big in front of rays, like where something happens in a comic.
    fn panel(paint: &egui::Painter, paints: &Paints, frame: Rect, n: usize, lit: bool) {
        let clip = paint.with_clip_rect(frame.intersect(paint.clip_rect()));
        let (low, high) = if lit { (mix(VOID, BLUE, 0.62), BLUE) } else { (mix(VOID, BLUE, 0.30), mix(VOID, BLUE, 0.46)) };
        clip.rect_filled(frame, 0, low);
        let middle = frame.center();
        let far = frame.size().length();
        const RAYS: usize = 14;
        for ray in 0..RAYS {
            let at = |t: f32| middle + egui::Vec2::angled((ray as f32 + t) * std::f32::consts::TAU / RAYS as f32 + 0.13) * far;
            clip.add(egui::Shape::convex_polygon(vec![middle, at(0.0), at(0.5)], high, Stroke::NONE));
        }
        paints.dots(&clip, frame, mix(VOID, BLUE, 0.12).gamma_multiply(0.8), true);
        let size = (frame.height() * 0.66).min(frame.width() * 0.52).min(150.0);
        let cream = if lit { WHITE } else { mix(WHITE, NAVY, 0.22) };
        if n == 0 {
            let r = size * 0.44;
            clip.circle_filled(middle + vec2(3.0, 4.0), r + 2.0, style::dark(150));
            clip.circle_filled(middle, r + 2.0, VOID);
            clip.circle_filled(middle, r, cream);
            clip.circle_filled(middle, r * 0.76, VOID);
            clip.circle_filled(middle, r * 0.70, if lit { RED } else { mix(RED, NAVY, 0.25) });
            clip.add(egui::Shape::line((0..=10).map(|i| middle + egui::Vec2::angled(3.5 + i as f32 * 0.10) * r * 0.50).collect(), Stroke::new(r * 0.09, mix(RED, WHITE, 0.62))));
        } else {
            let sign = if n == 1 { Icon::Pad } else { Icon::Send };
            for (dx, dy) in [(3.5, 5.0), (-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)] {
                style::icon(&clip, middle + vec2(dx, dy), sign, size, VOID);
            }
            style::icon(&clip, middle, sign, size, cream);
            if n == 1 {
                // The sign leaves a gap in one of the grips.
                let at = |x: f32, y: f32| middle + vec2(x, y) * size;
                clip.add(egui::Shape::convex_polygon(vec![at(0.10, 0.10), at(0.36, 0.0), at(0.415, 0.08), at(0.455, 0.27), at(0.38, 0.33), at(0.29, 0.28)], cream, Stroke::NONE));
            }
        }
        paint.rect_stroke(frame, 0, Stroke::new(2.4, VOID), egui::StrokeKind::Middle);
        // The number, in the corner where a comic says what's going on.
        let small = frame.height() < 90.0;
        let label = Rect::from_min_size(frame.min - vec2(3.0, 3.0), if small { vec2(23.0, 24.0) } else { vec2(33.0, 34.0) });
        paint.rect_filled(label.expand(2.0), 0, VOID);
        paint.rect_filled(label, 0, if lit { PAPER } else { mix(PAPER, NAVY, 0.25) });
        style::write(paint, label.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, &format!("{}", n + 1), style::poster(if small { 16.0 } else { 23.0 }), INK);
    }

    fn wiped(&self, ui: &mut Ui, paints: &Paints, at: Rect) {
        style::card(ui.painter(), paints, at);
        let ui = &mut inside(ui, at.shrink2(vec2(16.0, 8.0)));
        {
            if let Phase::Done(r) = &self.session.phase {
                style::heading(ui, "Wiped from your file");
                ui.add_space(3.0);
                let what: Vec<String> = r.dropped.iter().map(|(reason, n)| format!("{n} \u{d7} {reason}")).collect();
                ScrollArea::vertical().id_salt("wiped").auto_shrink([false, false]).show(ui, |ui| ui.label(RichText::new(what.join(",  ")).size(14.5).color(SOFT)));
                return;
            }
            style::heading(ui, "Always wiped from your file");
            ui.add_space(5.0);
            let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
            for (n, what) in ["Login", "Chat", "Mail", "Friends", "League", "Player names"].into_iter().enumerate() {
                let place = pos2(room.left() + room.width() * [0.0, 0.31, 0.60][n % 3], room.top() + 12.0 + 25.0 * (n / 3) as f32);
                style::icon(ui.painter(), place + vec2(9.0, 0.0), Icon::Tick, 18.0, GREEN);
                style::write(ui.painter(), place + vec2(23.0, 0.0), Align2::LEFT_CENTER, what, text(15.0), WHITE);
            }
            ui.label(RichText::new("Nothing uploads by itself.").size(14.0).color(SOFT));
        }
    }

    fn recordings(&self, ui: &mut Ui, paints: &Paints, at: Rect) {
        style::card(ui.painter(), paints, at);
        let ui = &mut inside(ui, at.shrink2(vec2(16.0, 8.0)));
        style::heading(ui, "Your recordings");
        ui.add_space(5.0);
        let (n, size) = self.finished;
        if n == 0 {
            ui.label(RichText::new("None yet.").font(strong(15.5)));
            ui.label(RichText::new("Ten minutes already helps.").size(14.5).color(SOFT));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{n}")).font(title(24.0)));
            ui.label(RichText::new(format!("so far, {size:.0} MB")).size(15.0).color(SOFT));
        });
        if let Some(folder) = folder().ok().filter(|_| style::button(ui, paints, "Open Folder", Kind::Plain, true).clicked()) {
            open(folder.as_os_str());
        }
    }

    /// The poster takes this much with everything on it: as wide as this, and with a whole picture.
    fn poster_height(wide: f32, progress: &Progress, button: bool) -> f32 {
        let s = (wide / 380.0).clamp(0.72, 1.12);
        wide * 0.16 + 26.0 + 60.0 * s + (wide - 44.0) * 0.62 + 54.0 * progress.wanted.len() as f32 + 46.0 + if button { 70.0 } else { 0.0 }
    }

    /// What we want most, as a poster on the wall, and the button to all of it. True when any of it is clicked.
    fn poster(&self, ui: &mut Ui, paints: &Paints, scene: &Scene, high: f32, progress: &Progress) -> bool {
        const BUTTON: f32 = 48.0;
        let blood = Color32::from_rgb(166, 36, 30);
        let faint = mix(INK, PAPER, 0.16);
        let wide = ui.available_width();
        let s = (wide / 380.0).clamp(0.72, 1.12);
        let all = progress.wanted.len().max(1);
        let paint = ui.painter().clone();
        let inside = wide - 44.0 * s;

        // The headline is as wide as the paper.
        let guess = 60.0;
        let headline = |size: f32, color: Color32| paint.layout_no_wrap("MOST WANTED".into(), style::poster(size), color);
        let size = guess * inside / headline(guess, INK).mesh_bounds.width();
        let size = size.min(74.0);
        let head = headline(size, blood);
        let seen = head.mesh_bounds;

        // In this order when there is little height: the lines, the reward, then the picture.
        let room = high - BUTTON - 16.0;
        let fixed = 20.0 * s + seen.height() + 9.0 + 22.0 + 10.0 + 16.0 * s;
        let reward = if room - fixed - 50.0 * all as f32 > 40.0 { 38.0 } else { 0.0 };
        let lines = (((room - fixed - reward) / 46.0) as usize).clamp(1, all);
        let left = room - fixed - reward - 48.0 * lines as f32;
        let picture = if left > 84.0 { (left - 12.0).min(inside * 0.76) } else { 0.0 };
        let line = ((room - fixed - reward - if picture > 0.0 { picture + 12.0 } else { 0.0 }) / lines as f32).clamp(44.0, 60.0);
        let tall = fixed + reward + line * lines as f32 + if picture > 0.0 { picture + 12.0 } else { 0.0 };
        let (at, _) = ui.allocate_exact_size(vec2(wide, tall), Sense::hover());
        let at = at.shrink2(vec2(3.0, 2.0));

        paint.add(egui::Shape::convex_polygon(cut(at.expand(1.5).translate(vec2(3.0, 4.0)), 7.0), style::dark(130), Stroke::NONE));
        paint.add(egui::Shape::convex_polygon(cut(at.expand(1.8), 7.0), VOID, Stroke::NONE));
        paint.add(egui::Shape::convex_polygon(cut(at, 6.0), PAPER, Stroke::NONE));
        // Worn, and darker towards the edges, but clean enough to read.
        paints.grit(&paint, at.shrink(2.0), Color32::from_rgba_unmultiplied(120, 82, 40, 44), 40.0);
        for (n, alpha) in [46u8, 30, 18, 10].into_iter().enumerate() {
            paint.add(egui::Shape::closed_line(cut(at.shrink(1.5 + 3.0 * n as f32), 6.0), Stroke::new(3.0, Color32::from_rgba_unmultiplied(110, 70, 30, alpha))));
        }
        paint.add(egui::Shape::closed_line(cut(at.shrink(8.0 * s), 6.0), Stroke::new(2.6, INK)));
        paint.add(egui::Shape::closed_line(cut(at.shrink(12.5 * s), 5.0), Stroke::new(1.2, blood)));

        let mut y = at.top() + 20.0 * s;
        let spot = pos2(at.center().x - seen.center().x, y - seen.top());
        paint.galley(spot + vec2(2.2, 2.4), headline(size, INK), INK);
        paint.galley(spot, head, blood);
        y += seen.height() + 9.0;
        // Two lines with what it is about in between.
        let (l, r) = (at.center().x - inside / 2.0, at.center().x + inside / 2.0);
        let word = "NOBODY HAS RECORDED THESE YET";
        let small = 14.0 * s.max(0.86);
        let said = paint.layout_no_wrap(word.into(), style::poster(small), INK).size().x / 2.0;
        let middle = y + 11.0;
        style::write(&paint, pos2(at.center().x, middle + 0.5), Align2::CENTER_CENTER, word, style::poster(small), INK);
        for (from, to, star) in [(l, at.center().x - said - 24.0, at.center().x - said - 13.0), (at.center().x + said + 24.0, r, at.center().x + said + 13.0)] {
            style::icon(&paint, pos2(star, middle), Icon::Star, 13.0, blood);
            if to - from > 6.0 {
                paint.hline(from..=to, middle - 1.8, Stroke::new(1.6, INK));
                paint.hline(from..=to, middle + 1.8, Stroke::new(1.0, INK));
            }
        }
        y += 22.0 + 6.0;
        if picture > 0.0 {
            let frame = Rect::from_min_size(pos2(l, y), vec2(inside, picture));
            scene.wanted(&paint, frame);
            paint.rect_stroke(frame, 0, Stroke::new(2.6, INK), egui::StrokeKind::Inside);
            y += picture + 8.0;
        }

        let mut clicked = false;
        for (i, goal) in progress.wanted.iter().take(lines).enumerate() {
            let row = Rect::from_min_size(pos2(l - 2.0, y + line * i as f32), vec2(inside + 4.0, line));
            let r = ui.interact(row, ui.scope_id().with(("wanted", i)), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &goal.title));
            let warm = style::lit(ui, &r);
            if i > 0 {
                paint.hline(row.left() + 2.0..=row.right() - 2.0, row.top(), Stroke::new(1.0, mix(PAPER, INK, 0.30)));
            }
            if warm > 0.0 {
                paint.add(egui::Shape::convex_polygon(cut(row.shrink2(vec2(0.0, 2.5)), 5.0), Color32::from_rgba_unmultiplied(166, 36, 30, (warm * 30.0) as u8), Stroke::NONE));
            }
            let badge = Rect::from_center_size(row.left_center() + vec2(18.0, 0.0), vec2(26.0, 28.0));
            paint.add(egui::Shape::convex_polygon(cut(badge, 5.0), mix(blood, INK, warm * 0.35), Stroke::NONE));
            style::write(&paint, badge.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, &format!("{}", i + 1), style::poster(18.0), PAPER);
            let left = badge.right() + 11.0;
            style::short(&paint, pos2(left, row.center().y - 9.5), &goal.title, strong(16.0), mix(INK, blood, warm), row.right() - left - 4.0);
            let things: Vec<&str> = goal.things.iter().map(|t| t.name.as_str()).collect();
            let place = Rect::from_min_max(pos2(left, row.center().y + 0.5), pos2(row.right() - 4.0, row.center().y + 20.0));
            style::sliding(ui, r.id, place, &things.join(", "), text(14.5), faint, r.hovered() || r.has_focus());
            clicked |= r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        }
        y += line * lines as f32 + 4.0;
        if reward > 0.0 {
            let band = Rect::from_min_size(pos2(l, y), vec2(inside, 30.0));
            paint.add(egui::Shape::convex_polygon(cut(band, 6.0), blood, Stroke::new(1.6, INK)));
            let word = style::write(&paint, band.left_center() + vec2(12.0, 0.5), Align2::LEFT_CENTER, "REWARD", style::poster(18.0), PAPER);
            let room = band.right() - word.right() - 24.0;
            let fits = |t: &&str| paint.layout_no_wrap((*t).to_owned(), strong(14.0), WHITE).size().x <= room;
            let what = ["We build it and everybody gets to play it", "We build it for everybody", "We build it"].into_iter().find(fits).unwrap_or_default();
            style::write(&paint, pos2(word.right() + 12.0, band.center().y), Align2::LEFT_CENTER, what, strong(14.0), WHITE);
        }

        ui.add_space(12.0);
        let (row, _) = ui.allocate_exact_size(vec2(wide, BUTTON), Sense::hover());
        let place = Rect::from_center_size(row.center(), vec2(236.0_f32.min(wide), BUTTON - 2.0));
        clicked | style::sized(&mut self::inside(ui, place), paints, "See All Wanted", Kind::Main, true, title(20.0), place.size()).clicked()
    }

    fn state(&self) -> (String, String) {
        match &self.session.phase {
            Phase::Ready => ("Help bring DCUO to the community".to_owned(), "We can only build what somebody recorded in the real game. Turn this on while you play.".to_owned()),
            Phase::Recording(r, since) => {
                let clock = since.elapsed().as_secs();
                let note = if cfg!(windows) {
                    "Recording. Open DCUO now. If you're already in the game, close it and open it again.".to_owned()
                } else if self.session.live.as_ref().is_some_and(|l| l.is_late()) {
                    "You were already in the game, so the start is missing. Close DCUO and open it again.".to_owned()
                } else if r.bytes() == 0 {
                    "Waiting for DCUO. Open it now. Already in the game? Close it and open it again.".to_owned()
                } else {
                    format!("Recording, {:.1} MB so far.", r.bytes() as f64 / 1e6)
                };
                (format!("{}:{:02}:{:02}", clock / 3600, clock / 60 % 60, clock % 60), note)
            }
            Phase::Cleaning(_) => ("Wiping your info...".to_owned(), "Couple of seconds.".to_owned()),
            Phase::Done(r) => {
                (match r.minutes.round() as u32 { 0 | 1 => "1 minute saved".to_owned(), n => format!("{n} minutes saved") }, format!("{:.1} MB. Send opens a GitHub form and the folder with your file. Drag it in and you're done.", r.megabytes))
            }
        }
    }

    fn button(&mut self, ui: &mut Ui, paints: &Paints, place: Rect, below: bool) {
        let (label, kind) = match &self.session.phase {
            Phase::Ready => ("Record", Kind::Main),
            Phase::Recording(..) => ("Stop", Kind::Stop),
            Phase::Cleaning(_) => ("Wiping...", Kind::Main),
            Phase::Done(_) => ("Send", Kind::Main),
        };
        let done = matches!(self.session.phase, Phase::Done(_));
        // Two buttons in the place of one.
        let place = if done && below { Rect::from_center_size(place.center() - vec2(0.0, 19.0), vec2(place.width(), 46.0)) } else { place };
        let button = style::sized(&mut inside(ui, place), paints, label, kind, !matches!(self.session.phase, Phase::Cleaning(_)), title(22.0), place.size());
        self.main = button.sense.senses_click().then_some(button.id);
        if button.clicked() {
            match &self.session.phase {
                Phase::Ready => self.session.start(),
                Phase::Recording(..) => self.session.stop(),
                Phase::Done(r) => {
                    open(r.file.parent().unwrap_or(&r.file).as_os_str());
                    open(SEND_PAGE.as_ref());
                }
                Phase::Cleaning(_) => {}
            }
        }
        let again = if below { Rect::from_min_size(place.left_bottom() + vec2(0.0, 9.0), vec2(place.width(), 32.0)) } else { Rect::from_min_size(place.right_top() + vec2(12.0, 12.0), vec2(118.0, 32.0)) };
        if done && style::sized(&mut inside(ui, again), paints, "Record Again", Kind::Plain, true, title(14.0), again.size()).clicked() {
            self.session.phase = Phase::Ready;
        }
    }
}
