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

use crate::theme::on;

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
        Tri::Up => vec![
            c + egui::vec2(-h, 2.5),
            c + egui::vec2(h, 2.5),
            c + egui::vec2(0.0, -3.0),
        ],
        Tri::Down => vec![
            c + egui::vec2(-h, -2.5),
            c + egui::vec2(h, -2.5),
            c + egui::vec2(0.0, 3.0),
        ],
        Tri::Right => vec![
            c + egui::vec2(-2.5, -h),
            c + egui::vec2(-2.5, h),
            c + egui::vec2(3.0, 0.0),
        ],
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A clickable line: a drawn triangle and a text.
pub fn triangle_text(
    ui: &mut egui::Ui,
    dir: Tri,
    text: egui::RichText,
    color: Color32,
) -> egui::Response {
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
    /// Down to the edge: hides a panel.
    Hide,
    Skip,
}

/// A small square button with a drawn picture (no font glyph needed).
pub fn icon_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 5.0, visuals.bg_fill);
    }
    // Hiding a panel stops nothing, so it does not look like the stop button.
    if !matches!(glyph, Glyph::Hide) {
        ui.painter().rect_stroke(
            rect,
            5.0,
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            egui::StrokeKind::Inside,
        );
    }
    let color = if matches!(glyph, Glyph::Cross) && response.hovered() {
        crate::theme::error()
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
                vec![
                    c + egui::vec2(-3.5, -5.5),
                    c + egui::vec2(-3.5, 5.5),
                    c + egui::vec2(5.0, 0.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Glyph::Cross => {
            let s = Stroke::new(1.8, color);
            p.line_segment([c + egui::vec2(-4.0, -4.0), c + egui::vec2(4.0, 4.0)], s);
            p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], s);
        }
        Glyph::Hide => {
            let s = Stroke::new(1.5, color);
            p.add(egui::Shape::line(
                vec![
                    c + egui::vec2(-4.0, -3.5),
                    c + egui::vec2(0.0, 0.5),
                    c + egui::vec2(4.0, -3.5),
                ],
                s,
            ));
            p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, 4.0)], s);
        }
        Glyph::Skip => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-5.0, -5.0),
                    c + egui::vec2(-5.0, 5.0),
                    c + egui::vec2(3.0, 0.0),
                ],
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
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
}

/// An on/off switch with a text after it.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, text: &str) -> egui::Response {
    let inner = ui.horizontal(|ui| {
        let size = crate::options::widgets::SWITCH;
        let (track, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        crate::options::widgets::paint_switch(ui, track, t, *on, ui.is_enabled());
        ui.label(crate::lang::msg(text));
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
pub fn icon_text_button(
    ui: &mut egui::Ui,
    glyph: Glyph,
    text: &str,
    danger: bool,
) -> egui::Response {
    let width = 34.0 + 7.0 * text.chars().count() as f32;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    let red = crate::theme::error();
    let stroke = if danger {
        red.gamma_multiply(0.6)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };
    let fill = if response.hovered() {
        visuals.bg_fill
    } else if danger {
        red.gamma_multiply(0.10)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        5.0,
        fill,
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let color = if danger {
        red
    } else {
        ui.visuals().text_color()
    };
    let c = egui::pos2(rect.left() + 13.0, rect.center().y);
    let p = ui.painter();
    match glyph {
        Glyph::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-3.0, -5.0),
                    c + egui::vec2(-3.0, 5.0),
                    c + egui::vec2(5.0, 0.0),
                ],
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
                p.rect_filled(
                    egui::Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(3.0, 10.0)),
                    1.0,
                    color,
                );
            }
        }
        Glyph::Skip | Glyph::Hide => {}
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

/// The pictures of tool bars: thin lines of one weight in a 16 px box. They
/// are drawn as shapes, so they look the same with every font and system.
#[derive(Clone, Copy, PartialEq)]
pub enum Pic {
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    Star,
    Disk,
    Upload,
    Download,
    Eye,
    Sliders,
    Queue,
    Chevron,
    Play,
    Gear,
    Log,
    Pencil,
    Copy,
    Trash,
    Search,
    Plus,
    Dots,
    Folder,
    FolderPlus,
    Filter,
    Tag,
    Clock,
    Terminal,
    Screen,
}

/// Height of the tool bar groups and of the fields next to them.
pub const BAR_H: f32 = 28.0;

pub fn pic(p: &egui::Painter, c: egui::Pos2, pic: Pic, color: Color32) {
    pic_sized(p, c, pic, color, 1.0);
}

/// The same at another size: 1.0 is the 16 px box.
pub fn pic_sized(p: &egui::Painter, c: egui::Pos2, pic: Pic, color: Color32, k: f32) {
    let st = Stroke::new(if k < 1.0 { 1.3 } else { 1.5 }, color);
    let line = |points: &[(f32, f32)]| {
        let points = points
            .iter()
            .map(|&(x, y)| c + k * egui::vec2(x, y))
            .collect();
        p.add(egui::Shape::line(points, st));
    };
    match pic {
        Pic::Back => {
            line(&[(6.0, 0.0), (-5.5, 0.0)]);
            line(&[(-1.0, -5.0), (-6.0, 0.0), (-1.0, 5.0)]);
        }
        Pic::Forward => {
            line(&[(-6.0, 0.0), (5.5, 0.0)]);
            line(&[(1.0, -5.0), (6.0, 0.0), (1.0, 5.0)]);
        }
        Pic::Up => {
            line(&[(0.0, 6.0), (0.0, -5.5)]);
            line(&[(-5.0, -1.0), (0.0, -6.0), (5.0, -1.0)]);
        }
        Pic::Home => {
            line(&[(-7.0, 0.0), (0.0, -6.5), (7.0, 0.0)]);
            line(&[(-5.0, -1.5), (-5.0, 6.0), (5.0, 6.0), (5.0, -1.5)]);
            line(&[(-1.7, 6.0), (-1.7, 1.8), (1.7, 1.8), (1.7, 6.0)]);
        }
        Pic::Refresh => {
            // Most of a circle, with an arrow head at its open end.
            let arc: Vec<(f32, f32)> = (0..=20)
                .map(|i| {
                    let a = (i as f32 * 14.5 + 20.0).to_radians();
                    (5.8 * a.cos(), 5.8 * a.sin())
                })
                .collect();
            line(&arc);
            line(&[(5.2, -6.6), (5.2, -2.6), (1.2, -2.6)]);
        }
        Pic::Star => {
            let points = (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { 7.0 } else { 3.1 };
                    let a = (i as f32 * 36.0 - 90.0).to_radians();
                    c + k * egui::vec2(r * a.cos(), r * a.sin() + 0.5)
                })
                .collect();
            p.add(egui::Shape::closed_line(points, st));
        }
        Pic::Disk => {
            let body = egui::Rect::from_center_size(c, k * egui::vec2(14.0, 10.0));
            p.rect_stroke(body, 2.0, st, egui::StrokeKind::Middle);
            line(&[(-7.0, 1.0), (7.0, 1.0)]);
            p.circle_filled(c + k * egui::vec2(4.2, 3.0), 0.9 * k, color);
        }
        Pic::Upload | Pic::Download => {
            line(&[(-6.0, 2.5), (-6.0, 6.0), (6.0, 6.0), (6.0, 2.5)]);
            line(&[(0.0, -6.0), (0.0, 2.5)]);
            if matches!(pic, Pic::Upload) {
                line(&[(-3.8, -2.7), (0.0, -6.5), (3.8, -2.7)]);
            } else {
                line(&[(-3.8, -0.8), (0.0, 3.0), (3.8, -0.8)]);
            }
        }
        Pic::Eye => {
            let lid = |down: f32| -> Vec<(f32, f32)> {
                (-7..=7)
                    .map(|x| {
                        let x = x as f32;
                        (x, down * 4.6 * (x / 14.0 * std::f32::consts::PI).cos())
                    })
                    .collect()
            };
            line(&lid(-1.0));
            line(&lid(1.0));
            p.circle_stroke(c, 1.9 * k, st);
        }
        Pic::Sliders => {
            for (y, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
                line(&[(-7.0, y), (knob - 2.2, y)]);
                line(&[(knob + 2.2, y), (7.0, y)]);
                p.circle_stroke(c + k * egui::vec2(knob, y), 2.2 * k, st);
            }
        }
        Pic::Queue => {
            line(&[(-3.5, 6.0), (-3.5, -5.5)]);
            line(&[(-6.5, -2.8), (-3.5, -6.0), (-0.5, -2.8)]);
            line(&[(3.5, -6.0), (3.5, 5.5)]);
            line(&[(0.5, 2.8), (3.5, 6.0), (6.5, 2.8)]);
        }
        Pic::Play => {
            let corners = [(-4.5, -6.0), (6.0, 0.0), (-4.5, 6.0)];
            let points = corners.map(|(x, y)| c + k * egui::vec2(x, y)).to_vec();
            p.add(egui::Shape::closed_line(points, st));
        }
        Pic::Gear => {
            // Eight teeth: four corners each, half a step apart.
            let points = (0..32)
                .map(|i| {
                    let r = if matches!(i % 4, 0 | 1) { 6.9 } else { 5.0 };
                    let step = [-7.0, 7.0, 13.0, 32.0][i % 4];
                    let a = ((i / 4) as f32 * 45.0 + step).to_radians();
                    c + k * egui::vec2(r * a.cos(), r * a.sin())
                })
                .collect();
            p.add(egui::Shape::closed_line(points, st));
            p.circle_stroke(c, 2.1 * k, st);
        }
        Pic::Log => {
            let page = egui::Rect::from_center_size(c, k * egui::vec2(11.0, 13.0));
            p.rect_stroke(page, 2.0, st, egui::StrokeKind::Middle);
            line(&[(-2.8, -3.0), (2.8, -3.0)]);
            line(&[(-2.8, 0.0), (2.8, 0.0)]);
            line(&[(-2.8, 3.0), (1.0, 3.0)]);
        }
        Pic::Chevron => line(&[(-3.5, -1.7), (0.0, 1.8), (3.5, -1.7)]),
        Pic::Pencil => {
            line(&[
                (-6.0, 6.0),
                (-5.0, 2.0),
                (3.0, -6.0),
                (6.0, -3.0),
                (-2.0, 5.0),
                (-6.0, 6.0),
            ]);
            line(&[(1.0, -4.0), (4.0, -1.0)]);
        }
        Pic::Copy => {
            let sheet = egui::Rect::from_min_max(
                c + k * egui::vec2(-2.5, -2.5),
                c + k * egui::vec2(6.0, 6.0),
            );
            p.rect_stroke(sheet, 1.5, st, egui::StrokeKind::Middle);
            line(&[
                (-4.5, 3.0),
                (-6.0, 3.0),
                (-6.0, -6.0),
                (3.0, -6.0),
                (3.0, -4.5),
            ]);
        }
        Pic::Trash => {
            line(&[(-6.0, -4.0), (6.0, -4.0)]);
            line(&[(-2.0, -4.0), (-2.0, -6.5), (2.0, -6.5), (2.0, -4.0)]);
            line(&[(-4.5, -4.0), (-4.0, 6.5), (4.0, 6.5), (4.5, -4.0)]);
            line(&[(-1.5, -1.0), (-1.5, 3.5)]);
            line(&[(1.5, -1.0), (1.5, 3.5)]);
        }
        Pic::Search => {
            p.circle_stroke(c + k * egui::vec2(-1.2, -1.2), 4.3 * k, st);
            line(&[(2.0, 2.0), (6.0, 6.0)]);
        }
        Pic::Plus => {
            line(&[(-5.0, 0.0), (5.0, 0.0)]);
            line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
        Pic::Folder | Pic::FolderPlus => {
            line(&[
                (-6.5, 5.5),
                (-6.5, -5.0),
                (-2.0, -5.0),
                (-0.3, -3.0),
                (6.5, -3.0),
                (6.5, 5.5),
                (-6.5, 5.5),
            ]);
            if pic == Pic::FolderPlus {
                line(&[(-2.5, 1.2), (2.5, 1.2)]);
                line(&[(0.0, -1.3), (0.0, 3.7)]);
            }
        }
        Pic::Filter => {
            line(&[(-6.0, -4.0), (6.0, -4.0)]);
            line(&[(-3.7, 0.0), (3.7, 0.0)]);
            line(&[(-1.5, 4.0), (1.5, 4.0)]);
        }
        Pic::Tag => {
            line(&[
                (-6.0, -6.0),
                (0.0, -6.0),
                (6.5, 0.5),
                (0.5, 6.5),
                (-6.0, 0.0),
                (-6.0, -6.0),
            ]);
            p.circle_filled(c + k * egui::vec2(-3.0, -3.0), 1.2 * k, color);
        }
        Pic::Clock => {
            p.circle_stroke(c, 6.2 * k, st);
            line(&[(0.0, -3.5), (0.0, 0.3), (2.6, 1.8)]);
        }
        Pic::Terminal => {
            line(&[(-5.5, -4.5), (-1.0, 0.0), (-5.5, 4.5)]);
            line(&[(0.5, 5.0), (6.0, 5.0)]);
        }
        Pic::Screen => {
            let screen = egui::Rect::from_min_max(
                c + k * egui::vec2(-6.5, -5.5),
                c + k * egui::vec2(6.5, 3.0),
            );
            p.rect_stroke(screen, 1.5, st, egui::StrokeKind::Middle);
            line(&[(0.0, 3.0), (0.0, 6.0)]);
            line(&[(-3.0, 6.0), (3.0, 6.0)]);
        }
        Pic::Dots => {
            for y in [-4.5, 0.0, 4.5] {
                p.circle_filled(c + k * egui::vec2(0.0, y), 1.5 * k, color);
            }
        }
    }
}

/// Width of a [`pic_button`] with this text.
pub fn pic_button_width(ui: &egui::Ui, text: &str) -> f32 {
    if text.is_empty() {
        return BUTTON_H;
    }
    let font = egui::FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
    galley.size().x + 41.0
}

/// A framed button with a drawn picture before its text (or only the picture).
/// A `Danger` one has a red picture, not a red face.
pub fn pic_button(ui: &mut egui::Ui, picture: Pic, text: &str, kind: Kind) -> egui::Response {
    let size = egui::vec2(pic_button_width(ui, text), BUTTON_H);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let look = ui.style().interact(&response);
    let r = radius(ui.ctx());
    let (fill, stroke, color) = if kind == Kind::Primary {
        let c = crate::theme::skin(ui.ctx()).accent;
        let fill = if response.hovered() {
            c.gamma_multiply(0.88)
        } else {
            c
        };
        (fill, Stroke::NONE, on(c))
    } else {
        (look.weak_bg_fill, look.bg_stroke, look.fg_stroke.color)
    };
    let ink = if kind == Kind::Danger {
        crate::theme::error()
    } else {
        color
    };
    let p = ui.painter();
    p.rect(rect, r, fill, stroke, egui::StrokeKind::Inside);
    let y = rect.center().y;
    if text.is_empty() {
        pic_sized(p, rect.center(), picture, ink, 0.9);
    } else {
        let at = egui::pos2(rect.left() + 17.0, y);
        if kind == Kind::Primary && matches!(picture, Pic::Play) {
            // Solid on the accent colour: an outline is too thin there.
            let corners = [(-3.5, -5.0), (5.0, 0.0), (-3.5, 5.0)];
            let points = corners.map(|(x, y)| at + egui::vec2(x, y)).to_vec();
            p.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
        } else {
            pic_sized(p, at, picture, ink, 0.85);
        }
        p.text(
            egui::pos2(rect.left() + 30.0, y),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(13.0),
            color,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A button of a [`bar_group`].
pub struct BarButton<'a> {
    pub pic: Pic,
    /// Empty: only the picture.
    pub text: &'a str,
    pub enabled: bool,
    /// Pressed in: an open menu, a panel that is shown.
    pub on: bool,
    /// The picture has the accent colour.
    pub accent: bool,
    /// It opens a menu: a small arrow at the end.
    pub menu: bool,
}

impl<'a> BarButton<'a> {
    pub fn new(pic: Pic, text: &'a str) -> Self {
        Self {
            pic,
            text,
            enabled: true,
            on: false,
            accent: false,
            menu: false,
        }
    }

    fn galley(&self, ui: &egui::Ui) -> std::sync::Arc<egui::Galley> {
        let font = egui::FontId::proportional(13.0);
        ui.painter()
            .layout_no_wrap(self.text.to_string(), font, Color32::PLACEHOLDER)
    }

    pub fn width(&self, ui: &egui::Ui) -> f32 {
        let text = if self.text.is_empty() {
            0.0
        } else {
            self.galley(ui).size().x + 11.0
        };
        30.0 + text + if self.menu { 14.0 } else { 0.0 }
    }

    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let size = egui::vec2(self.width(ui), BAR_H);
        let sense = if self.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        let v = ui.visuals();
        let accent = crate::menu::accent();
        let hot = self.enabled && (response.hovered() || response.has_focus());
        let fill = if self.on {
            accent.gamma_multiply(0.22)
        } else if hot {
            v.widgets.hovered.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        let color = if !self.enabled {
            v.weak_text_color().gamma_multiply(0.55)
        } else if hot || self.on {
            v.strong_text_color()
        } else {
            v.text_color()
        };
        let ink = if self.enabled && (self.accent || self.on) {
            accent
        } else {
            color
        };
        let p = ui.painter();
        p.rect_filled(rect.shrink(2.5), 4.0, fill);
        let y = rect.center().y;
        pic(p, egui::pos2(rect.left() + 15.0, y), self.pic, ink);
        if !self.text.is_empty() {
            let galley = self.galley(ui);
            let at = egui::pos2(rect.left() + 30.0, y - galley.size().y / 2.0);
            p.galley(at, galley, color);
        }
        if self.menu {
            pic(p, egui::pos2(rect.right() - 13.0, y), Pic::Chevron, color);
        }
        if self.enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

/// Buttons that belong together, in one rounded frame.
pub fn bar_group<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let back = ui.painter().add(egui::Shape::Noop);
    let inner = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        add(ui)
    });
    field_frame(ui, back, inner.response.rect, false);
    inner.inner
}

/// A thin line between two buttons of a group.
pub fn bar_line(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, BAR_H), egui::Sense::hover());
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().vline(
        rect.center().x,
        rect.shrink2(egui::vec2(0.0, 7.0)).y_range(),
        stroke,
    );
}

/// The frame that groups, path fields and search fields share, drawn in the
/// place that was kept for it.
pub fn field_frame(ui: &egui::Ui, place: egui::layers::ShapeIdx, rect: egui::Rect, active: bool) {
    let v = ui.visuals();
    let stroke = if active {
        Stroke::new(1.0, crate::menu::accent())
    } else {
        Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
    };
    let shape = egui::epaint::RectShape::new(
        rect,
        6.0,
        v.extreme_bg_color,
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().set(place, shape);
}
