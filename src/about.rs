//! The About window: logo, name and version in the middle, the text under
//! them, a language switch (Oʻz / En / Ру) and the links.

use eframe::egui::{self, Color32, RichText, Sense, Stroke, vec2};

use crate::app::App;

const SIZE: egui::Vec2 = egui::Vec2::new(520.0, 560.0);
const GITHUB: &str = "https://github.com/Abdukosim/xTemir";

/// The logo as a texture, made once.
pub(crate) fn logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("about logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let image = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    let texture = ctx.load_texture("about logo", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

impl App {
    /// Draws the About window. Returns false when it should close.
    pub fn about_ui(&mut self, ui: &mut egui::Ui) -> bool {
        use crate::lang::tr;
        let mut keep = true;
        let skin = crate::theme::skin(ui.ctx());
        let (accent, line) = (skin.accent, skin.line);
        let weak = ui.visuals().weak_text_color();
        let strong = ui.visuals().strong_text_color();
        let license_id = egui::Id::unique("about license");
        let mut license: bool = ui.data(|d| d.get_temp(license_id)).unwrap_or(false);

        let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
        let inner = rect.shrink2(vec2(60.0, 0.0));

        // Language switch, top right.
        let switch = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 20.0 - 134.0, rect.top() + 18.0),
            vec2(134.0, 28.0),
        );
        let mut sw = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(switch)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        sw.painter().rect(
            switch,
            14.0,
            Color32::TRANSPARENT,
            Stroke::new(1.0, line),
            egui::StrokeKind::Inside,
        );
        sw.spacing_mut().item_spacing.x = 2.0;
        sw.add_space(4.0);
        let mut chosen = None;
        for (code, label) in [("uz", "Oʻz"), ("en", "En"), ("ru", "Ру")] {
            let on = self.settings.language == code;
            let text = RichText::new(label).size(12.5).strong().color(if on {
                crate::theme::on(accent)
            } else {
                weak
            });
            let button = egui::Button::new(text)
                .fill(if on { accent } else { Color32::TRANSPARENT })
                .stroke(Stroke::NONE)
                .corner_radius(10.0)
                .min_size(vec2(40.0, 22.0));
            if sw.add(button).clicked() && !on {
                chosen = Some(code);
            }
        }
        if let Some(code) = chosen {
            let _ = crate::lang::select(code, &crate::lang::dir_of(&self.path));
            self.settings.language = code.into();
            self.save_settings();
        }

        let mut c = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        c.add_space(40.0);
        if let Some(texture) = logo(ui.ctx()) {
            c.add(egui::Image::new(&texture).fit_to_exact_size(vec2(120.0, 120.0)));
        }
        c.add_space(14.0);
        let mut name = egui::text::LayoutJob::default();
        let font = egui::FontId::proportional(38.0);
        name.append("x", 0.0, egui::TextFormat::simple(font.clone(), accent));
        name.append("Temir", 0.0, egui::TextFormat::simple(font, strong));
        c.label(name);
        c.label(
            RichText::new(crate::lang::tr("SESSIONS & TERMINAL"))
                .size(11.0)
                .color(weak),
        );
        c.add_space(8.0);
        c.label(
            RichText::new(format!("{} {}", tr("Version"), env!("CARGO_PKG_VERSION")))
                .size(13.0)
                .color(accent),
        );
        c.add_space(16.0);
        let (sep, _) = c.allocate_exact_size(vec2(160.0, 1.0), Sense::hover());
        c.painter().rect_filled(sep, 0.0, line);
        c.add_space(18.0);
        if license {
            c.label(
                RichText::new("PolyForm Noncommercial 1.0.0")
                    .size(20.0)
                    .strong()
                    .color(strong),
            );
            c.add_space(8.0);
            c.add(
                egui::Label::new(
                    RichText::new(tr(
                        "xTemir is free for noncommercial use. The full text is in the \
                         LICENSE file next to the program.",
                    ))
                    .size(14.0)
                    .color(weak),
                )
                .wrap(),
            );
            c.add_space(8.0);
            c.add(
                egui::Label::new(
                    RichText::new(tr(
                        "Written by Claude (Anthropic) for a user who wanted tabs in PuTTY.",
                    ))
                    .size(13.0)
                    .color(weak),
                )
                .wrap(),
            );
        } else {
            c.add(
                egui::Label::new(
                    RichText::new(tr("Terminal and sessions in one place"))
                        .size(20.0)
                        .strong()
                        .color(strong),
                )
                .wrap(),
            );
            c.add_space(8.0);
            c.add(
                egui::Label::new(
                    RichText::new(tr(
                        "Inspired by Terminator, built to add the missing Sessions panel \
                         for managing SSH, SFTP connections in one calm, tabbed workspace.",
                    ))
                    .size(14.0)
                    .color(weak),
                )
                .wrap(),
            );
            c.add_space(14.0);
            for text in [
                "x stands for desktop. Temir means steel.",
                "No telemetry. Passwords stay strictly in your KeePass database.",
            ] {
                c.add(egui::Label::new(RichText::new(tr(text)).size(13.5)).wrap());
                c.add_space(2.0);
            }
        }

        // Buttons along the bottom edge, centred.
        let bar = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.bottom() - 40.0),
            vec2(inner.width(), 34.0),
        );
        let mut b = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar)
                .layout(egui::Layout::left_to_right(egui::Align::Center).with_main_justify(false)),
        );
        b.spacing_mut().item_spacing.x = 12.0;
        b.add_space((inner.width() - (110.0 + 120.0 + 100.0 + 24.0)) / 2.0);
        let h = 34.0;
        if b.add(
            egui::Button::new("GitHub")
                .corner_radius(8.0)
                .min_size(vec2(110.0, h)),
        )
        .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(GITHUB));
        }
        if b.add(
            egui::Button::new(tr("License"))
                .corner_radius(8.0)
                .selected(license)
                .min_size(vec2(120.0, h)),
        )
        .clicked()
        {
            license = !license;
        }
        let close = egui::Button::new(
            RichText::new(tr("Close"))
                .strong()
                .color(crate::theme::on(accent)),
        )
        .fill(accent)
        .corner_radius(8.0)
        .min_size(vec2(100.0, h));
        if b.add(close).clicked() {
            keep = false;
        }
        ui.data_mut(|d| d.insert_temp(license_id, license));
        keep
    }
}
