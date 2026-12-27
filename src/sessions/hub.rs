//! The Modern Hub: the Sessions as a tab with cards (grid) or rows (list),
//! a group tree at the left and a search box. It shows the same sessions as
//! the narrow panel; its look comes from the `[hub]` part of
//! `sessions_theme.toml`, its colours from the app theme and accent.

use std::collections::HashSet;

use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind};

use crate::app::{Action, App};
use crate::config::Session;
use crate::lang::tr;

/// What is chosen on the Hub.
pub struct HubState {
    /// `None`: all sessions.
    pub group: Option<String>,
    pub favorites: bool,
    pub grid: bool,
    pub query: String,
    /// Groups folded in the tree.
    pub folded: HashSet<String>,
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            group: None,
            favorites: false,
            grid: true,
            query: String::new(),
            folded: HashSet::new(),
        }
    }
}

fn in_group(folder: &str, group: &str) -> bool {
    folder == group || folder.starts_with(&format!("{group}/"))
}

/// `user@host:port`, or what stands for it for a serial or local session.
fn address(s: &Session) -> String {
    if s.is_local() {
        return tr("Local terminal");
    }
    if s.is_serial() {
        return format!("{} {}", s.serial_port, s.baud);
    }
    let at = if s.user.is_empty() {
        String::new()
    } else {
        format!("{}@", s.user)
    };
    format!("{at}{}:{}", s.host, s.port)
}

fn badge_color(ui: &egui::Ui, label: &str) -> Color32 {
    // Light themes: the darker badge colours of the mockup.
    if !ui.visuals().dark_mode {
        return match label {
            "SSH" | "SFTP" => ui
                .visuals()
                .selection
                .bg_fill
                .lerp_to_gamma(Color32::BLACK, 0.2),
            "RDP" => Color32::from_rgb(0x1e, 0x40, 0xaf),
            "VNC" => Color32::from_rgb(0x5b, 0x21, 0xb6),
            _ => ui.visuals().weak_text_color(),
        };
    }
    match label {
        "SSH" | "SFTP" => Color32::from_rgb(0x1f, 0xb5, 0x9f),
        "RDP" => Color32::from_rgb(0x42, 0x85, 0xf4),
        "VNC" => Color32::from_rgb(0x9b, 0x6b, 0xe0),
        _ => Color32::from_rgb(0x8d, 0x99, 0xb0),
    }
}

/// A small outlined label such as `SSH` or `PROD`.
fn chip(ui: &mut egui::Ui, text: &str, color: Color32, radius: f32) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), color);
    let (r, _) = ui.allocate_exact_size(g.size() + egui::vec2(10.0, 4.0), Sense::hover());
    ui.painter()
        .rect_filled(r, radius, color.gamma_multiply(0.14));
    ui.painter().rect_stroke(
        r,
        radius,
        Stroke::new(1.0, color.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    ui.painter().galley(r.min + egui::vec2(5.0, 2.0), g, color);
}

/// A row of fixed height: `right` is laid out from the right edge, `left`
/// gets the room that is left. Neither can make the row taller.
fn split_row(
    ui: &mut egui::Ui,
    height: f32,
    right: impl FnOnce(&mut egui::Ui),
    left: impl FnOnce(&mut egui::Ui),
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let mut r = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    right(&mut r);
    let edge = r.available_rect_before_wrap().right();
    let left_rect = egui::Rect::from_min_max(rect.min, egui::pos2(edge.max(rect.left()), rect.max.y));
    let mut l = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    left(&mut l);
}

impl App {
    /// The Modern Hub, in a tab.
    pub fn hub(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut th = self.sessions_theme.theme.hub.clone();
        th.card_min_width = self.settings.hub.card_min_width;
        let visuals = ui.visuals().clone();
        let accent = visuals.selection.bg_fill;
        let show_history = self.settings.sessions_look.show_history;
        let all: Vec<usize> = (0..self.store.sessions.len())
            .filter(|&i| show_history || self.store.sessions[i].folder != "History")
            .collect();
        let folders = self.store.all_folders();

        let side_fill = th.side_fill.unwrap_or_else(|| {
            visuals
                .panel_fill
                .lerp_to_gamma(visuals.faint_bg_color, 0.6)
        });
        if self.settings.hub.show_groups {
            egui::Panel::left("hub side")
                .exact_size(th.side_width)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(side_fill)
                        .inner_margin(egui::Margin::same(10)),
                )
                .show(ui, |ui| self.hub_side(ui, &all, &folders, &th, accent));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| self.hub_main(ui, &all, &th, accent, actions));
    }

    fn hub_side(
        &mut self,
        ui: &mut egui::Ui,
        all: &[usize],
        folders: &[String],
        th: &super::theme::Hub,
        accent: Color32,
    ) {
        let sel_fill = th.selected_fill.unwrap_or(accent);
        let weak = ui.visuals().weak_text_color();
        let row = |ui: &mut egui::Ui,
                   depth: usize,
                   label: &str,
                   count: usize,
                   on: bool,
                   arrow: Option<bool>|
         -> (egui::Response, bool) {
            let h = 28.0;
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
            let p = ui.painter();
            if on {
                p.rect_filled(rect, 6.0, sel_fill);
            } else if resp.hovered() {
                p.rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            let text = if on {
                Color32::WHITE
            } else {
                ui.visuals().text_color()
            };
            let x = rect.left() + 8.0 + depth as f32 * 14.0;
            let mut toggled = false;
            if let Some(open) = arrow {
                let a = egui::Rect::from_center_size(
                    egui::pos2(x + 5.0, rect.center().y),
                    egui::vec2(16.0, h),
                );
                let ar = ui.interact(a, resp.id.with("arrow"), Sense::click());
                let c = if on { Color32::WHITE } else { weak };
                p.text(
                    a.center(),
                    egui::Align2::CENTER_CENTER,
                    if open { "▾" } else { "▸" },
                    egui::FontId::proportional(13.0),
                    c,
                );
                toggled = ar.clicked();
            }
            let tx = x + if arrow.is_some() || depth > 0 {
                16.0
            } else {
                0.0
            };
            p.text(
                egui::pos2(tx, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(14.0),
                text,
            );
            p.text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                count.to_string(),
                egui::FontId::proportional(12.0),
                if on { Color32::WHITE } else { weak },
            );
            (resp, toggled)
        };

        let fav_count = all
            .iter()
            .filter(|&&i| self.store.sessions[i].favorite)
            .count();
        let on = self.hub.group.is_none() && !self.hub.favorites;
        if row(ui, 0, &tr("All Sessions"), all.len(), on, None)
            .0
            .clicked()
        {
            self.hub.group = None;
            self.hub.favorites = false;
        }
        if row(
            ui,
            0,
            &format!("★ {}", tr("Favorites")),
            fav_count,
            self.hub.favorites,
            None,
        )
        .0
        .clicked()
        {
            self.hub.favorites = true;
            self.hub.group = None;
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("GROUPS")).small().strong().color(weak));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.link(RichText::new(tr("Collapse all")).small()).clicked() {
                    self.hub.folded = folders.iter().cloned().collect();
                }
                if ui.link(RichText::new(tr("Expand all")).small()).clicked() {
                    self.hub.folded.clear();
                }
            });
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for f in folders {
                    if f == "History" && !self.settings.sessions_look.show_history {
                        continue;
                    }
                    // Hidden when a parent group is folded.
                    let hidden = self
                        .hub
                        .folded
                        .iter()
                        .any(|p| f.len() > p.len() && f.starts_with(&format!("{p}/")));
                    if hidden {
                        continue;
                    }
                    let depth = f.matches('/').count();
                    let name = f.rsplit('/').next().unwrap_or(f);
                    let count = all
                        .iter()
                        .filter(|&&i| in_group(&self.store.sessions[i].folder, f))
                        .count();
                    let has_children = folders.iter().any(|o| o.starts_with(&format!("{f}/")));
                    let open = !self.hub.folded.contains(f);
                    let on = self.hub.group.as_deref() == Some(f.as_str());
                    let (resp, toggled) =
                        row(ui, depth, name, count, on, has_children.then_some(open));
                    if toggled {
                        if open {
                            self.hub.folded.insert(f.clone());
                        } else {
                            self.hub.folded.remove(f);
                        }
                    } else if resp.clicked() {
                        self.hub.group = Some(f.clone());
                        self.hub.favorites = false;
                    }
                }
            });
    }

    fn hub_main(
        &mut self,
        ui: &mut egui::Ui,
        all: &[usize],
        th: &super::theme::Hub,
        accent: Color32,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 260.0).clamp(160.0, 460.0);
            ui.add_sized(
                [w, 30.0],
                egui::TextEdit::singleline(&mut self.hub.query)
                    .hint_text(format!("🔍  {}", tr("Search host, IP, user, group…")))
                    .margin(egui::Margin::symmetric(8, 6)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("＋ {}", tr("New Session")))
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(egui::vec2(0.0, 30.0))
                        .corner_radius(th.button_radius),
                    )
                    .clicked()
                {
                    actions.push(Action::New(self.hub.group.clone().unwrap_or_default()));
                }
                ui.add_space(6.0);
                // List | Grid
                let g = self.hub.grid;
                if ui
                    .add(
                        egui::Button::new(format!("▦ {}", tr("Grid")))
                            .selected(g)
                            .min_size(egui::vec2(0.0, 30.0)),
                    )
                    .clicked()
                {
                    self.hub.grid = true;
                }
                if ui
                    .add(
                        egui::Button::new(format!("≡ {}", tr("List")))
                            .selected(!g)
                            .min_size(egui::vec2(0.0, 30.0)),
                    )
                    .clicked()
                {
                    self.hub.grid = false;
                }
            });
        });
        ui.add_space(10.0);

        let q = self.hub.query.trim().to_lowercase();
        let shown: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&i| {
                let s = &self.store.sessions[i];
                (!self.hub.favorites || s.favorite)
                    && self
                        .hub
                        .group
                        .as_deref()
                        .is_none_or(|g| in_group(&s.folder, g))
                    && (q.is_empty()
                        || [&s.name, &s.host, &s.user, &s.folder, &s.tags]
                            .iter()
                            .any(|v| v.to_lowercase().contains(&q)))
            })
            .collect();
        if shown.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr("No sessions here.")).weak());
            });
            return;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let gap = th.card_gap;
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                if self.hub.grid {
                    let width = (ui.available_width() - 2.0).max(th.card_min_width);
                    let cols =
                        (((width + gap) / (th.card_min_width + gap)).floor() as usize).max(1);
                    let card_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
                    for chunk in shown.chunks(cols) {
                        ui.horizontal_top(|ui| {
                            for &i in chunk {
                                let h = ui.available_height().max(120.0);
                                ui.allocate_ui(egui::vec2(card_w, h), |ui| {
                                    self.hub_card(ui, i, card_w, true, th, accent, actions);
                                });
                            }
                        });
                    }
                } else {
                    let w = ui.available_width();
                    for &i in &shown {
                        self.hub_card(ui, i, w, false, th, accent, actions);
                    }
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn hub_card(
        &mut self,
        ui: &mut egui::Ui,
        i: usize,
        width: f32,
        grid: bool,
        th: &super::theme::Hub,
        accent: Color32,
        actions: &mut Vec<Action>,
    ) {
        let s = self.store.sessions[i].clone();
        let visuals = ui.visuals().clone();
        let open = self
            .tabs
            .iter()
            .any(|t| t.session.name == s.name && t.session.host == s.host && t.is_running());
        let prod = s.has_prod_tag();
        let red = crate::config::tag_color("PROD");
        let mut fill = th.card_fill.unwrap_or(visuals.faint_bg_color);
        let mut border = th
            .card_border
            .unwrap_or(visuals.widgets.noninteractive.bg_stroke.color);
        if prod {
            fill = fill.lerp_to_gamma(red, 0.12);
            border = red.gamma_multiply(0.5);
        }
        let label = self.proto_label(&s);
        let weak = visuals.weak_text_color();
        let pad = th.card_padding.round() as i8;
        let hover = std::cell::Cell::new(false);
        let resp = egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(th.card_radius)
            .inner_margin(egui::Margin::same(pad))
            .show(ui, |ui| {
                ui.set_width(width - th.card_padding * 2.0 - 2.0);
                let dot = |ui: &mut egui::Ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                    if open {
                        ui.painter().circle_filled(
                            r.center(),
                            4.5,
                            Color32::from_rgb(0x3f, 0xb9, 0x50),
                        );
                    } else {
                        ui.painter()
                            .circle_filled(r.center(), 4.5, weak.gamma_multiply(0.7));
                    }
                };
                let btn = |ui: &mut egui::Ui, text: &str, primary: bool| -> bool {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    let mut b = egui::Button::new(RichText::new(text).strong())
                        .corner_radius(th.button_radius)
                        .min_size(egui::vec2(0.0, 26.0));
                    if primary {
                        b = b
                            .stroke(Stroke::new(1.0, accent))
                            .fill(accent.gamma_multiply(0.15));
                    }
                    let r = ui.add(b);
                    if r.hovered() {
                        hover.set(true);
                    }
                    r.clicked()
                };
                let set = self.settings.hub.clone();
                let sftp = set.show_sftp && (s.is_ssh() || s.is_ftp());
                let mut buttons = |ui: &mut egui::Ui| {
                    if btn(ui, &tr("Connect"), true) {
                        actions.push(Action::Connect(vec![s.clone()]));
                    }
                    if sftp && btn(ui, "SFTP", false) {
                        actions.push(Action::Files(s.clone()));
                    }
                    if btn(ui, &tr("Edit"), false) {
                        actions.push(Action::Edit(i));
                    }
                };
                let tags = |ui: &mut egui::Ui| {
                    if set.show_tags {
                        for t in s.tag_list() {
                            chip(ui, &t, crate::config::tag_color(&t), 4.0);
                        }
                    }
                };
                if grid {
                    // Fixed-height rows: nothing can grow the card by itself.
                    split_row(
                        ui,
                        22.0,
                        |ui| {
                            if set.show_badge {
                                chip(ui, &label, badge_color(ui, &label), 4.0);
                            }
                        },
                        |ui| {
                            dot(ui);
                            if s.favorite {
                                ui.label(
                                    RichText::new("★").color(Color32::from_rgb(0xe8, 0xa3, 0x17)),
                                );
                            }
                            ui.add(
                                egui::Label::new(RichText::new(&s.name).size(th.name_size).strong())
                                    .truncate(),
                            );
                        },
                    );
                    if set.show_address {
                        ui.add(
                            egui::Label::new(
                                RichText::new(address(&s))
                                    .monospace()
                                    .size(th.host_size)
                                    .color(weak),
                            )
                            .truncate(),
                        );
                    }
                    if set.show_folder || set.show_tags {
                        split_row(ui, 20.0, tags, |ui| {
                            if set.show_folder {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.folder).color(weak).size(th.host_size),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                    }
                    ui.horizontal(|ui| buttons(ui));
                } else {
                    ui.horizontal(|ui| {
                        dot(ui);
                        ui.allocate_ui_with_layout(
                            egui::vec2(190.0, 20.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&s.name).size(th.name_size).strong(),
                                    )
                                    .truncate(),
                                );
                                if s.favorite {
                                    ui.label(
                                        RichText::new("★")
                                            .color(Color32::from_rgb(0xe8, 0xa3, 0x17)),
                                    );
                                }
                            },
                        );
                        if set.show_badge {
                            chip(ui, &label, badge_color(ui, &label), 4.0);
                        }
                        if set.show_address {
                            ui.add_sized(
                                [210.0, 20.0],
                                egui::Label::new(
                                    RichText::new(address(&s))
                                        .monospace()
                                        .size(th.host_size)
                                        .color(weak),
                                )
                                .truncate(),
                            );
                        }
                        if set.show_folder {
                            ui.label(RichText::new(&s.folder).color(weak).size(th.host_size));
                        }
                        tags(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Right to left: the buttons come out reversed.
                            if btn(ui, &tr("Edit"), false) {
                                actions.push(Action::Edit(i));
                            }
                            if sftp && btn(ui, "SFTP", false) {
                                actions.push(Action::Files(s.clone()));
                            }
                            if btn(ui, &tr("Connect"), true) {
                                actions.push(Action::Connect(vec![s.clone()]));
                            }
                        });
                    });
                }
            });
        // A red stripe at the left edge of a PROD card.
        if prod {
            let r = resp.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(r.min, egui::pos2(r.left() + 3.0, r.bottom())),
                egui::CornerRadius {
                    nw: th.card_radius as u8,
                    sw: th.card_radius as u8,
                    ne: 0,
                    se: 0,
                },
                red,
            );
        }
        // Double click on the empty part of a card connects. Not through
        // `interact`: a click area made after the buttons would sit on top of
        // them and take their clicks.
        let r = resp.response.rect;
        if ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary))
            && ui.rect_contains_pointer(r)
            && !hover.get()
        {
            actions.push(Action::Connect(vec![s]));
        }
    }
}
