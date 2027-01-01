//! One look for buttons and dialogs. Every colour comes from the active theme
//! (the style of the window and the skin), none is written here.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

/// Height of every button, so that a row of them is even.
pub const BUTTON_H: f32 = 28.0;
/// The narrowest a text button gets.
pub const BUTTON_W: f32 = 84.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The answer that goes on: OK, Unlock, Connect.
    Primary,
    /// Everything else: Cancel, Close.
    Secondary,
    /// Closes, quits or deletes.
    Danger,
}

fn radius(ctx: &egui::Context) -> CornerRadius {
    let skin = crate::theme::skin(ctx);
    CornerRadius::same((skin.radius * 0.6).round().clamp(3.0, 10.0) as u8)
}

fn on(fill: Color32) -> Color32 {
    let l = 0.299 * fill.r() as f32 + 0.587 * fill.g() as f32 + 0.114 * fill.b() as f32;
    if l > 150.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// A button of the given kind.
pub fn styled<'a>(
    ui: &egui::Ui,
    text: impl Into<egui::WidgetText>,
    kind: Kind,
) -> egui::Button<'a> {
    let v = ui.visuals();
    let r = radius(ui.ctx());
    let text: egui::WidgetText = text.into();
    let button = |fill: Color32, stroke: Stroke, color: Color32| {
        egui::Button::new(text.clone().color(color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(r)
            .min_size(egui::vec2(BUTTON_W, BUTTON_H))
    };
    match kind {
        Kind::Primary => {
            let c = crate::theme::skin(ui.ctx()).accent;
            button(c, Stroke::NONE, on(c))
        }
        Kind::Danger => {
            let c = v.error_fg_color;
            button(c, Stroke::NONE, on(c))
        }
        Kind::Secondary => button(
            v.widgets.inactive.weak_bg_fill,
            v.widgets.inactive.bg_stroke,
            v.widgets.inactive.fg_stroke.color,
        ),
    }
}

pub fn button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, kind: Kind) -> egui::Response {
    let b = styled(ui, text, kind);
    ui.add(b)
}

pub fn primary(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    button(ui, text, Kind::Primary)
}

pub fn secondary(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    button(ui, text, Kind::Secondary)
}

pub fn danger(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    button(ui, text, Kind::Danger)
}

/// The card around every dialog: window colour, theme line, soft shadow.
pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    let style = ctx.global_style();
    let v = &style.visuals;
    egui::Frame::new()
        .fill(v.window_fill)
        .stroke(v.window_stroke)
        .corner_radius(CornerRadius::same(10))
        .shadow(v.window_shadow)
        .inner_margin(Margin::same(18))
}

/// Where a drawn triangle points.
#[derive(Clone, Copy)]
pub enum Tri {
    Up,
    Down,
    Right,
}

/// A small triangle drawn as a shape (no font glyph: some fonts lack them).
pub fn triangle(ui: &mut egui::Ui, dir: Tri, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    let c = rect.center();
    let h = 4.0;
    let points = match dir {
        Tri::Up => vec![c + egui::vec2(-h, 2.5), c + egui::vec2(h, 2.5), c + egui::vec2(0.0, -3.0)],
        Tri::Down => vec![c + egui::vec2(-h, -2.5), c + egui::vec2(h, -2.5), c + egui::vec2(0.0, 3.0)],
        Tri::Right => vec![c + egui::vec2(-2.5, -h), c + egui::vec2(-2.5, h), c + egui::vec2(3.0, 0.0)],
    };
    ui.painter().add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A clickable line: a drawn triangle and a text.
pub fn triangle_text(ui: &mut egui::Ui, dir: Tri, text: egui::RichText, color: Color32) -> egui::Response {
    let inner = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        triangle(ui, dir, color);
        ui.label(text.color(color));
    });
    ui.interact(
        inner.response.rect,
        inner.response.id.with("click"),
        egui::Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Runs `add` in a child of `ui` that keeps to `rect` (contents are clipped to it).
pub fn in_rect(ui: &mut egui::Ui, rect: egui::Rect, add: impl FnOnce(&mut egui::Ui)) {
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(egui::Layout::top_down(egui::Align::Min));
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(ui);
    });
}

/// The pictures of `icon_button`, drawn as shapes.
#[derive(Clone, Copy)]
pub enum Glyph {
    Pause,
    Play,
    Cross,
    Skip,
}

/// A small square button with a drawn picture (no font glyph needed).
pub fn icon_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 5.0, visuals.bg_fill);
    }
    ui.painter().rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
    let color = if matches!(glyph, Glyph::Cross) && response.hovered() {
        Color32::from_rgb(0xe5, 0x48, 0x4d)
    } else {
        ui.visuals().text_color()
    };
    let c = rect.center();
    let p = ui.painter();
    match glyph {
        Glyph::Pause => {
            for dx in [-3.0, 3.0] {
                p.rect_filled(
                    egui::Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(3.0, 10.0)),
                    1.0,
                    color,
                );
            }
        }
        Glyph::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![c + egui::vec2(-3.5, -5.5), c + egui::vec2(-3.5, 5.5), c + egui::vec2(5.0, 0.0)],
                color,
                Stroke::NONE,
            ));
        }
        Glyph::Cross => {
            let s = Stroke::new(1.8, color);
            p.line_segment([c + egui::vec2(-4.0, -4.0), c + egui::vec2(4.0, 4.0)], s);
            p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], s);
        }
        Glyph::Skip => {
            p.add(egui::Shape::convex_polygon(
                vec![c + egui::vec2(-5.0, -5.0), c + egui::vec2(-5.0, 5.0), c + egui::vec2(3.0, 0.0)],
                color,
                Stroke::NONE,
            ));
            p.rect_filled(
                egui::Rect::from_center_size(c + egui::vec2(5.0, 0.0), egui::vec2(2.0, 10.0)),
                1.0,
                color,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// An on/off switch with a text after it.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, text: &str) -> egui::Response {
    let inner = ui.horizontal(|ui| {
        let (track, response) = ui.allocate_exact_size(egui::vec2(32.0, 17.0), egui::Sense::click());
        let fill = if *on {
            crate::menu::accent()
        } else {
            ui.visuals().widgets.inactive.bg_fill
        };
        ui.painter().rect_filled(track, 8.5, fill);
        let x = if *on { track.right() - 8.5 } else { track.left() + 8.5 };
        ui.painter().circle_filled(egui::pos2(x, track.center().y), 6.5, Color32::WHITE);
        ui.label(text);
        response
    });
    let mut response = ui.interact(
        inner.response.rect,
        inner.response.id.with("switch"),
        egui::Sense::click(),
    );
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small button with a drawn picture before its text.
pub fn icon_text_button(ui: &mut egui::Ui, glyph: Glyph, text: &str, danger: bool) -> egui::Response {
    let width = 34.0 + 7.0 * text.chars().count() as f32;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    let red = Color32::from_rgb(0xe5, 0x48, 0x4d);
    let stroke = if danger { red.gamma_multiply(0.6) } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
    let fill = if response.hovered() { visuals.bg_fill } else if danger { red.gamma_multiply(0.10) } else { Color32::TRANSPARENT };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let color = if danger { red } else { ui.visuals().text_color() };
    let c = egui::pos2(rect.left() + 13.0, rect.center().y);
    let p = ui.painter();
    match glyph {
        Glyph::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![c + egui::vec2(-3.0, -5.0), c + egui::vec2(-3.0, 5.0), c + egui::vec2(5.0, 0.0)],
                color,
                Stroke::NONE,
            ));
        }
        Glyph::Cross => {
            let s = Stroke::new(1.8, color);
            p.line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], s);
            p.line_segment([c + egui::vec2(-3.5, 3.5), c + egui::vec2(3.5, -3.5)], s);
        }
        Glyph::Pause => {
            for dx in [-2.5, 2.5] {
                p.rect_filled(egui::Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(3.0, 10.0)), 1.0, color);
            }
        }
        Glyph::Skip => {}
    }
    p.text(
        egui::pos2(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
