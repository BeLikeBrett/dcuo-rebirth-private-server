//! The launcher's own look: a worn DC comic from the nineties. Flat colors with an ink outline, printed dots where there is
//! shade, scratches and film grain on top, and no gloss. Everything has the same shape: a plate with its corners cut off.
use eframe::egui::{
    self, epaint::Vertex, pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, FontData,
    FontDefinitions, FontFamily, FontId, Id, Mesh, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, TextStyle, TextureHandle,
    TextureOptions, TextureWrapMode, ThemePreference, Ui, Vec2, WidgetInfo,
};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The ink everything is drawn with.
pub const VOID: Color32 = rgb(8, 10, 16);
pub const NAVY: Color32 = rgb(22, 34, 51);
pub const EDGE: Color32 = rgb(66, 92, 122);
pub const BLUE: Color32 = rgb(52, 108, 170);
pub const CYAN: Color32 = rgb(150, 202, 226);
/// Paper that is not new anymore.
pub const WHITE: Color32 = rgb(243, 238, 225);
pub const SOFT: Color32 = rgb(203, 208, 208);
pub const DIM: Color32 = rgb(158, 170, 180);
pub const GREEN: Color32 = rgb(142, 188, 82);
pub const GOLD: Color32 = rgb(236, 180, 66);
pub const RED: Color32 = rgb(204, 72, 56);
pub const HERO: Color32 = rgb(122, 176, 230);
pub const VILLAIN: Color32 = rgb(232, 122, 104);

/// White or black at some strength.
pub fn light(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}
pub fn dark(a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(8, 10, 16, a)
}

/// The game's squared lettering, for names and buttons.
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

/// The pictures of the launcher (Phosphor, app/assets/fonts/icons.ttf holds only these).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Home = 0xE2C2,
    Record = 0xE3EE,
    Hero = 0xE9F4,
    Progress = 0xE150,
    Servers = 0xE2A0,
    Settings = 0xE272,
    Goal = 0xE47C,
    Story = 0xE0E6,
    Powers = 0xE2DE,
    Combat = 0xE5BA,
    World = 0xE31A,
    Group = 0xE68E,
    Episodes = 0xE8B2,
    Tick = 0xE184,
    Half = 0xE18C,
    Star = 0xE46A,
    Pad = 0xE26E,
    Send = 0xE398,
    Update = 0xE028,
}

pub fn icon(paint: &Painter, at: Pos2, which: Icon, size: f32, color: Color32) {
    let sign = char::from_u32(which as u32).unwrap_or(' ').to_string();
    let galley = paint.layout_no_wrap(sign, FontId::new(size, FontFamily::Name("icons".into())), color);
    // By what is drawn and not by the line it is on, or it sits too low.
    let middle = galley.mesh_bounds.center().to_vec2();
    paint.galley(at - middle, galley, color);
}

/// The one shape everything here has: a plate with its corners cut off.
pub fn cut(r: Rect, c: f32) -> Vec<Pos2> {
    let c = c.min(r.height() / 2.0).min(r.width() / 2.0);
    vec![pos2(r.left() + c, r.top()), pos2(r.right() - c, r.top()), pos2(r.right(), r.top() + c), pos2(r.right(), r.bottom() - c),
         pos2(r.right() - c, r.bottom()), pos2(r.left() + c, r.bottom()), pos2(r.left(), r.bottom() - c), pos2(r.left(), r.top() + c)]
}

/// The same, standing on something.
fn cut_top(r: Rect, c: f32) -> Vec<Pos2> {
    vec![pos2(r.left() + c, r.top()), pos2(r.right() - c, r.top()), pos2(r.right(), r.top() + c), r.right_bottom(), r.left_bottom(), pos2(r.left(), r.top() + c)]
}

/// A list to pick from, or a line to type in, on a plate like everything else. egui's own box is drawn as nothing.
pub fn boxed(ui: &mut Ui, paints: &Paints, inside: impl FnOnce(&mut Ui) -> Response) -> Response {
    let below = ui.painter().add(Shape::Noop);
    let r = ui.scope(|ui| {
        let v = ui.visuals_mut();
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke) = (Color32::TRANSPARENT, Color32::TRANSPARENT, Stroke::NONE);
        }
        (v.extreme_bg_color, v.text_edit_bg_color, v.selection.stroke) = (Color32::TRANSPARENT, None, Stroke::NONE);
        inside(ui)
    }).inner;
    let warm = ui.ctx().animate_bool_with_time(r.id.with("box"), r.hovered() || r.has_focus(), 0.10);
    let plate = paints.plate(&cut(r.rect.shrink(1.0), 6.0), mix(rgb(29, 44, 65), rgb(42, 65, 94), warm), Stroke::new(1.6, mix(EDGE, CYAN, warm)));
    ui.painter().set(below, plate);
    r
}

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, family, data) in [
        ("title", FontFamily::Name("title".into()), &include_bytes!("../../crates/look/assets/Aldrich.ttf")[..]),
        ("strong", FontFamily::Name("strong".into()), &include_bytes!("../../crates/look/assets/LiberationSans-Bold.ttf")[..]),
        ("poster", FontFamily::Name("poster".into()), &include_bytes!("../assets/fonts/Anton.ttf")[..]),
        ("icons", FontFamily::Name("icons".into()), &include_bytes!("../assets/fonts/icons.ttf")[..]),
        ("text", FontFamily::Proportional, &include_bytes!("../../crates/look/assets/LiberationSans-Regular.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), FontData::from_static(data).into());
        fonts.families.insert(family, std::iter::once(name.to_owned()).chain(fallback.iter().cloned()).collect());
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, text(15.0));
        style.text_styles.insert(TextStyle::Button, text(15.0));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.5));
        style.spacing.item_spacing = [8.0, 5.0].into();
        style.spacing.button_padding = [12.0, 6.0].into();
        style.spacing.interact_size.y = 32.0;
        style.spacing.menu_margin = egui::Margin::same(4);
        // Slim, and wider to grab as soon as the mouse is near.
        style.spacing.scroll = egui::style::ScrollStyle {
            floating_width: 5.0,
            bar_width: 9.0,
            floating_allocated_width: 16.0,
            handle_min_length: 44.0,
            foreground_color: true,
            dormant_background_opacity: 0.55,
            active_background_opacity: 0.55,
            interact_background_opacity: 0.9,
            dormant_handle_opacity: 0.85,
            active_handle_opacity: 0.95,
            interact_handle_opacity: 1.0,
            ..egui::style::ScrollStyle::floating()
        };
        let v = &mut style.visuals;
        v.override_text_color = Some(WHITE);
        v.panel_fill = VOID;
        v.window_fill = NAVY;
        v.window_stroke = Stroke::new(1.5, EDGE);
        v.menu_corner_radius = CornerRadius::ZERO;
        v.extreme_bg_color = rgb(11, 16, 25);
        v.slider_trailing_fill = true;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::ZERO;
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke) = (rgb(48, 72, 100), rgb(33, 50, 73), Stroke::new(1.5, EDGE));
            w.expansion = 0.0;
        }
        // The first of these is also the handle of a scroll bar, so it has to stand out.
        v.widgets.inactive.fg_stroke = Stroke::new(1.5, rgb(126, 154, 182));
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, CYAN);
        v.widgets.active.fg_stroke = Stroke::new(1.5, WHITE);
        (v.widgets.hovered.bg_fill, v.widgets.hovered.weak_bg_fill, v.widgets.hovered.bg_stroke) = (rgb(66, 100, 138), rgb(44, 68, 98), Stroke::new(1.5, CYAN));
        v.selection.bg_fill = BLUE;
        v.selection.stroke = Stroke::new(1.0, WHITE);
    });
    // One notch of the wheel goes a bit further, and egui eases into it.
    ctx.options_mut(|o| o.input_options.line_scroll_speed = 64.0);
}

/// Whether a controller moves through the screen, so that what it is on lights up like something under the mouse.
pub fn set_pad(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("pad"), on));
}
fn is_hot(ui: &Ui, r: &Response) -> bool {
    ui.is_enabled() && (r.hovered() || (r.has_focus() && ui.data(|d| d.get_temp(Id::unique("pad")).unwrap_or(false))))
}
/// How lit something is, from 0 to 1, moving there softly.
pub fn lit(ui: &Ui, r: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(r.id.with("warm"), is_hot(ui, r), 0.10)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}
/// Added to what is below instead of covering it.
pub fn glow(c: Color32, strength: f32) -> Color32 {
    let s = |v: u8| (f32::from(v) * strength).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(s(c.r()), s(c.g()), s(c.b()), 0)
}

/// Small pictures that everything else is painted with.
#[derive(Clone)]
pub struct Paints {
    /// A dot of light, soft to its edge.
    spark: TextureHandle,
    /// The round dots of old print.
    dots: TextureHandle,
    /// Scuffs, specks and scratches.
    grit: TextureHandle,
    /// Film grain, some of it lighter and some of it darker.
    grain: TextureHandle,
}

const TILED: TextureOptions = TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR };

/// The same "random" number for the same place every time.
fn dice(x: u32, y: u32) -> f32 {
    let v = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    ((v ^ (v >> 15)) & 0xffff) as f32 / 65535.0
}

/// How worn something is at each place. It fits together at its edges.
fn grit() -> ColorImage {
    const N: usize = 256;
    let at = |x: usize, y: usize, cells: usize, seed: u32| {
        let (fx, fy) = ((x * cells) as f32 / N as f32, (y * cells) as f32 / N as f32);
        let soft = |t: f32| t * t * (3.0 - 2.0 * t);
        let (tx, ty) = (soft(fx.fract()), soft(fy.fract()));
        let v = |dx: usize, dy: usize| dice(((fx as usize + dx) % cells) as u32 + seed * 97, ((fy as usize + dy) % cells) as u32 + seed * 31);
        let (a, b) = (v(0, 0) + (v(1, 0) - v(0, 0)) * tx, v(0, 1) + (v(1, 1) - v(0, 1)) * tx);
        a + (b - a) * ty
    };
    let mut worn: Vec<f32> = (0..N * N).map(|i| {
        let (x, y) = (i % N, i / N);
        let clouds = at(x, y, 5, 1) * 0.5 + at(x, y, 13, 2) * 0.3 + at(x, y, 37, 3) * 0.2;
        let speck = if dice(x as u32 + 700, y as u32 + 300) > 0.985 { 0.55 } else { 0.0 };
        ((clouds - 0.46) * 2.6).clamp(0.0, 1.0) * (0.35 + 0.65 * dice(x as u32, y as u32)) + speck
    }).collect();
    // Scratches: long, thin and nearly straight.
    for n in 0..26u32 {
        let r = |k: u32| dice(n * 13 + k, 991);
        let (mut x, mut y, turn) = (r(0) * N as f32, r(1) * N as f32, r(2) * 0.9 - 0.45);
        for step in 0..(14.0 + r(3) * 70.0) as u32 {
            let i = (y as usize % N) * N + x as usize % N;
            worn[i] = (worn[i] + 0.25 + 0.35 * dice(step, n)).min(1.0);
            (x, y) = ((x + turn.cos()).rem_euclid(N as f32), (y + turn.sin()).rem_euclid(N as f32));
        }
    }
    ColorImage::new([N, N], worn.into_iter().map(|v| Color32::from_white_alpha((v.min(1.0) * 255.0) as u8)).collect())
}

fn grain() -> ColorImage {
    const N: usize = 256;
    let pixels = (0..N * N).map(|i| {
        let (x, y) = ((i % N) as u32, (i / N) as u32);
        // Three dice together land in the middle most of the time.
        let v = (dice(x, y) + dice(x + 401, y + 77) + dice(x + 83, y + 907)) / 1.5 - 1.0;
        let much = (v.abs() * 255.0).min(255.0) as u8;
        if v > 0.0 { Color32::from_white_alpha(much) } else { Color32::from_black_alpha(much) }
    }).collect();
    ColorImage::new([N, N], pixels)
}

impl Paints {
    pub fn new(ctx: &Context) -> Self {
        const N: usize = 64;
        let spark = (0..N * N).map(|i| {
            let at = vec2((i % N) as f32 - 31.5, (i / N) as f32 - 31.5).length() / 31.5;
            Color32::from_white_alpha(((1.0 - at).max(0.0).powf(2.2) * 255.0) as u8)
        }).collect();
        let dots = (0..32 * 32).map(|i| {
            let at = pos2((i % 32) as f32, (i / 32) as f32);
            let near = [(8.0, 8.0), (24.0, 24.0)].iter().map(|&(x, y)| at.distance(pos2(x, y))).fold(f32::MAX, f32::min);
            Color32::from_white_alpha(((6.6 - near).clamp(0.0, 1.0) * 255.0) as u8)
        }).collect();
        Self {
            spark: ctx.load_texture("spark", ColorImage::new([N, N], spark), TextureOptions::LINEAR),
            dots: ctx.load_texture("dots", ColorImage::new([32, 32], dots), TILED),
            grit: ctx.load_texture("grit", grit(), TILED),
            grain: ctx.load_texture("grain", grain(), TILED),
        }
    }

    pub fn glow(&self, paint: &Painter, at: Rect, color: Color32, strength: f32) {
        if strength > 0.004 {
            paint.image(self.spark.id(), at, whole(), glow(color, strength));
        }
    }

    /// Printed dots that come in from one side: from the top, or from the bottom.
    pub fn dots(&self, paint: &Painter, at: Rect, color: Color32, up: bool) {
        let none = Color32::TRANSPARENT;
        paint.add(tiled(&self.dots, &[at.left_top(), at.right_top(), at.right_bottom(), at.left_bottom()], 9.0, Pos2::ZERO, |p| if (p.y == at.bottom()) == up { color } else { none }));
    }

    pub fn grit(&self, paint: &Painter, at: Rect, color: Color32, moved: f32) {
        paint.add(tiled(&self.grit, &[at.left_top(), at.right_top(), at.right_bottom(), at.left_bottom()], 256.0, at.min - vec2(moved, 0.0), |_| color));
    }

    /// Over everything, like on film. As fine as the screen can show it.
    pub fn grain(&self, paint: &Painter, at: Rect, strength: u8) {
        let fine = 256.0 * 1.25 / paint.pixels_per_point();
        paint.add(tiled(&self.grain, &[at.left_top(), at.right_top(), at.right_bottom(), at.left_bottom()], fine, Pos2::ZERO, |_| Color32::from_white_alpha(strength)));
    }

    /// Something to put things on, or to press: flat color, printed dots where it is in the shade, and a bit worn.
    pub fn plate(&self, shape: &[Pos2], color: Color32, line: Stroke) -> Shape {
        let at = Rect::from_points(shape);
        let dark = mix(color, VOID, 0.72);
        let lower = |p: Pos2| ((p.y - at.top()) / at.height().max(1.0) - 0.30).max(0.0) / 0.70;
        Shape::Vec(vec![
            Shape::convex_polygon(shape.to_vec(), color, Stroke::NONE),
            tiled(&self.dots, shape, 7.0, at.min, |p| dark.gamma_multiply(0.34 * lower(p))),
            tiled(&self.grit, shape, 230.0, at.min - at.size() * 1.7, |_| dark.gamma_multiply(0.34)),
            Shape::closed_line(shape.to_vec(), line),
        ])
    }
}

/// A shape covered with a small picture over and over, every `size` points from `start` on.
fn tiled(texture: &TextureHandle, shape: &[Pos2], size: f32, start: Pos2, color: impl Fn(Pos2) -> Color32) -> Shape {
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.vertices.extend(shape.iter().map(|&pos| Vertex { pos, uv: ((pos - start) / size).to_pos2(), color: color(pos) }));
    mesh.indices.extend((2..shape.len() as u32).flat_map(|i| [0, i - 1, i]));
    Shape::mesh(mesh)
}

pub fn whole() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

pub fn write(paint: &Painter, at: Pos2, anchor: Align2, what: &str, font: FontId, color: Color32) -> Rect {
    paint.text(at, anchor, what, font, color)
}

/// With a shadow, for names on something bright or busy.
pub fn shaded(paint: &Painter, at: Pos2, anchor: Align2, what: &str, font: FontId, color: Color32) -> Rect {
    write(paint, at + vec2(0.0, 1.5), anchor, what, font.clone(), dark(150));
    write(paint, at, anchor, what, font, color)
}

/// Heavy capitals for a poster.
pub fn poster(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("poster".into()))
}

/// Text that is cut to fit, and runs through from end to end for as long as it is wanted.
pub fn sliding(ui: &Ui, id: egui::Id, rect: Rect, what: &str, font: FontId, color: Color32, run: bool) {
    let paint = ui.painter();
    let whole = paint.layout_no_wrap(what.to_owned(), font.clone(), color);
    let since = id.with("slides");
    if !run {
        ui.data_mut(|d| d.remove::<f64>(since));
        return short(paint, rect.left_center(), what, font, color, rect.width());
    }
    let now = ui.input(|i| i.time);
    let start = ui.data_mut(|d| *d.get_temp_mut_or(since, now));
    // A moment to see where it begins, then at the pace of reading, over and over.
    let round = (whole.size().x + 44.0).max(rect.width() + 12.0);
    let gone = ((now - start - 0.35).max(0.0) * 62.0) as f32 % round;
    let paint = paint.with_clip_rect(rect.intersect(ui.clip_rect()));
    let y = rect.center().y - whole.size().y / 2.0;
    paint.galley(pos2(rect.left() - gone, y), whole.clone(), color);
    paint.galley(pos2(rect.left() - gone + round, y), whole, color);
    ui.ctx().request_repaint();
}

/// Text cut to fit a width.
pub fn short(paint: &Painter, at: Pos2, what: &str, font: FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(what.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let galley = paint.layout_job(job);
    paint.galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one thing to do here.
    Main,
    Stop,
    Plain,
}

/// A key that goes down a little when it is pressed.
fn press(ui: &Ui, paints: &Paints, rect: Rect, r: &Response, color: Color32, enabled: bool, corner: f32) -> (Pos2, Color32) {
    let warm = if enabled { lit(ui, r) } else { 0.0 };
    let deep = (rect.height() * 0.07).clamp(2.0, 5.0);
    let down = if r.is_pointer_button_down_on() { deep } else { 0.0 };
    let color = if enabled { mix(color, WHITE, warm * 0.16) } else { mix(color, NAVY, 0.78) };
    let top = Rect::from_min_max(rect.min, rect.max - vec2(0.0, deep)).translate(vec2(0.0, down));
    let paint = ui.painter();
    paint.add(Shape::convex_polygon(cut(rect.expand(1.5), corner + 0.5), VOID, Stroke::NONE));
    paint.add(Shape::convex_polygon(cut(rect, corner), mix(color, VOID, 0.58), Stroke::NONE));
    paint.add(paints.plate(&cut(top, corner), color, Stroke::new(1.5, VOID)));
    if enabled {
        // Where the light catches the edge.
        let y = top.top() + 2.2;
        paint.line_segment([pos2(top.left() + corner + 1.0, y), pos2(top.right() - corner - 1.0, y)], Stroke::new(1.4, mix(color, WHITE, 0.45 + warm * 0.4)));
    }
    (top.center() + vec2(0.0, 1.0), if enabled { WHITE } else { mix(DIM, NAVY, 0.25) })
}

/// A button, as wide as what it says.
pub fn button(ui: &mut Ui, paints: &Paints, label: &str, kind: Kind, enabled: bool) -> Response {
    let main = kind != Kind::Plain;
    let font = title(if main { 17.5 } else { 14.0 });
    let wide = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), WHITE).size().x;
    let size = if main { vec2(wide + 48.0, 41.0) } else { vec2(wide + 28.0, 32.0) };
    sized(ui, paints, label, kind, enabled, font, size)
}

/// A button of a size of its own.
pub fn sized(ui: &mut Ui, paints: &Paints, label: &str, kind: Kind, enabled: bool, font: FontId, size: Vec2) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, if enabled && ui.is_enabled() { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let color = match kind { Kind::Main => BLUE, Kind::Stop => RED, Kind::Plain => rgb(58, 80, 106) };
    let (at, color) = press(ui, paints, rect, &r, color, enabled, if kind != Kind::Plain { 7.0 } else { 6.0 });
    shaded(ui.painter(), at, Align2::CENTER_CENTER, label, font, color);
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

/// The way to another page: its picture above its name, or beside it when there is little height. All of them stand on one
/// bar, and the one of the page that is shown is made of the same.
pub fn tab(ui: &Ui, paints: &Paints, rect: Rect, which: Icon, name: &str, here: bool, size: f32) -> Response {
    let ground = if here { BLUE } else { rgb(27, 41, 60) };
    tab_of(ui, paints, rect, which, name, here, size, ground)
}

/// The same in a color of its own, for something that isn't always there.
#[allow(clippy::too_many_arguments)]
pub fn tab_of(ui: &Ui, paints: &Paints, rect: Rect, which: Icon, name: &str, here: bool, size: f32, ground: Color32) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(("tab", which as u32)), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, here, name));
    let warm = lit(ui, &r);
    let paint = ui.painter();
    let big = rect.height() > 44.0;
    let side = if big { 3.0 } else { 1.5 };
    let plate = Rect::from_min_max(rect.min + vec2(side, if here { 0.0 } else if big { 4.0 } else { 2.0 }), rect.max - vec2(side, 0.0));
    let shape = cut_top(plate, if big { 9.0 } else { 6.0 });
    paint.add(paints.plate(&shape, if here { ground } else { mix(ground, BLUE, warm * 0.45) }, Stroke::NONE));
    // Its outline is open where it stands on the bar.
    let mut line = vec![shape[4], shape[5], shape[0], shape[1], shape[2], shape[3]];
    paint.add(Shape::line(line.clone(), Stroke::new(3.0, VOID)));
    line.iter_mut().for_each(|p| *p = plate.center() + (*p - plate.center()) * (vec2(plate.width() - 3.0, plate.height() - 3.0) / plate.size()));
    (line[0].y, line[5].y) = (plate.bottom(), plate.bottom());
    paint.add(Shape::line(line, Stroke::new(1.4, if here { mix(ground, WHITE, 0.42 + warm * 0.3) } else { mix(rgb(54, 76, 102), CYAN, warm * 0.6) })));
    let color = if here { WHITE } else { mix(SOFT, WHITE, warm) };
    let picture = if here { WHITE } else { mix(CYAN, WHITE, warm) };
    let (c, font) = (plate.center(), title(size));
    if big {
        icon(paint, c + vec2(0.0, -9.0), which, 22.0, picture);
        shaded(paint, c + vec2(0.0, 13.0), Align2::CENTER_CENTER, name, font, color);
    } else {
        let wide = paint.layout_no_wrap(name.to_owned(), font.clone(), WHITE).size().x;
        let beside = if rect.width() > wide + 34.0 { 21.0 } else { 0.0 };
        if beside > 0.0 {
            icon(paint, c - vec2(wide / 2.0 + 2.0, 0.0), which, 16.0, picture);
        }
        shaded(paint, c + vec2(beside / 2.0, 1.0), Align2::CENTER_CENTER, name, font, color);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// What the big one does right now.
#[derive(Clone, Copy, PartialEq)]
pub enum Big {
    Play,
    Stop,
}

/// The big one: what this whole program is for. The only thing here in this yellow, so it is found right away.
pub fn play(ui: &Ui, paints: &Paints, rect: Rect, what: Big, enabled: bool) -> Response {
    let label = if what == Big::Play { "PLAY" } else { "STOP" };
    let r = ui.interact(rect, ui.scope_id().with(label), if enabled && ui.is_enabled() { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let (at, color) = press(ui, paints, rect, &r, if what == Big::Play { rgb(232, 170, 48) } else { RED }, enabled, rect.height() * 0.19);
    let color = match what { Big::Play if enabled => rgb(26, 20, 14), _ => color };
    let paint = ui.painter();
    // The sign is as high as the letters, and both together sit in the middle by what is seen of them.
    let word = paint.layout_no_wrap(label.to_owned(), title(rect.height() * 0.55), color);
    let seen = ink(&word);
    let high = seen.height();
    let (sign, gap) = (high * if what == Big::Play { 0.92 } else { 0.90 }, high * 0.52);
    let left = at.x - (sign + gap + seen.width()) / 2.0;
    let middle = at.y - 1.0;
    paint.add(match what {
        Big::Play => Shape::convex_polygon(vec![pos2(left, middle - high / 2.0), pos2(left + sign, middle), pos2(left, middle + high / 2.0)], color, Stroke::NONE),
        Big::Stop => Shape::rect_filled(Rect::from_center_size(pos2(left + sign / 2.0, middle), Vec2::splat(sign)), 0, color),
    });
    paint.galley(pos2(left + sign + gap, middle) - vec2(seen.left(), seen.center().y), word, color);
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

/// One of a few to choose from, side by side.
pub fn pick(ui: &mut Ui, paints: &Paints, label: &str, chosen: bool, color: Color32) -> bool {
    let font = title(13.5);
    let wide = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), WHITE).size().x;
    let (rect, r) = ui.allocate_exact_size(vec2(wide + 24.0, 30.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, label));
    let warm = lit(ui, &r);
    let paint = ui.painter();
    let (fill, line) = if chosen { (BLUE, mix(BLUE, WHITE, 0.42)) } else { (mix(rgb(29, 43, 62), BLUE, warm * 0.4), mix(EDGE, CYAN, warm)) };
    paint.add(paints.plate(&cut(rect.shrink(1.0), 6.0), fill, Stroke::new(1.5, line)));
    shaded(paint, rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, label, font, if chosen { WHITE } else { mix(mix(SOFT, color, 0.6), WHITE, warm) });
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// What a line in a list has beside its name.
#[derive(Clone, Copy)]
pub enum Mark {
    None,
    /// A lamp at the right.
    Lamp(Color32),
    /// A picture at the left.
    Icon(Icon),
}

/// A line in a list: a name and a note below it.
pub fn entry(ui: &mut Ui, paints: &Paints, name: &str, note: &str, mark: Mark, chosen: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, name));
    let warm = lit(ui, &r);
    let paint = ui.painter().with_clip_rect(rect.expand(1.0).intersect(ui.clip_rect()));
    let (fill, line) = if chosen { (BLUE, mix(BLUE, WHITE, 0.42)) } else { (mix(rgb(25, 38, 56), BLUE, warm * 0.4), mix(rgb(42, 60, 82), CYAN, warm * 0.6)) };
    paint.add(paints.plate(&cut(rect.shrink(0.8), 6.0), fill, Stroke::new(1.4, line)));
    let mut x = rect.left() + 13.0;
    // In a narrow list the name needs the room.
    if let (Mark::Icon(which), true) = (mark, rect.width() > 165.0) {
        icon(&paint, pos2(rect.left() + 24.0, rect.center().y), which, 23.0, if chosen { WHITE } else { mix(CYAN, WHITE, warm) });
        x += 31.0;
    }
    let width = rect.right() - 10.0 - x - if matches!(mark, Mark::Lamp(_)) { 18.0 } else { 0.0 };
    short(&paint, pos2(x, rect.top() + 17.0), name, title(15.0), WHITE, width);
    short(&paint, pos2(x, rect.top() + 34.0), note, text(13.5), if chosen { WHITE } else { SOFT }, width);
    if let Mark::Lamp(color) = mark {
        light_dot(&paint, pos2(rect.right() - 15.0, rect.center().y), color);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A panel on a panel.
pub fn card(paint: &Painter, paints: &Paints, rect: Rect) {
    paint.add(sheet(paints, rect));
}

fn sheet(paints: &Paints, rect: Rect) -> Shape {
    paints.plate(&cut(rect.shrink(0.8), 9.0), rgb(25, 37, 54), Stroke::new(1.6, rgb(58, 81, 108)))
}

/// A card around whatever is put in it.
pub fn group(ui: &mut Ui, paints: &Paints, name: &str, inside: impl FnOnce(&mut Ui)) {
    let behind = ui.painter().add(Shape::Noop);
    let r = egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 14)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        heading(ui, name);
        ui.add_space(5.0);
        inside(ui);
    });
    ui.painter().set(behind, sheet(paints, r.response.rect));
}

/// A small lamp.
pub fn light_dot(paint: &Painter, at: Pos2, color: Color32) {
    paint.circle_filled(at, 6.4, VOID);
    paint.circle_filled(at, 4.8, color);
}

/// A box to tick, with a word about what that means.
pub fn switch(ui: &mut Ui, name: &str, note: &str, on: bool, enabled: bool) -> bool {
    const LEFT: f32 = 38.0;
    let words = (!note.is_empty()).then(|| ui.painter().layout(note.to_owned(), text(14.5), SOFT, ui.available_width() - LEFT));
    let high = 30.0 + words.as_ref().map_or(0.0, |w| w.size().y + 4.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), high), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, name));
    let warm = if enabled { lit(ui, &r) } else { 0.0 };
    let paint = ui.painter();
    let tick = Rect::from_min_size(rect.min + vec2(1.0, 3.0), Vec2::splat(24.0));
    let (fill, line) = if on && enabled { (BLUE, mix(BLUE, WHITE, 0.45)) } else { (rgb(12, 18, 28), if enabled { rgb(104, 130, 156) } else { EDGE }) };
    paint.add(Shape::convex_polygon(cut(tick, 5.0), mix(fill, BLUE, warm * 0.35), Stroke::new(1.8, mix(line, CYAN, warm))));
    if on {
        let c = tick.center();
        paint.add(Shape::line(vec![c + vec2(-6.0, 0.0), c + vec2(-2.0, 4.8), c + vec2(6.5, -5.5)], Stroke::new(3.4, if enabled { WHITE } else { DIM })));
    }
    write(paint, pos2(rect.left() + LEFT, tick.center().y), Align2::LEFT_CENTER, name, strong(16.0), if enabled { WHITE } else { DIM });
    if let Some(words) = words {
        paint.galley(rect.min + vec2(LEFT, 29.0), words, SOFT);
    }
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand).clicked() } else { false }
}

/// A small heading inside a panel, with a line under it.
pub fn heading(ui: &mut Ui, what: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
    write(ui.painter(), rect.left_center() - vec2(0.0, 1.0), Align2::LEFT_CENTER, what, title(16.0), CYAN);
    ui.painter().hline(rect.x_range(), rect.bottom() - 1.5, Stroke::new(1.6, rgb(62, 88, 116)));
    rect
}

pub fn note(ui: &mut Ui, what: &str) {
    ui.label(egui::RichText::new(what).size(14.5).color(SOFT));
}

/// At the right of the heading that was just drawn: this comes from GitHub as it is now.
pub fn live(ui: &Ui, top: Rect) {
    let word = write(ui.painter(), top.right_center() - vec2(0.0, 1.0), Align2::RIGHT_CENTER, "Live", text(14.0), SOFT);
    light_dot(ui.painter(), pos2(word.left() - 10.0, word.center().y), GREEN);
}

/// A row of small blocks: `color` says what the one at each place, from 0 to 1, looks like. Nothing leaves it empty.
pub fn blocks(paint: &Painter, rect: Rect, color: impl Fn(f32) -> Option<Color32>) {
    let high = rect.height();
    paint.rect_filled(rect.expand(2.0), 0, rgb(70, 96, 124));
    paint.rect_filled(rect.expand(0.8), 0, VOID);
    let count = (rect.width() / (high * 0.62 + 1.6).max(4.4)).round().max(1.0);
    let step = rect.width() / count;
    for i in 0..count as usize {
        let at = Rect::from_min_size(pos2(rect.left() + step * i as f32 + 0.7, rect.top() + 0.7), vec2(step - 1.4, high - 1.4));
        match color((i as f32 + 0.5) / count) {
            Some(c) => {
                paint.rect_filled(at, 0, c);
                paint.rect_filled(Rect::from_min_max(pos2(at.left(), at.bottom() - high * 0.28), at.max), 0, mix(c, VOID, 0.34));
            }
            None => { paint.rect_filled(at, 0, rgb(24, 34, 48)); }
        }
    }
}

/// How far something is, from 0 to 1. With a shine, a brighter spot runs along it.
pub fn bar(paint: &Painter, rect: Rect, done: f32, color: Color32, shine: Option<f32>) {
    blocks(paint, rect, |t| {
        let near = shine.map_or(0.0, |s| 1.0 - ((t / done.max(0.05) - s * 1.3 + 0.15).abs() / 0.13).min(1.0));
        (t <= done).then(|| mix(color, WHITE, near * 0.55))
    });
}

/// The bar beside Play: leaning blocks that get brighter to the right, in a frame shaped like the buttons.
pub fn power_bar(paint: &Painter, paints: &Paints, rect: Rect, done: f32, color: Color32, shine: Option<f32>) {
    paint.add(Shape::convex_polygon(cut(rect.expand(1.5), 6.5), VOID, Stroke::NONE));
    paint.add(Shape::convex_polygon(cut(rect, 6.0), rgb(12, 18, 28), Stroke::new(1.5, mix(EDGE, VOID, 0.15))));
    // The same gap all around, so the blocks at the ends have the corners of the frame.
    let (inside, c) = (rect.shrink(2.8), 4.4);
    let (top, bottom) = (inside.top(), inside.bottom());
    let (lean, gap) = (inside.height() * 0.62, 3.0);
    let n = ((inside.width() - lean) / 25.0).round().max(2.0);
    let step = (inside.width() - lean + gap) / n;
    let lit = (done * n).ceil();
    for i in 0..n as usize {
        let t = (i as f32 + 0.5) / n;
        let near = shine.map_or(0.0, |s| 1.0 - ((t / done.max(0.05) - s * 1.3 + 0.15).abs() / 0.13).min(1.0));
        let on = (i as f32) < lit;
        let fill = if on { mix(mix(mix(color, VOID, 0.22), color, t), WHITE, near * 0.55) } else { rgb(25, 36, 52) };
        let (x, end) = (inside.left() + step * i as f32, inside.left() + step * (i + 1) as f32 - gap);
        let (first, last) = (i == 0, i + 1 == n as usize);
        let mut shape = if first { vec![pos2(x, bottom - c), pos2(x, top + c), pos2(x + c, top)] } else { vec![pos2(x, bottom), pos2(x + lean, top)] };
        let far = inside.right();
        shape.extend(if last { vec![pos2(far - c, top), pos2(far, top + c), pos2(far, bottom - c), pos2(far - c, bottom)] } else { vec![pos2(end + lean, top), pos2(end, bottom)] });
        if first {
            shape.push(pos2(x + c, bottom));
        }
        paint.add(if on { paints.plate(&shape, fill, Stroke::NONE) } else { Shape::convex_polygon(shape, fill, Stroke::NONE) });
        if on {
            let (a, b) = (x + if first { c } else { lean }, if last { far - c } else { end + lean });
            paint.line_segment([pos2(a, top + 0.7), pos2(b, top + 0.7)], Stroke::new(1.4, mix(fill, WHITE, 0.35)));
        }
    }
}

/// One line of a list that pops up: a lamp, a name, and a tick if it is the chosen one.
pub fn choice(ui: &mut Ui, paints: &Paints, name: &str, lamp: Option<Color32>, chosen: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
    let warm = lit(ui, &r);
    let paint = ui.painter();
    if warm > 0.0 {
        paint.add(paints.plate(&cut(rect, 5.0), mix(rgb(24, 36, 54), BLUE, warm * 0.85), Stroke::NONE));
    }
    let y = rect.center().y;
    match lamp {
        Some(color) => light_dot(paint, pos2(rect.left() + 17.0, y), color),
        None => {
            let plus = Stroke::new(2.0, mix(CYAN, WHITE, warm));
            paint.hline(rect.left() + 12.0..=rect.left() + 22.0, y, plus);
            paint.vline(rect.left() + 17.0, y - 5.0..=y + 5.0, plus);
        }
    }
    let font = if chosen { strong(14.5) } else { text(14.5) };
    short(paint, pos2(rect.left() + 33.0, y), name, font, if chosen { WHITE } else { mix(SOFT, WHITE, 0.5 + warm * 0.5) }, rect.width() - 66.0);
    if chosen {
        icon(paint, pos2(rect.right() - 17.0, y), Icon::Tick, 17.0, mix(CYAN, WHITE, warm));
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// The plate a list that pops up lies on, drawn below it.
pub fn list(ui: &mut Ui, paints: &Paints, wide: f32, inside: impl FnOnce(&mut Ui)) {
    let below = ui.painter().add(Shape::Noop);
    let r = egui::Frame::new().inner_margin(egui::Margin::same(7)).show(ui, |ui| {
        ui.set_width(wide);
        ui.spacing_mut().item_spacing.y = 2.0;
        inside(ui);
    }).response.rect;
    ui.painter().set(below, Shape::Vec(vec![
        Shape::convex_polygon(cut(r.expand(3.0), 10.0), dark(120), Stroke::NONE),
        Shape::convex_polygon(cut(r.expand(1.5), 9.0), VOID, Stroke::NONE),
        paints.plate(&cut(r, 8.5), rgb(24, 36, 54), Stroke::new(1.6, mix(EDGE, CYAN, 0.35))),
    ]));
}

/// Where the ink of a text is, seen from where it is put down. Lines have room above and below that nobody sees.
fn ink(galley: &egui::Galley) -> Rect {
    galley.mesh_bounds
}

/// The buttons of the controller in hand.
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Confirm,
    Back,
    Shoulders,
    Start,
}

pub fn glyph(paint: &Painter, left: Pos2, which: Glyph, playstation: bool) -> f32 {
    let pill = |label: &str, x: f32| {
        let galley = paint.layout_no_wrap(label.to_owned(), strong(10.5), VOID);
        let rect = Rect::from_min_size(pos2(x, left.y - 8.0), vec2(galley.size().x + 10.0, 16.0));
        paint.rect_filled(rect, 5, SOFT);
        paint.galley(rect.center() - galley.size() / 2.0, galley, VOID);
        rect.right()
    };
    let (c, r) = (left + vec2(9.0, 0.0), 9.0);
    match which {
        Glyph::Confirm | Glyph::Back if playstation => {
            paint.circle_filled(c, r, rgb(38, 36, 40));
            paint.circle_stroke(c, r, Stroke::new(1.0, light(70)));
            if which == Glyph::Confirm {
                let s = Stroke::new(1.9, rgb(140, 178, 255));
                paint.line_segment([c - vec2(3.6, 3.6), c + vec2(3.6, 3.6)], s);
                paint.line_segment([c + vec2(-3.6, 3.6), c + vec2(3.6, -3.6)], s);
            } else {
                paint.circle_stroke(c, 4.2, Stroke::new(1.9, rgb(255, 110, 110)));
            }
            left.x + 18.0
        }
        Glyph::Confirm | Glyph::Back => {
            let (letter, color) = if which == Glyph::Confirm { ("A", rgb(110, 200, 84)) } else { ("B", rgb(236, 84, 70)) };
            paint.circle_filled(c, r, color);
            write(paint, c, Align2::CENTER_CENTER, letter, strong(11.5), VOID);
            left.x + 18.0
        }
        Glyph::Shoulders => {
            let (l, r) = if playstation { ("L1", "R1") } else { ("LB", "RB") };
            let x = pill(l, left.x);
            pill(r, x + 4.0)
        }
        Glyph::Start => pill(if playstation { "OPTIONS" } else { "MENU" }, left.x),
    }
}

/// The three in the corner of the window.
#[derive(Clone, Copy, PartialEq)]
pub enum Corner {
    Minimise,
    Maximise,
    Restore,
    Close,
}

pub fn corner(ui: &mut Ui, paints: &Paints, kind: Corner) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(27.0, 22.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, match kind {
        Corner::Minimise => "Minimise",
        Corner::Maximise => "Maximise",
        Corner::Restore => "Back to a small window",
        Corner::Close => "Close",
    }));
    let warm = lit(ui, &r);
    let (paint, c) = (ui.painter(), rect.center());
    let color = mix(rgb(38, 56, 78), if kind == Corner::Close { RED } else { BLUE }, warm);
    paint.add(paints.plate(&cut(rect.shrink(0.8), 5.0), color, Stroke::new(1.4, mix(EDGE, WHITE, warm * 0.5))));
    let s = Stroke::new(1.8, mix(SOFT, WHITE, warm));
    match kind {
        Corner::Minimise => { paint.line_segment([c + vec2(-4.5, 3.5), c + vec2(4.5, 3.5)], s); }
        Corner::Close => {
            paint.line_segment([c - vec2(4.0, 4.0), c + vec2(4.0, 4.0)], s);
            paint.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], s);
        }
        Corner::Maximise => { paint.rect_stroke(Rect::from_center_size(c, vec2(10.0, 8.0)), 1, s, StrokeKind::Middle); }
        Corner::Restore => {
            paint.rect_stroke(Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(7.0, 6.0)), 1, s, StrokeKind::Middle);
            paint.add(Shape::line(vec![c + vec2(-1.0, -4.0), c + vec2(5.0, -4.0), c + vec2(5.0, 1.5)], s));
        }
    }
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Points down when open.
pub fn chevron(paint: &Painter, c: Pos2, open: f32, color: Color32) {
    let turn = egui::emath::Rot2::from_angle(open * std::f32::consts::FRAC_PI_2);
    let at = |v: Vec2| c + turn * v;
    paint.add(Shape::convex_polygon(vec![at(vec2(-2.5, -4.5)), at(vec2(3.5, 0.0)), at(vec2(-2.5, 4.5))], color, Stroke::NONE));
}
