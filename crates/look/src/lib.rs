//! The look of DC Universe Online's own windows, redrawn: blue glass with cut corners, steel title bars,
//! teal list buttons and squared lettering. Nothing here is the game's artwork.
pub mod feed;
pub mod pad;
pub mod sony;

use egui::{
    epaint::{Vertex, WHITE_UV}, pos2, vec2, Align2, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Mesh, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, TextStyle, ThemePreference, Ui, Vec2, WidgetInfo,
};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const VOID: Color32 = rgb(5, 14, 28);
pub const NAVY: Color32 = rgb(13, 34, 62);
pub const EDGE: Color32 = rgb(104, 160, 222);
pub const TEXT: Color32 = Color32::WHITE;
pub const SOFT: Color32 = rgb(206, 224, 244);
pub const MUTED: Color32 = rgb(150, 182, 216);
pub const GREEN: Color32 = rgb(152, 228, 62);
pub const AMBER: Color32 = rgb(255, 206, 84);
pub const RED: Color32 = rgb(255, 92, 84);

/// Top, middle and bottom colour of a button.
pub type Paint = [Color32; 3];
pub const PLAY: Paint = [rgb(150, 208, 255), rgb(62, 142, 226), rgb(28, 88, 176)];
pub const TEAL: Paint = [rgb(58, 158, 160), rgb(28, 116, 126), rgb(18, 84, 98)];
pub const PICKED: Paint = [rgb(92, 182, 246), rgb(26, 118, 206), rgb(16, 82, 162)];
pub const DANGER: Paint = [rgb(255, 128, 104), rgb(206, 44, 36), rgb(140, 18, 20)];
const OFF: Paint = [rgb(66, 88, 116), rgb(44, 64, 92), rgb(34, 52, 78)];

/// The game's squared lettering, for titles and buttons.
pub fn square(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("square".into()))
}

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, family, data) in [
        ("sans", FontFamily::Proportional, &include_bytes!("../assets/LiberationSans-Regular.ttf")[..]),
        ("aldrich", FontFamily::Name("square".into()), &include_bytes!("../assets/Aldrich.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), FontData::from_static(data).into());
        fonts.families.insert(family, std::iter::once(name.to_owned()).chain(fallback.iter().cloned()).collect());
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        style.text_styles.insert(TextStyle::Button, square(13.0));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(11.5));
        style.spacing.button_padding = [12.0, 6.0].into();
        style.spacing.item_spacing = [8.0, 6.0].into();
        let v = &mut style.visuals;
        v.override_text_color = Some(SOFT);
        v.panel_fill = VOID;
        v.window_fill = NAVY;
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.extreme_bg_color = rgb(8, 24, 46);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(1);
        }
        for w in [&mut v.widgets.inactive, &mut v.widgets.open] {
            (w.weak_bg_fill, w.bg_fill, w.bg_stroke) = (TEAL[1], rgb(8, 24, 46), Stroke::new(1.0, rgb(82, 168, 176)));
        }
        (v.widgets.hovered.weak_bg_fill, v.widgets.hovered.bg_stroke) = (PICKED[1], Stroke::new(1.0, PICKED[0]));
        v.widgets.active.weak_bg_fill = PICKED[2];
        v.selection.bg_fill = PICKED[1];
        v.selection.stroke = Stroke::new(1.0, TEXT);
    });
}

/// Fills a convex shape with colours that run from its top to its bottom.
fn fill(paint: &Painter, points: &[Pos2], top: Color32, bottom: Color32) {
    let (y0, y1) = points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let mut mesh = Mesh::default();
    for p in points {
        mesh.vertices.push(Vertex { pos: *p, uv: WHITE_UV, color: top.lerp_to_gamma(bottom, (p.y - y0) / (y1 - y0).max(0.1)) });
    }
    for i in 2..points.len() as u32 {
        mesh.indices.extend([0, i - 1, i]);
    }
    paint.add(Shape::mesh(mesh));
}

pub fn fade_down(paint: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    fill(paint, &[rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()], top, bottom);
}

fn outline(paint: &Painter, points: &[Pos2], width: f32, color: Color32) {
    paint.add(Shape::closed_line(points.to_vec(), Stroke::new(width, color)));
}

/// Two bands of light over a dark lower edge: how every button in the game is lit.
fn bevel(paint: &Painter, points: &[Pos2], rect: Rect, [top, middle, bottom]: Paint) {
    let half = |a: f32, b: f32| paint.with_clip_rect(Rect::from_min_max(pos2(rect.left() - 2.0, a), pos2(rect.right() + 2.0, b)));
    fill(&half(rect.top() - 1.0, rect.center().y), points, top, middle.lerp_to_gamma(top, 0.12));
    fill(&half(rect.center().y, rect.bottom() + 1.0), points, middle.lerp_to_gamma(bottom, -0.0), bottom);
}

fn brighter(paint: Paint, by: f32) -> Paint {
    paint.map(|c| c.lerp_to_gamma(if by < 0.0 { Color32::BLACK } else { Color32::WHITE }, by.abs()))
}

fn shaded(paint: &Painter, at: Pos2, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    paint.text(at + vec2(1.0, 1.5), align, text, font.clone(), Color32::from_black_alpha(150));
    paint.text(at, align, text, font, color)
}

/// A window of the game's interface. Returns the room inside it.
pub fn window(paint: &Painter, rect: Rect, title: &str) -> Rect {
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let shape = |g: f32| vec![pos2(l + 20.0 - g * 0.4, t - g), pos2(r + g, t - g), pos2(r + g, b - 26.0 + g * 0.4), pos2(r - 26.0 + g * 0.4, b + g),
                              pos2(l + 26.0 - g * 0.4, b + g), pos2(l - g, b - 34.0 + g * 0.4), pos2(l - g, t + 34.0 - g * 0.4)];
    for (g, a) in [(9.0, 26), (6.0, 38), (3.0, 55)] {
        fill(paint, &shape(g), Color32::from_black_alpha(a), Color32::from_black_alpha(a));
    }
    fill(paint, &shape(0.0), Color32::from_rgba_unmultiplied(34, 86, 144, 236), Color32::from_rgba_unmultiplied(9, 32, 64, 244));
    // The bright fin down the left edge.
    let fin = [pos2(l + 20.0, t), pos2(l + 27.0, t), pos2(l + 7.0, t + 36.0), pos2(l + 7.0, b - 36.0), pos2(l + 32.0, b), pos2(l + 26.0, b), pos2(l, b - 34.0), pos2(l, t + 34.0)];
    for quad in [[0, 1, 2, 7], [7, 2, 3, 6], [6, 3, 4, 5]] {
        fill(paint, &quad.map(|i| fin[i]), rgb(160, 200, 244), rgb(94, 146, 208));
    }
    outline(paint, &shape(0.0), 1.2, EDGE);
    // Title, and the double line that steps down beside it.
    let bar = Rect::from_min_max(pos2(l + 22.0, t + 12.0), pos2(r - 8.0, t + 42.0));
    fill(paint, &[bar.left_top(), pos2(bar.right() - 90.0, bar.top()), pos2(bar.right() - 112.0, bar.bottom()), bar.left_bottom()], Color32::from_rgba_unmultiplied(120, 172, 228, 120), Color32::from_rgba_unmultiplied(40, 84, 138, 60));
    let text = shaded(paint, bar.left_center() + vec2(10.0, 1.0), Align2::LEFT_CENTER, title, square(19.0), TEXT);
    let from = (text.right() + 24.0).max(bar.right() - 150.0);
    paint.add(Shape::line(vec![pos2(from, bar.bottom() + 1.0), pos2(from + 14.0, bar.bottom() - 10.0), pos2(bar.right(), bar.bottom() - 10.0)], Stroke::new(1.0, EDGE)));
    fill(paint, &[pos2(from + 22.0, bar.bottom() - 6.0), pos2(bar.right(), bar.bottom() - 6.0), pos2(bar.right(), bar.bottom() - 3.0), pos2(from + 19.0, bar.bottom() - 3.0)], rgb(150, 194, 240), rgb(110, 160, 216));
    Rect::from_min_max(pos2(l + 22.0, t + 52.0), pos2(r - 16.0, b - 16.0))
}

/// One column of a window: a steel title bar over darker glass. Returns the room inside it.
pub fn column(paint: &Painter, rect: Rect, title: &str) -> Rect {
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 25.0));
    let (body, c) = (Rect::from_min_max(bar.left_bottom(), rect.max), 18.0);
    let shape = [body.left_top(), body.right_top(), body.right_bottom() - vec2(0.0, c), body.right_bottom() - vec2(c, 0.0), body.left_bottom()];
    fill(paint, &shape, Color32::from_rgba_unmultiplied(12, 42, 80, 170), Color32::from_rgba_unmultiplied(4, 18, 40, 200));
    outline(paint, &shape, 1.0, Color32::from_rgba_unmultiplied(104, 160, 222, 130));
    fade_down(paint, bar, rgb(186, 214, 244), rgb(112, 156, 210));
    paint.text(bar.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, title, square(14.0), rgb(14, 40, 78));
    Rect::from_min_max(body.min + vec2(14.0, 12.0), body.max - vec2(14.0, 14.0))
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(square(14.0)).color(TEXT));
}

fn button(ui: &mut Ui, label: &str, size: Vec2, enabled: bool) -> (Rect, Response, f32) {
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), 2, Stroke::new(2.0, AMBER), egui::StrokeKind::Outside);
        response.scroll_to_me(None);
    }
    let light = if !enabled { 0.0 } else if response.is_pointer_button_down_on() { -0.18 } else if response.hovered() || response.has_focus() { 0.2 } else { 0.0 };
    (rect, if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }, light)
}

/// The main button of a screen: the game's Play button, light fanning out above it.
pub fn main_button(ui: &mut Ui, label: &str, enabled: bool, color: Paint) -> Response {
    let (area, response, light) = button(ui, label, vec2(ui.available_width(), 70.0), enabled);
    let rect = Rect::from_center_size(pos2(area.center().x, area.bottom() - 19.0), vec2(area.width().min(250.0), 36.0));
    let (paint, color) = (ui.painter(), if enabled { brighter(color, light) } else { OFF });
    if enabled {
        let from = pos2(rect.center().x, rect.top() + 16.0);
        for i in -5i32..=5 {
            let (sin, cos) = (i as f32 * 0.23).sin_cos();
            let (out, side) = (vec2(sin * 1.7, -cos), vec2(cos, sin * 0.6) * 3.4);
            let far = from + out * (56.0 - i.abs() as f32 * 4.0);
            let mut ray = Mesh::default();
            for (pos, a) in [(from - side * 0.4, 170), (from + side * 0.4, 170), (far + side, 0), (far - side, 0)] {
                let c = color[0];
                ray.vertices.push(Vertex { pos, uv: WHITE_UV, color: Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a) });
            }
            ray.indices = vec![0, 1, 2, 0, 2, 3];
            paint.add(Shape::mesh(ray));
        }
    }
    let shape = [rect.left_top() + vec2(18.0, 0.0), rect.right_top() - vec2(18.0, 0.0), rect.right_top() + vec2(0.0, 18.0),
                 rect.right_bottom() - vec2(6.0, 0.0), rect.left_bottom() + vec2(6.0, 0.0), rect.left_top() + vec2(0.0, 18.0)];
    bevel(paint, &shape, rect, color);
    outline(paint, &shape, 1.3, brighter(color, 0.45)[0]);
    shaded(paint, rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, label, square(18.0), if enabled { TEXT } else { MUTED });
    response
}

/// One of the names along the top that switch screens.
pub fn tab(ui: &mut Ui, label: &str, selected: bool, dot: Option<Color32>) -> bool {
    let (rect, response, light) = button(ui, label, vec2(150.0, 30.0), true);
    let paint = ui.painter();
    let shape = [rect.left_top() + vec2(12.0, 0.0), rect.right_top(), rect.right_bottom() - vec2(12.0, 0.0), rect.left_bottom()];
    if selected {
        bevel(paint, &shape, rect, brighter(PICKED, light));
    } else {
        fill(paint, &shape, Color32::from_rgba_unmultiplied(30, 74, 124, if light == 0.0 { 215 } else { 255 }), Color32::from_rgba_unmultiplied(10, 34, 66, 235));
    }
    outline(paint, &shape, 1.0, if selected { PICKED[0] } else { Color32::from_rgba_unmultiplied(104, 160, 222, 170) });
    let text = shaded(paint, rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, label, square(14.0), if selected { TEXT } else { SOFT });
    if let Some(color) = dot {
        paint.circle_filled(pos2(text.left() - 10.0, rect.center().y), 4.0, color);
    }
    response.clicked()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Corner {
    Close,
    FullScreen,
    Window,
    Minimise,
}

/// The buttons in the window's corner.
pub fn window_button(ui: &mut Ui, kind: Corner) -> bool {
    let close = kind == Corner::Close;
    let name = match kind { Corner::Close => "Close", Corner::FullScreen => "Full screen (F11)", Corner::Window => "Back to a window (F11)", Corner::Minimise => "Minimise" };
    let (rect, response, light) = button(ui, name, vec2(34.0, 20.0), true);
    let paint = ui.painter();
    let shape = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom() + vec2(12.0, 0.0), rect.left_top() + vec2(0.0, 6.0)];
    bevel(paint, &shape, rect, brighter(if close { DANGER } else { PICKED }, light));
    let (c, stroke) = (rect.center() + vec2(3.0, 0.0), Stroke::new(2.2, TEXT));
    let square = |at: Rect| paint.rect_stroke(at, 0, Stroke::new(1.8, TEXT), egui::StrokeKind::Inside);
    match kind {
        Corner::Close => {
            paint.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], stroke);
            paint.line_segment([c + vec2(4.0, -4.0), c + vec2(-4.0, 4.0)], stroke);
        }
        Corner::Minimise => { paint.line_segment([c + vec2(-5.0, 3.0), c + vec2(5.0, 3.0)], stroke); }
        Corner::FullScreen => { square(Rect::from_center_size(c, vec2(13.0, 10.0))); }
        Corner::Window => {
            square(Rect::from_center_size(c + vec2(2.0, -1.5), vec2(9.0, 7.0)));
            square(Rect::from_center_size(c + vec2(-2.0, 1.5), vec2(9.0, 7.0)));
        }
    }
    response.on_hover_text(name).clicked()
}

/// A list entry: a name, a quieter note and a status light.
pub fn row(ui: &mut Ui, name: &str, note: &str, dot: Color32, selected: bool) -> Response {
    let (rect, response, light) = button(ui, &format!("{name}, {note}"), vec2(ui.available_width(), 42.0), true);
    let paint = ui.painter();
    let shape = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let color = brighter(if selected { PICKED } else { TEAL }, light);
    bevel(paint, &shape, rect, color);
    outline(paint, &shape, 1.0, color[0]);
    let clip = paint.with_clip_rect(rect.shrink(4.0));
    shaded(&clip, rect.left_center() + vec2(14.0, -7.0), Align2::LEFT_CENTER, name, square(15.0), TEXT);
    clip.text(rect.left_center() + vec2(14.0, 10.0), Align2::LEFT_CENTER, note, FontId::proportional(12.0), SOFT);
    if dot != Color32::TRANSPARENT {
        paint.circle_filled(rect.right_center() - vec2(18.0, 0.0), 6.0, Color32::from_black_alpha(110));
        paint.circle_filled(rect.right_center() - vec2(18.0, 0.0), 4.5, dot);
    }
    response
}

/// A list entry that is either chosen or not.
pub fn choice(ui: &mut Ui, name: &str, note: &str, chosen: bool) -> bool {
    row(ui, name, note, Color32::TRANSPARENT, chosen).clicked()
}

/// A heading with a quiet word at the other end of the line.
pub fn heading_note(ui: &mut Ui, text: &str, note: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, square(14.0), TEXT);
    ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, note, FontId::proportional(12.0), MUTED);
}

/// A goal: its name, a bar and how many of its parts are there.
pub fn progress(ui: &mut Ui, name: &str, (done, all): (usize, usize), now: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let paint = ui.painter();
    let label = paint.text(rect.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(13.5), if now { TEXT } else { SOFT });
    if now {
        let tag = Rect::from_center_size(pos2(label.right() + 24.0, rect.center().y), vec2(34.0, 13.0));
        paint.rect_filled(tag, 1, PICKED[1]);
        paint.text(tag.center() + vec2(0.0, 0.5), Align2::CENTER_CENTER, "NOW", square(9.5), TEXT);
    }
    let bar = Rect::from_min_max(pos2(rect.left() + 142.0, rect.center().y - 4.0), pos2(rect.right() - 52.0, rect.center().y + 4.0));
    paint.rect(bar, 0, rgb(6, 20, 40), Stroke::new(1.0, Color32::from_rgba_unmultiplied(104, 160, 222, 120)), egui::StrokeKind::Outside);
    if done > 0 {
        let part = bar.width() * done as f32 / all.max(1) as f32;
        fade_down(paint, Rect::from_min_size(bar.min, vec2(part.max(3.0), bar.height())), GREEN, rgb(92, 164, 28));
    }
    paint.text(rect.right_center(), Align2::RIGHT_CENTER, format!("{done} / {all}"), FontId::proportional(12.5), if done > 0 { TEXT } else { MUTED });
}

/// A switch in a list: a box with a tick, a name and what it does.
pub fn switch(ui: &mut Ui, name: &str, note: &str, on: bool) -> bool {
    let (rect, response, light) = button(ui, name, vec2(ui.available_width(), 38.0), true);
    let paint = ui.painter();
    let shape = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let color = brighter(if on { PICKED } else { TEAL }, light);
    bevel(paint, &shape, rect, color);
    outline(paint, &shape, 1.0, color[0]);
    let tick = Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(16.0, 16.0));
    paint.rect(tick, 0, Color32::from_black_alpha(120), Stroke::new(1.3, if on { GREEN } else { MUTED }), egui::StrokeKind::Inside);
    if on {
        paint.add(Shape::line(vec![tick.min + vec2(4.0, 8.0), tick.min + vec2(7.0, 11.5), tick.min + vec2(13.0, 3.5)], Stroke::new(2.4, GREEN)));
    }
    shaded(paint, rect.left_center() + vec2(38.0, -6.5), Align2::LEFT_CENTER, name, square(13.5), TEXT);
    paint.text(rect.left_center() + vec2(38.0, 9.0), Align2::LEFT_CENTER, note, FontId::proportional(11.5), SOFT);
    response.clicked()
}

/// A plain button of the given width.
pub fn small_button(ui: &mut Ui, label: &str, width: f32, enabled: bool, color: Paint) -> bool {
    let (rect, response, light) = button(ui, label, vec2(width, 28.0), enabled);
    let paint = ui.painter();
    let shape = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let color = if enabled { brighter(color, light) } else { OFF };
    bevel(paint, &shape, rect, color);
    outline(paint, &shape, 1.0, color[0]);
    shaded(paint, rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, label, square(13.0), if enabled { TEXT } else { MUTED });
    response.clicked()
}
