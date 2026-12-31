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
