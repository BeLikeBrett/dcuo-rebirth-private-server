//! The frame around everything: the head with the logo, the panels, and the strip with Play at the bottom.
use crate::style::*;
use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Context, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};

pub struct Scene {
    picture: Option<TextureHandle>,
    /// The one on the poster.
    print: Option<TextureHandle>,
    size: Vec2,
    /// Seconds that something moved. It stands still when nobody looks.
    clock: f32,
}

/// The poster's picture: DCUO's own Lex Luthor, already printed on old paper.
pub fn load_print() -> Option<ColorImage> {
    let p = image::load_from_memory(include_bytes!("../assets/wanted.jpg")).ok()?.to_rgb8();
    Some(ColorImage::from_rgb([p.width() as usize, p.height() as usize], &p))
}

/// The picture, unpacked away from the window's thread, with a little of the grain and the few steps of light of old film.
pub fn load() -> Option<ColorImage> {
    let mut p = image::load_from_memory(include_bytes!("../assets/background.jpg")).ok()?.to_rgb8();
    let mut roll = 0x2F6E_2B1Du32;
    for pixel in p.pixels_mut() {
        roll ^= roll << 13;
        roll ^= roll >> 17;
        roll ^= roll << 5;
        let grain = ((roll & 255) as f32 + (roll >> 8 & 255) as f32) / 255.0 - 1.0;
        let [r, g, b] = pixel.0.map(|v| f32::from(v) / 255.0);
        let gray = (r * 0.30 + g * 0.59 + b * 0.11).max(0.004);
        // Lighter in the middle, so the heroes stand out from the dust.
        let light = gray.powf(0.84);
        let level = (light * 0.78 + (light * 8.0).round() / 8.0 * 0.22) / gray;
        let tone = |v: f32, white: f32| ((0.02 + ((gray + (v - gray) * 1.10) * level + grain * 0.035) * (white - 0.02)).clamp(0.0, 1.0) * 255.0) as u8;
        pixel.0 = [tone(r, 1.0), tone(g, 0.98), tone(b, 0.94)];
    }
    Some(ColorImage::from_rgb([p.width() as usize, p.height() as usize], &p))
}

/// Old paper, and the ink on it.
pub const PAPER: Color32 = Color32::from_rgb(236, 219, 183);
pub const INK: Color32 = Color32::from_rgb(38, 28, 24);

/// Fills a shape with the picture, or with a colour that changes from point to point.
fn fan(shape: &[Pos2], texture: egui::TextureId, uv: impl Fn(Pos2) -> Pos2, color: impl Fn(Pos2) -> Color32) -> Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    mesh.vertices = shape.iter().map(|&pos| egui::epaint::Vertex { pos, uv: uv(pos), color: color(pos) }).collect();
    mesh.indices = (1..shape.len() as u32 - 1).flat_map(|i| [0, i, i + 1]).collect();
    Shape::mesh(mesh)
}

/// The bar the buttons to the pages stand on.
const BAR: f32 = 4.0;

/// Where the parts of the window are.
pub struct Parts {
    pub head: Rect,
    /// The buttons to the other pages: beside the logo, or below it in a small window.
    pub tabs: Rect,
    pub body: Rect,
    pub foot: Rect,
    /// The window is small, so only what matters is left.
    pub small: bool,
}

impl Parts {
    /// With `more` there is one tab more, at the right of the others.
    pub fn of(all: Rect, more: bool) -> Self {
        let small = all.width() < 800.0 || all.height() < 500.0;
        let across = |top: f32, bottom: f32| Rect::from_min_max(pos2(all.left(), top), pos2(all.right(), bottom));
        let foot = across(all.bottom() - if small { 66.0 } else { 82.0 }, all.bottom());
        let (head, tabs) = if small {
            let head = across(all.top(), all.top() + 48.0);
            let tabs = across(head.bottom(), head.bottom() + 33.0).shrink2(vec2(6.0, 0.0));
            (head, tabs.with_max_x(tabs.right() - if more { tabs.width() / 7.0 } else { 0.0 }))
        } else {
            let head = across(all.top(), all.top() + 84.0);
            // In the middle of the window, unless the logo needs that room.
            let logo = head.left() + (head.width() * 0.25).clamp(210.0, 270.0);
            let one = ((head.right() - 11.0 - logo) / if more { 7.0 } else { 6.0 }).min(130.0);
            let wide = one * 6.0;
            let left = (head.center().x - wide / 2.0).min(head.right() - 11.0 - wide - if more { one } else { 0.0 }).max(logo);
            (head, Rect::from_min_size(pos2(left, head.bottom() - 56.0), vec2(wide, 56.0)))
        };
        Self { head, tabs, body: across(tabs.bottom() + BAR, foot.top()), foot, small }
    }
}

impl Scene {
    pub fn new() -> Self {
        Self { picture: None, print: None, size: vec2(16.0, 9.0), clock: 0.0 }
    }

    pub fn set(&mut self, ctx: &Context, picture: ColorImage) {
        self.size = vec2(picture.resolution()[0] as f32, picture.resolution()[1] as f32);
        self.picture = Some(ctx.load_texture("picture", picture, TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))));
    }

    pub fn set_print(&mut self, ctx: &Context, picture: ColorImage) {
        self.print = Some(ctx.load_texture("print", picture, TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))));
    }

    pub fn show(&mut self, ui: &egui::Ui, paints: &Paints, all: Rect, parts: &Parts, moving: bool) {
        let paint = ui.painter();
        if moving {
            self.clock += ui.input(|i| i.stable_dt.min(0.1));
        }
        paint.rect_filled(all, 0, Color32::from_rgb(15, 22, 34));
        self.head(paint, paints, parts);
        paints.grit(paint, parts.body, light(7), 0.0);
        self.foot(paint, paints, parts);
        paint.rect_stroke(all, 0, Stroke::new(1.0, EDGE), StrokeKind::Inside);
    }

    fn head(&self, paint: &Painter, paints: &Paints, parts: &Parts) {
        let at = Rect::from_min_max(parts.head.min, pos2(parts.head.right(), parts.tabs.bottom()));
        paint.rect_filled(at, 0, Color32::from_rgb(20, 36, 58));
        {
            // A lamp behind the logo that wanders a little.
            let paint = &paint.with_clip_rect(at);
            let x = 0.15 + 0.03 * (self.clock * 0.13 * std::f32::consts::TAU).sin();
            paints.glow(paint, Rect::from_center_size(at.min + at.size() * vec2(x, 0.45), at.size() * vec2(0.66, 2.6)), Color32::from_rgb(22, 70, 134), 0.8);
        }
        paints.dots(paint, at, Color32::from_rgba_unmultiplied(8, 10, 16, 120), true);
        paints.grit(paint, at, Color32::from_rgba_unmultiplied(8, 10, 16, 120), self.clock * 1.5);
        let bar = Rect::from_min_max(pos2(at.left(), at.bottom()), pos2(at.right(), at.bottom() + BAR));
        paint.rect_filled(bar, 0, BLUE);
        paint.hline(bar.x_range(), bar.bottom() + 0.8, Stroke::new(1.6, VOID));
    }

    fn foot(&self, paint: &Painter, paints: &Paints, parts: &Parts) {
        let at = parts.foot;
        paint.rect_filled(at, 0, Color32::from_rgb(24, 36, 53));
        paints.dots(paint, at, Color32::from_rgba_unmultiplied(8, 10, 16, 110), true);
        paints.grit(paint, at, Color32::from_rgba_unmultiplied(8, 10, 16, 130), 90.0);
        paint.hline(at.x_range(), at.top(), Stroke::new(2.4, VOID));
        paint.hline(at.x_range(), at.top() + 2.0, Stroke::new(1.6, Color32::from_rgb(66, 92, 122)));
    }

    /// The key art, as much of it as fits, getting dark towards the bottom for the words on it.
    pub fn banner(&self, paint: &Painter, paints: &Paints, rect: Rect, corner: f32, dark_from: f32) {
        let shape = cut(rect, corner);
        if let Some(picture) = &self.picture {
            let ratio = rect.aspect_ratio() / (self.size.x / self.size.y);
            // A little closer up, unless that would cut off an elbow.
            let part = if ratio > 1.0 { vec2(1.0, 1.0 / ratio) } else { vec2(ratio, 1.0) } / if ratio > 0.8 { 1.06 } else { 1.0 };
            let room = (Vec2::splat(1.0) - part) / 2.0;
            let middle = vec2(0.5, 0.5) + (vec2(0.58, 0.40) - vec2(0.5, 0.5)).clamp(-room, room);
            let from = Rect::from_center_size(middle.to_pos2(), part);
            paint.add(fan(&shape, picture.id(), |p| from.min + (p - rect.min) / rect.size() * from.size(), |_| Color32::WHITE));
        } else {
            paint.add(Shape::convex_polygon(shape.clone(), NAVY, Stroke::NONE));
        }
        // Dark enough for the words soon, and only a little darker from there.
        let (a, b, l, r) = (dark_from, rect.bottom(), rect.left(), rect.right());
        let m = a + (b - a) * 0.36;
        let shade = |shape: &[Pos2], from: (f32, f32), to: (f32, f32)| {
            let at = |p: Pos2| dark((from.1 + (to.1 - from.1) * (p.y - from.0) / (to.0 - from.0)) as u8);
            paint.add(fan(shape, egui::TextureId::default(), |_| egui::epaint::WHITE_UV, at));
        };
        shade(&[pos2(l, a), pos2(r, a), pos2(r, m), pos2(l, m)], (a, 0.0), (m, 168.0));
        shade(&[pos2(l, m), pos2(r, m), pos2(r, b - corner), pos2(r - corner, b), pos2(l + corner, b), pos2(l, b - corner)], (m, 168.0), (b, 230.0));
        paints.dots(&paint.with_clip_rect(rect.shrink(2.0)), Rect::from_min_max(pos2(l, a), pos2(r, b)), dark(120), true);
        paint.add(Shape::closed_line(shape, Stroke::new(2.4, VOID)));
    }

    /// The villain on the poster, as much as fits, but always his face.
    pub fn wanted(&self, paint: &Painter, rect: Rect) {
        let Some(print) = &self.print else { return };
        let ratio = rect.aspect_ratio() / print.aspect_ratio();
        let part = if ratio > 1.0 { vec2(1.0, 1.0 / ratio) } else { vec2(ratio, 1.0) };
        let room = (Vec2::splat(1.0) - part) / 2.0;
        let middle = vec2(0.5, 0.5) + (vec2(0.60, 0.40) - vec2(0.5, 0.5)).clamp(-room, room);
        paint.image(print.id(), rect, Rect::from_center_size(middle.to_pos2(), part), Color32::WHITE);
    }

    /// A wide strip of the key art that comes out of the dark at the left, where there are words.
    pub fn strip(&self, paint: &Painter, paints: &Paints, rect: Rect, corner: f32) {
        let shape = cut(rect, corner);
        paint.add(Shape::convex_polygon(shape.clone(), NAVY, Stroke::NONE));
        if let Some(picture) = &self.picture {
            let ratio = rect.aspect_ratio() / (self.size.x / self.size.y);
            let wide = (0.115 * ratio).clamp(0.30, 0.56);
            // Batman looks out from between the words and the button.
            let from = Rect::from_min_size(pos2(0.64 - 0.69 * wide, 0.355 - 0.5 * wide / ratio), vec2(wide, wide / ratio));
            let seen = |p: Pos2| (((p.x - rect.left()) / rect.width() - 0.20) / 0.55).clamp(0.0, 1.0);
            paint.add(fan(&shape, picture.id(), |p| from.min + (p - rect.min) / rect.size() * from.size(), |_| Color32::from_gray(205)));
            // Colors only change between corners, so the way out of the dark takes a few pieces.
            const N: usize = 12;
            for n in 0..N {
                let x = |n: usize| rect.left() + rect.width() * n as f32 / N as f32;
                let (l, r, top, bottom) = (x(n), x(n + 1), rect.top(), rect.bottom());
                let mut piece = if n == 0 { vec![pos2(l + corner, bottom), pos2(l, bottom - corner), pos2(l, top + corner), pos2(l + corner, top)] } else { vec![pos2(l, bottom), pos2(l, top)] };
                piece.extend(if n + 1 == N { vec![pos2(r - corner, top), pos2(r, top + corner), pos2(r, bottom - corner), pos2(r - corner, bottom)] } else { vec![pos2(r, top), pos2(r, bottom)] });
                paint.add(fan(&piece, egui::TextureId::default(), |_| egui::epaint::WHITE_UV, |p| NAVY.gamma_multiply(1.0 - 0.86 * seen(p))));
            }
        }
        paints.dots(&paint.with_clip_rect(rect.shrink(2.0)), rect, dark(110), true);
        paint.add(Shape::closed_line(shape, Stroke::new(1.8, EDGE)));
    }

    /// A dark panel for a page.
    pub fn panel(&self, paint: &Painter, paints: &Paints, rect: Rect) {
        paint.add(paints.plate(&cut(rect.shrink(1.0), 11.0), Color32::from_rgb(18, 27, 41), Stroke::new(1.8, Color32::from_rgb(56, 78, 104))));
    }

    /// A panel with a list at its left and the rest at its right, and a line between them.
    pub fn halves(&self, paint: &Painter, paints: &Paints, room: Rect) -> [Rect; 2] {
        self.panel(paint, paints, room);
        let inside = room.shrink(14.0);
        let names = Rect::from_min_size(inside.min, vec2((inside.width() * 0.26).clamp(150.0, 290.0), inside.height()));
        paint.vline(names.right() + 12.0, inside.y_range(), Stroke::new(1.6, Color32::from_rgb(50, 70, 94)));
        [names, Rect::from_min_max(pos2(names.right() + 25.0, inside.top()), inside.max)]
    }
}
