//! Controls of the settings window, drawn like the mockup: switches,
//! segmented groups, value boxes, and the card/row layout.

use eframe::egui::{self, Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, vec2};

use crate::menu::ACCENT;

/// Text on top of the accent colour.
const ON_ACCENT: Color32 = Color32::from_rgb(0x0f, 0x17, 0x2a);

/// The darker field colour (inputs, switch tracks, the segmented rail).
/// Text boxes: clearly apart from the card they sit on.
pub fn field_bg(ui: &Ui) -> Color32 {
    let v = ui.visuals();
    let towards = if v.dark_mode {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    v.faint_bg_color.lerp_to_gamma(towards, 0.45)
}

/// A border you can see on every theme (a share of the text colour).
pub fn field_stroke(ui: &Ui) -> Color32 {
    let v = ui.visuals();
    v.faint_bg_color.lerp_to_gamma(v.text_color(), 0.42)
}

/// A pill switch (36 x 20) followed by its text; the whole row is the target.
pub fn switch(ui: &mut Ui, value: &mut bool, text: impl Into<String>) -> Response {
    let text: String = text.into();
    let galley = (!text.is_empty()).then(|| {
        ui.painter().layout_no_wrap(
            text,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        )
    });
    let gap = if galley.is_some() { 10.0 } else { 0.0 };
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x);
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(36.0 + gap + text_w, 24.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    let t = ui.ctx().animate_bool_responsive(response.id, *value);
    let track = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 10.0),
        vec2(36.0, 20.0),
    );
    let (fill, line) = if *value {
        (ACCENT, ACCENT)
    } else {
        (field_bg(ui), field_stroke(ui))
    };
    let fade = if enabled { 1.0 } else { 0.5 };
    let p = ui.painter();
    p.rect(
        track,
        CornerRadius::same(10),
        fill.gamma_multiply(fade),
        Stroke::new(1.0, line.gamma_multiply(fade)),
        egui::StrokeKind::Inside,
    );
    let knob = if *value {
        ON_ACCENT
    } else {
        ui.visuals().weak_text_color()
    };
    let x = track.left() + 9.0 + 16.0 * t;
    p.circle_filled(
        egui::pos2(x, track.center().y),
        7.0,
        knob.gamma_multiply(fade),
    );
    if response.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if let Some(g) = galley {
        let color = if enabled {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        ui.painter().galley(
            egui::pos2(track.right() + gap, rect.center().y - g.size().y / 2.0),
            g,
            color,
        );
    }
    response
}

/// The rail around a group of `seg` buttons.
pub fn seg_group<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (bg, line) = (field_bg(ui), field_stroke(ui));
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(6)
        .inner_margin(2)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            ui.horizontal(add).inner
        })
        .inner
}

/// One button of a segmented group: accent fill when it is the chosen value.
pub fn seg<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    value: T,
    text: impl Into<String>,
) -> Response {
    let text: String = text.into();
    let on = *current == value;
    let font = egui::FontId::proportional(12.5);
    let color = if on {
        ON_ACCENT
    } else {
        ui.visuals().weak_text_color()
    };
    let galley = ui.painter().layout_no_wrap(text, font, color);
    let (rect, mut response) =
        ui.allocate_exact_size(galley.size() + vec2(20.0, 8.0), Sense::click());
    if response.clicked() && !on {
        *current = value;
        response.mark_changed();
    }
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 4.0, ACCENT);
    } else if response.hovered() {
        p.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if on {
        ON_ACCENT
    } else if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    p.galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// A label of the fixed width of the mockup (190 px), then the control.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(190.0, 24.0), Sense::hover());
        let galley = ui.painter().layout(
            label.to_string(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            190.0,
        );
        ui.painter().galley(
            egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            ui.visuals().text_color(),
        );
        add(ui)
    })
    .inner
}

/// A primary (accent) button.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).strong().color(ON_ACCENT))
            .fill(ACCENT)
            .stroke(Stroke::new(1.0, ACCENT))
            .corner_radius(6)
            .min_size(vec2(0.0, 28.0)),
    )
}

/// Looks of the controls inside the window: dark fields, thin accent sliders.
pub fn style_window(ui: &mut Ui) {
    let (bg, line) = (field_bg(ui), field_stroke(ui));
    // Rails, scroll bar handles and check boxes: a mid tone, not the card's own.
    let rail = ui
        .visuals()
        .faint_bg_color
        .lerp_to_gamma(ui.visuals().text_color(), 0.28);
    let s = ui.style_mut();
    s.spacing.slider_rail_height = 6.0;
    s.spacing.slider_width = 220.0;
    s.spacing.button_padding = vec2(12.0, 5.0);
    s.spacing.interact_size.y = 26.0;
    s.visuals.slider_trailing_fill = true;
    s.visuals.handle_shape = egui::style::HandleShape::Circle;
    s.visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    s.visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    s.visuals.widgets.active.corner_radius = CornerRadius::same(6);
    s.visuals.widgets.open.corner_radius = CornerRadius::same(6);
    s.visuals.selection.bg_fill = ACCENT;
    s.visuals.extreme_bg_color = bg;
    s.visuals.widgets.inactive.bg_fill = rail;
    s.visuals.widgets.hovered.bg_fill = rail.lerp_to_gamma(ACCENT, 0.5);
    s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, line);
    s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line);
    s.visuals.widgets.inactive.fg_stroke = Stroke::new(1.5, s.visuals.text_color());
    s.spacing.scroll.foreground_color = true;
    s.spacing.scroll.bar_width = 12.0;
    s.spacing.scroll.dormant_background_opacity = 1.0;
    s.spacing.scroll.active_background_opacity = 1.0;
    s.spacing.scroll.interact_background_opacity = 1.0;
    s.spacing.scroll.dormant_handle_opacity = 1.0;
    s.spacing.scroll.active_handle_opacity = 1.0;
    s.spacing.scroll.interact_handle_opacity = 1.0;
}

/// Muted 12 px text under a control.
pub fn helper(ui: &mut Ui, text: impl Into<String>) {
    ui.add(
        egui::Label::new(
            RichText::new(text.into())
                .size(12.0)
                .color(ui.visuals().weak_text_color()),
        )
        .wrap(),
    );
}

/// A label, a read-only monospace field that fills the row, and a copy button.
pub fn path_field(ui: &mut Ui, label: &str, value: &str, button: &str) {
    row(ui, label, |ui| {
        let mut text = value.to_string();
        let w = (ui.available_width() - 96.0).max(120.0);
        ui.add(
            egui::TextEdit::singleline(&mut text)
                .font(egui::TextStyle::Monospace)
                .desired_width(w)
                .margin(egui::Margin::symmetric(10, 6)),
        );
        ui.add_space(8.0);
        if ui.button(button).clicked() {
            ui.ctx().copy_text(value.to_string());
        }
    });
}

/// Starts a card the way `options_card` does, for pages that are too long to
/// wrap in a closure: draw into `card.content_ui`, then call `card_end`.
pub fn card_begin(ui: &mut Ui, title: &str) -> egui::frame::Prepared {
    let v = ui.visuals().clone();
    let mut card = egui::Frame::new()
        .fill(v.faint_bg_color)
        .stroke(Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(20, 16))
        .begin(ui);
    let inner = &mut card.content_ui;
    inner.set_width(inner.available_width());
    inner.spacing_mut().item_spacing.y = 10.0;
    inner.horizontal(|ui| {
        let (bar, _) = ui.allocate_exact_size(vec2(3.0, 14.0), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
        ui.label(
            RichText::new(crate::lang::tr(title))
                .size(13.0)
                .strong()
                .color(ui.visuals().strong_text_color()),
        );
    });
    card
}

pub fn card_end(card: egui::frame::Prepared, ui: &mut Ui) {
    card.end(ui);
    ui.add_space(16.0);
}

/// A slider whose rail fills the row, with the value box at its end.
pub fn slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 84.0).clamp(120.0, 520.0);
        ui.add(slider)
    })
    .inner
}
