//! The one icon picker of groups and hosts: categories, a search field, the
//! colour and the user's own pictures.

use std::path::Path;

use eframe::egui::{self, Rect, Sense, Stroke, vec2};

use crate::icons::{self, Glyph, Look};
use crate::kindicon::{KINDS, TABLER};
use crate::lang::tr;

const BASIC: &str = "Basic";
const EMOJI: &str = "Emoji";
const MINE: &str = "My icons";
const CELL: egui::Vec2 = vec2(30.0, 28.0);

#[derive(Clone, Default)]
struct State {
    search: String,
    /// Empty = every category.
    category: String,
}

/// One choice of the grid.
struct Item {
    glyph: Glyph,
    /// Shown on hover and searched.
    name: String,
}

fn sections(dir: &Path) -> Vec<(&'static str, Vec<Item>)> {
    let mut out = vec![(
        BASIC,
        KINDS
            .iter()
            .map(|(kind, label)| Item {
                glyph: Glyph::Kind((*kind).to_string()),
                name: tr(label),
            })
            .collect(),
    )];
    for (category, list) in crate::tabler::ICONS {
        let items = list
            .iter()
            .map(|(name, _)| Item {
                glyph: Glyph::Kind(format!("{TABLER}{name}")),
                name: (*name).to_string(),
            })
            .collect();
        out.push((category, items));
    }
    let emoji = icons::GLYPHS
        .iter()
        .map(|c| Item {
            glyph: Glyph::Char((*c).to_string()),
            name: (*c).to_string(),
        })
        .collect();
    out.push((EMOJI, emoji));
    let mine = icons::list(dir)
        .into_iter()
        .map(|file| Item {
            glyph: Glyph::Image(file.clone()),
            name: file,
        })
        .collect();
    out.push((MINE, mine));
    out
}

/// Whether an icon is found: by its own name or by its category.
fn found(search: &str, category: &str, name: &str) -> bool {
    let has = |text: &str| text.to_lowercase().contains(search);
    search.is_empty() || has(name) || has(category) || has(&tr(category))
}

/// Draws the picker; true when the icon or the colour was changed.
pub fn show(ui: &mut egui::Ui, salt: &str, look: &mut Look, dir: &Path) -> bool {
    let before = look.clone();
    let id = ui.make_persistent_id(salt);
    let mut state = ui.data(|d| d.get_temp::<State>(id).unwrap_or_default());
    let all = sections(dir);

    ui.add(
        egui::TextEdit::singleline(&mut state.search)
            .hint_text(tr("Search icons…"))
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(state.category.is_empty(), tr("All"))
            .clicked()
        {
            state.category.clear();
        }
        for (category, _) in &all {
            if ui
                .selectable_label(state.category == *category, tr(category))
                .clicked()
            {
                state.category = (*category).to_string();
            }
        }
    });

    let search = state.search.trim().to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt(id.with("grid"))
        .max_height(220.0)
        .min_scrolled_height(220.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut any = false;
            for (category, items) in &all {
                if !state.category.is_empty() && state.category != *category {
                    continue;
                }
                let shown: Vec<&Item> = items
                    .iter()
                    .filter(|i| found(&search, category, &i.name))
                    .collect();
                if shown.is_empty() {
                    continue;
                }
                any = true;
                ui.weak(tr(category));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                    for item in shown {
                        cell(ui, look, item, dir);
                    }
                });
            }
            if !any {
                if state.category == MINE && search.is_empty() {
                    ui.weak(tr("Your own PNG or SVG icons: Options > Icons."));
                } else {
                    ui.weak(tr("No icons found."));
                }
            }
        });

    if !matches!(look.glyph, Glyph::Image(_)) {
        ui.label(tr("Color"));
        ui.horizontal_wrapped(|ui| {
            for (label, color) in icons::COLORS {
                let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                ui.painter().rect_filled(rect.shrink(2.0), 3.0, *color);
                if look.color == *color {
                    ui.painter().rect_stroke(
                        rect,
                        3.0,
                        Stroke::new(2.0, ui.visuals().text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if response.on_hover_text(crate::lang::msg(label)).clicked() {
                    look.color = *color;
                }
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(id, state));
    *look != before
}

fn cell(ui: &mut egui::Ui, look: &mut Look, item: &Item, dir: &Path) {
    let (rect, response) = ui.allocate_exact_size(CELL, Sense::click());
    // Pictures out of sight are not loaded.
    if !ui.is_rect_visible(rect) {
        return;
    }
    if look.glyph == item.glyph || response.hovered() {
        ui.painter()
            .rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    if look.glyph == item.glyph {
        ui.painter().rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, ui.visuals().text_color()),
            egui::StrokeKind::Inside,
        );
    }
    let picture = Look {
        glyph: item.glyph.clone(),
        color: look.color,
    };
    let at = Rect::from_center_size(rect.center(), vec2(20.0, 20.0));
    crate::kindicon::paint_look(ui, at, &picture, dir);
    if response.on_hover_text(&item.name).clicked() {
        look.glyph = item.glyph.clone();
    }
}
