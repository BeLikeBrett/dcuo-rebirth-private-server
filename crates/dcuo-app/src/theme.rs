//! Colours and text sizes: a night skyline, with one gold action.
use eframe::egui::{pos2, vec2, Color32, Context, CornerRadius, FontId, Painter, Rect, Stroke, TextStyle, ThemePreference};

pub const NIGHT: Color32 = Color32::from_rgb(9, 16, 30);
pub const DEEP: Color32 = Color32::from_rgb(14, 25, 45);
pub const PANEL: Color32 = Color32::from_rgb(22, 37, 63);
pub const RAISED: Color32 = Color32::from_rgb(31, 52, 86);
pub const TEXT: Color32 = Color32::from_rgb(238, 243, 250);
pub const SOFT: Color32 = Color32::from_rgb(190, 203, 222);
pub const MUTED: Color32 = Color32::from_rgb(143, 162, 190);
pub const GOLD: Color32 = Color32::from_rgb(247, 196, 72);
pub const SKY: Color32 = Color32::from_rgb(121, 184, 255);
pub const GREEN: Color32 = Color32::from_rgb(104, 211, 145);
pub const AMBER: Color32 = Color32::from_rgb(255, 167, 97);

pub fn apply(ctx: &Context) {
    ctx.set_theme(ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.5));
        style.spacing.button_padding = [12.0, 7.0].into();
        let v = &mut style.visuals;
        v.override_text_color = Some(TEXT);
        v.panel_fill = DEEP;
        v.extreme_bg_color = PANEL;
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(42, 68, 110);
        v.selection.bg_fill = Color32::from_rgb(45, 91, 150);
        v.selection.stroke = Stroke::new(1.0, SKY);
    });
}

/// Building (width, height) in points, repeated across the window.
const BUILDINGS: [(f32, f32); 13] = [
    (58.0, 120.0), (40.0, 190.0), (66.0, 150.0), (34.0, 250.0), (72.0, 170.0), (46.0, 215.0), (60.0, 135.0),
    (38.0, 285.0), (70.0, 180.0), (44.0, 230.0), (62.0, 145.0), (36.0, 205.0), (54.0, 165.0),
];

/// A quiet city at night along the bottom right, behind the content.
pub fn skyline(paint: &Painter, area: Rect) {
    let mut right = area.right();
    for (i, (width, height)) in BUILDINGS.iter().cycle().enumerate() {
        if right < area.left() {
            break;
        }
        let fade = ((right - area.left()) / area.width()).clamp(0.0, 1.0);
        let body = Rect::from_min_max(pos2(right - width, area.bottom() - height * (0.45 + 0.75 * fade)), pos2(right - 3.0, area.bottom()));
        paint.rect_filled(body, CornerRadius::ZERO, PANEL.gamma_multiply(0.25 + 0.35 * fade));
        let (columns, rows) = (((body.width() - 10.0) / 11.0) as usize, ((body.height() - 14.0) / 15.0) as usize);
        for cell in 0..columns * rows {
            // A fixed scatter: the same few windows are lit every time.
            if (cell * 7 + i * 13) % 17 < 3 {
                let at = body.min + vec2(8.0 + (cell % columns) as f32 * 11.0, 12.0 + (cell / columns) as f32 * 15.0);
                paint.rect_filled(Rect::from_min_size(at, vec2(4.0, 6.0)), CornerRadius::ZERO, GOLD.gamma_multiply(0.32 * fade));
            }
        }
        right -= width;
    }
}
