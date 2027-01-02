//! The Modern Hub: the Sessions as a tab with cards (grid) or rows (list),
//! a group tree at the left and a search box. It shows the same sessions as
//! the narrow panel; its look comes from the `[hub]` part of
//! `sessions_theme.toml`, its colours from the app theme and accent.

use std::collections::HashSet;

use eframe::egui::{
    self, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, text::LayoutJob,
};

use crate::app::{Action, App};
use crate::config::Session;
use crate::lang::tr;

/// What is chosen on the Hub.
pub struct HubState {
    /// `None`: all sessions.
    pub group: Option<String>,
    pub favorites: bool,
    pub grid: bool,
    /// Tag chip filter (look C).
    pub tag: Option<String>,
    /// Protocol chip filter (look C).
    pub proto: Option<String>,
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
            tag: None,
            proto: None,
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
    let p = crate::theme::current();
    match label {
        "SSH" | "SFTP" => p.accent,
        "RDP" => p.ok,
        "VNC" => p.info,
        _ => ui.visuals().weak_text_color(),
    }
}

/// Draws `text` at `pos`, cut with an ellipsis at `max_w`. Returns the width used.
fn put_text(
    ui: &egui::Ui,
    pos: Pos2,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
) -> f32 {
    if max_w < 8.0 {
        return 0.0;
    }
    let mut job = LayoutJob::simple(text.to_string(), font, color, max_w);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let g = ui.painter().layout_job(job);
    let w = g.size().x;
    ui.painter().galley(pos, g, color);
    w
}

fn text_w(ui: &egui::Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

/// An outlined label such as `SSH` or `PROD`, drawn at `pos`. Returns its width.
fn chip_at(ui: &egui::Ui, pos: Pos2, text: &str, color: Color32) -> f32 {
    let font = egui::FontId::proportional(10.5);
    let g = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = g.size() + egui::vec2(10.0, 4.0);
    let r = Rect::from_min_size(pos, size);
    ui.painter().rect_filled(r, 4.0, color.gamma_multiply(0.14));
    ui.painter().rect_stroke(
        r,
        4.0,
        Stroke::new(1.0, color.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    ui.painter().galley(pos + egui::vec2(5.0, 2.0), g, color);
    size.x
}

fn chip_w(ui: &egui::Ui, text: &str) -> f32 {
    text_w(ui, text, egui::FontId::proportional(10.5)) + 10.0
}

const BTN_H: f32 = 26.0;
const CARD_H: f32 = 128.0;
const ROW_H: f32 = 48.0;

fn btn_w(ui: &egui::Ui, text: &str) -> f32 {
    text_w(ui, text, egui::FontId::proportional(13.0)) + 20.0
}

/// A button in a fixed rectangle: it cannot grow or overlap its neighbours.
fn btn_at(
    ui: &mut egui::Ui,
    pos: Pos2,
    text: &str,
    primary: bool,
    accent: Color32,
    radius: f32,
) -> (egui::Response, f32) {
    let w = btn_w(ui, text);
    let rect = Rect::from_min_size(pos, egui::vec2(w, BTN_H));
    let mut b = egui::Button::new(RichText::new(text).strong())
        .corner_radius(radius)
        .wrap_mode(egui::TextWrapMode::Extend);
    if primary {
        b = b
            .stroke(Stroke::new(1.0, accent))
            .fill(accent.gamma_multiply(0.15));
    }
    (ui.put(rect, b), w)
}

/// A small drawn delete icon (an X) in a fixed square; red on hover.
fn del_btn_at(ui: &mut egui::Ui, pos: Pos2) -> egui::Response {
    let rect = Rect::from_min_size(pos, egui::vec2(BTN_H, BTN_H));
    let r = ui
        .put(rect, egui::Button::new("").frame(false))
        .on_hover_text(tr("Delete…"));
    let red = crate::theme::error();
    let color = if r.hovered() {
        red
    } else {
        ui.visuals().weak_text_color()
    };
    let c = rect.center();
    let stroke = Stroke::new(1.6, color);
    for (a, b) in [((-4.5, -4.5), (4.5, 4.5)), ((-4.5, 4.5), (4.5, -4.5))] {
        ui.painter()
            .line_segment([c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)], stroke);
    }
    r
}

/// Everything one session shows, ready to draw.
struct Item {
    i: usize,
    s: Session,
    label: String,
    open: bool,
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
        if self.settings.hub.style == 0 {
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
                crate::theme::on(sel_fill)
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
                let c = if on { crate::theme::on(sel_fill) } else { weak };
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
                if on { crate::theme::on(sel_fill) } else { weak },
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
        // Search at the left, look switch and New at the right, in one
        // fixed-height row: neither side can push the other.
        let bar = ui
            .allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover())
            .0;
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let new_button = right.add(
            egui::Button::new(
                RichText::new(format!("       {}", tr("New Session")))
                    .strong()
                    .color(crate::theme::on(accent)),
            )
            .fill(accent)
            .min_size(egui::vec2(0.0, 30.0))
            .corner_radius(th.button_radius),
        );
        {
            // A drawn plus: no font is sure to have the glyph.
            let r = new_button.rect;
            let c = egui::pos2(r.left() + 17.0, r.center().y);
            let stroke = egui::Stroke::new(2.0, crate::theme::on(accent));
            right
                .painter()
                .line_segment([c - egui::vec2(5.0, 0.0), c + egui::vec2(5.0, 0.0)], stroke);
            right
                .painter()
                .line_segment([c - egui::vec2(0.0, 5.0), c + egui::vec2(0.0, 5.0)], stroke);
        }
        if new_button.clicked() {
            actions.push(Action::New(self.hub.group.clone().unwrap_or_default()));
        }
        right.add_space(6.0);
        let mut style = self.settings.hub.style;
        right.scope(|ui| {
            crate::options::widgets::seg_group(ui, |ui| {
                // Drawn from the right, like the row it stands in.
                for (n, name) in [(2u8, "Chips"), (1, "Table"), (0, "Tree")] {
                    crate::options::widgets::seg(ui, &mut style, n, tr(name));
                }
            });
        });
        if style != self.settings.hub.style {
            self.settings.hub.style = style;
            self.save_settings();
        }
        let mut enter = false;
        let edge = right.available_rect_before_wrap().right();
        let left_rect = Rect::from_min_max(bar.min, egui::pos2(edge - 8.0, bar.max.y));
        if left_rect.width() > 60.0 {
            let w = left_rect.width().min(380.0);
            let search = ui.put(
                Rect::from_min_size(left_rect.min, egui::vec2(w, 30.0)),
                egui::TextEdit::singleline(&mut self.hub.query)
                    .hint_text(format!("🔍  {}", tr("Search host, IP, user, group…")))
                    .margin(egui::Margin::symmetric(8, 6)),
            );
            enter = search.lost_focus()
                && !self.hub.query.trim().is_empty()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        ui.add_space(8.0);

        let style = self.settings.hub.style;
        if style == 2 {
            self.hub_chips(ui, all);
            ui.add_space(8.0);
        }

        let q = self.hub.query.trim().to_lowercase();
        let mut shown: Vec<usize> = all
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
                    && self
                        .hub
                        .tag
                        .as_deref()
                        .is_none_or(|t| s.tag_list().iter().any(|x| x == t))
                    && self
                        .hub
                        .proto
                        .as_deref()
                        .is_none_or(|p| self.proto_label(s) == p)
                    && (q.is_empty()
                        || [&s.name, &s.host, &s.user, &s.folder, &s.tags]
                            .iter()
                            .any(|v| v.to_lowercase().contains(&q)))
            })
            .collect();
        // Favorites first, then by name.
        shown.sort_by_key(|&i| {
            let s = &self.store.sessions[i];
            (!s.favorite, s.name.to_lowercase())
        });
        // Enter in the search box connects to the first one found.
        if enter && let Some(&i) = shown.first() {
            actions.push(Action::Connect(vec![self.store.sessions[i].clone()]));
        }
        if shown.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr("No sessions here.")).weak());
            });
            return;
        }
        let items: Vec<Item> = shown
            .iter()
            .map(|&i| {
                let s = self.store.sessions[i].clone();
                let open = self.tabs.iter().any(|t| {
                    t.session.name == s.name && t.session.host == s.host && t.is_running()
                });
                Item {
                    i,
                    label: self.proto_label(&s),
                    s,
                    open,
                }
            })
            .collect();

        let gap = th.card_gap.max(6.0);
        if style == 1 {
            self.hub_header(ui);
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                let width = (ui.available_width() - 2.0).max(200.0);
                if style == 1 {
                    for it in &items {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(width, ROW_H), Sense::hover());
                        self.hub_item(ui, rect, it, false, th, accent, actions);
                    }
                } else {
                    // Never narrower than the buttons of a card.
                    let buttons = btn_w(ui, &tr("Connect"))
                        + btn_w(ui, "SFTP")
                        + btn_w(ui, &tr("Edit"))
                        + BTN_H
                        + 3.0 * 6.0
                        + 2.0 * th.card_padding.max(10.0);
                    let least = th.card_min_width.max(200.0).max(buttons + 4.0);
                    let cols = (((width + gap) / (least + gap)).floor() as usize).max(1);
                    let card_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
                    for chunk in items.chunks(cols) {
                        let (row, _) =
                            ui.allocate_exact_size(egui::vec2(width, CARD_H), Sense::hover());
                        for (n, it) in chunk.iter().enumerate() {
                            let x = row.left() + n as f32 * (card_w + gap);
                            let rect = Rect::from_min_size(
                                egui::pos2(x, row.top()),
                                egui::vec2(card_w, CARD_H),
                            );
                            self.hub_item(ui, rect, it, true, th, accent, actions);
                        }
                    }
                }
            });
    }

    /// Look C: filter chips for group, favorites, tag and protocol.
    fn hub_chips(&mut self, ui: &mut egui::Ui, all: &[usize]) {
        let mut tops: Vec<String> = Vec::new();
        let mut tags: Vec<String> = Vec::new();
        let mut protos: Vec<String> = Vec::new();
        for &i in all {
            let s = &self.store.sessions[i];
            let top = s.folder.split('/').next().unwrap_or("").to_string();
            if !top.is_empty() && !tops.contains(&top) {
                tops.push(top);
            }
            for t in s.tag_list() {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            let l = self.proto_label(s);
            if !protos.contains(&l) {
                protos.push(l);
            }
        }
        let fav = all
            .iter()
            .filter(|&&i| self.store.sessions[i].favorite)
            .count();
        let none = self.hub.group.is_none()
            && !self.hub.favorites
            && self.hub.tag.is_none()
            && self.hub.proto.is_none();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let chip = |ui: &mut egui::Ui, text: String, on: bool| {
                ui.add(
                    egui::Button::new(text)
                        .selected(on)
                        .corner_radius(14.0)
                        .min_size(egui::vec2(0.0, 26.0)),
                )
                .clicked()
            };
            if chip(ui, format!("{}  {}", tr("All"), all.len()), none) {
                self.hub.group = None;
                self.hub.favorites = false;
                self.hub.tag = None;
                self.hub.proto = None;
            }
            if chip(ui, format!("★ {fav}"), self.hub.favorites) {
                self.hub.favorites = !self.hub.favorites;
            }
            for g in &tops {
                let n = all
                    .iter()
                    .filter(|&&i| in_group(&self.store.sessions[i].folder, g))
                    .count();
                let on = self.hub.group.as_deref() == Some(g.as_str());
                if chip(ui, format!("{g}  {n}"), on) {
                    self.hub.group = if on { None } else { Some(g.clone()) };
                }
            }
            ui.separator();
            for t in &tags {
                let on = self.hub.tag.as_deref() == Some(t.as_str());
                if chip(ui, t.clone(), on) {
                    self.hub.tag = if on { None } else { Some(t.clone()) };
                }
            }
            ui.separator();
            for p in &protos {
                let on = self.hub.proto.as_deref() == Some(p.as_str());
                if chip(ui, p.clone(), on) {
                    self.hub.proto = if on { None } else { Some(p.clone()) };
                }
            }
        });
    }

    /// Column positions of the table: x offsets from the row's left edge and widths.
    fn table_cols(w: f32) -> [(f32, f32); 5] {
        // Buttons: Connect, SFTP, Edit slots are pinned right (about 210 px).
        let l = (w - 262.0).max(120.0);
        let name = (l * 0.22).max(100.0).min(l - 20.0);
        let proto_x = 40.0 + name + 8.0;
        let addr_x = proto_x + 64.0;
        let addr = l * 0.27;
        let group_x = addr_x + addr + 8.0;
        let group = l * 0.13;
        let tags_x = group_x + group + 8.0;
        [
            (40.0, name),
            (proto_x, 56.0),
            (addr_x, addr),
            (group_x, group),
            (tags_x, (l - tags_x).max(0.0)),
        ]
    }

    fn hub_header(&self, ui: &mut egui::Ui) {
        let width = (ui.available_width() - 2.0).max(200.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::hover());
        let weak = ui.visuals().weak_text_color();
        let set = &self.settings.hub;
        let cols = Self::table_cols(width);
        let names = [
            tr("NAME"),
            tr("TYPE"),
            tr("ADDRESS"),
            tr("GROUP"),
            tr("TAGS"),
        ];
        let show = [
            true,
            set.show_badge,
            set.show_address,
            set.show_folder,
            set.show_tags,
        ];
        for (k, (x, w)) in cols.iter().enumerate() {
            if show[k] && *w > 30.0 {
                put_text(
                    ui,
                    egui::pos2(rect.left() + x, rect.top() + 6.0),
                    &names[k],
                    egui::FontId::proportional(10.5),
                    weak,
                    *w,
                );
            }
        }
    }

    /// One session, drawn into `rect` (a card or a table row).
    #[allow(clippy::too_many_arguments)]
    fn hub_item(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        it: &Item,
        card: bool,
        th: &super::theme::Hub,
        accent: Color32,
        actions: &mut Vec<Action>,
    ) {
        let s = &it.s;
        let visuals = ui.visuals().clone();
        let weak = visuals.weak_text_color();
        let text = visuals.text_color();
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
        // The background takes clicks first; buttons are put on top of it.
        let bg = ui.interact(rect, ui.scope_id().with(("hub item", it.i)), Sense::click());
        if bg.hovered() {
            fill = fill.lerp_to_gamma(visuals.widgets.hovered.weak_bg_fill, 0.35);
        }
        let radius = th.card_radius;
        let p = ui.painter();
        p.rect_filled(rect, radius, fill);
        p.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
        if prod {
            p.rect_filled(
                Rect::from_min_max(rect.min, egui::pos2(rect.left() + 3.0, rect.bottom())),
                egui::CornerRadius {
                    nw: radius as u8,
                    sw: radius as u8,
                    ne: 0,
                    se: 0,
                },
                red,
            );
        }
        let set = self.settings.hub.clone();
        let sftp = set.show_sftp && (s.is_ssh() || s.is_ftp());
        let name_font = egui::FontId::proportional(th.name_size);
        let host_font = egui::FontId::monospace(th.host_size);
        let small = egui::FontId::proportional(th.host_size);
        let dot_color = if it.open {
            crate::theme::ok()
        } else {
            weak.gamma_multiply(0.7)
        };
        let star = crate::theme::warn();
        let br = th.button_radius;
        let (l, t) = (rect.left(), rect.top());
        let pad = th.card_padding.max(10.0);

        if card {
            let w = rect.width();
            p.circle_filled(egui::pos2(l + pad + 5.0, t + 24.0), 4.5, dot_color);
            let badge = if set.show_badge {
                chip_w(ui, &it.label)
            } else {
                0.0
            };
            if set.show_badge {
                chip_at(
                    ui,
                    egui::pos2(rect.right() - pad - badge, t + 14.0),
                    &it.label,
                    badge_color(ui, &it.label),
                );
            }
            let nx = l + pad + 20.0;
            let max = (w - pad * 2.0 - 20.0 - badge - 8.0 - if s.favorite { 18.0 } else { 0.0 })
                .max(30.0);
            let nw = put_text(ui, egui::pos2(nx, t + 13.0), &s.name, name_font, text, max);
            if s.favorite {
                put_text(
                    ui,
                    egui::pos2(nx + nw + 5.0, t + 13.0),
                    "★",
                    egui::FontId::proportional(14.0),
                    star,
                    16.0,
                );
            }
            if set.show_address {
                put_text(
                    ui,
                    egui::pos2(l + pad, t + 40.0),
                    &address(s),
                    host_font,
                    weak,
                    w - pad * 2.0,
                );
            }
            // Tags from the right, the group in what is left.
            let mut tx = rect.right() - pad;
            if set.show_tags {
                for tag in s.tag_list().iter().rev() {
                    let cw = chip_w(ui, tag);
                    if tx - cw < l + pad + 60.0 {
                        break;
                    }
                    tx -= cw;
                    chip_at(
                        ui,
                        egui::pos2(tx, t + 62.0),
                        tag,
                        crate::config::tag_color(tag),
                    );
                    tx -= 6.0;
                }
            }
            if set.show_folder {
                put_text(
                    ui,
                    egui::pos2(l + pad, t + 63.0),
                    &s.folder,
                    small,
                    weak,
                    (tx - l - pad - 6.0).max(0.0),
                );
            }
            ui.painter().hline(
                (l + pad)..=(rect.right() - pad),
                t + 90.0,
                Stroke::new(1.0, border.gamma_multiply(0.8)),
            );
            let mut bx = l + pad;
            let by = t + 96.0;
            let (r, w1) = btn_at(ui, egui::pos2(bx, by), &tr("Connect"), true, accent, br);
            if r.clicked() {
                actions.push(Action::Connect(vec![s.clone()]));
            }
            bx += w1 + 6.0;
            if sftp {
                let (r, w2) = btn_at(ui, egui::pos2(bx, by), "SFTP", false, accent, br);
                if r.clicked() {
                    actions.push(Action::Files(s.clone()));
                }
                bx += w2 + 6.0;
            }
            if btn_at(ui, egui::pos2(bx, by), &tr("Edit"), false, accent, br)
                .0
                .clicked()
            {
                actions.push(Action::Edit(it.i));
            }
            if del_btn_at(ui, egui::pos2(rect.right() - pad - BTN_H, by)).clicked() {
                self.hub_delete(it.i, actions);
            }
        } else {
            let w = rect.width();
            let cy = rect.center().y;
            p.circle_filled(egui::pos2(l + 22.0, cy), 4.5, dot_color);
            let cols = Self::table_cols(w);
            let ty = cy - 8.0;
            let (nx, nw) = cols[0];
            let used = put_text(
                ui,
                egui::pos2(l + nx, ty),
                &s.name,
                name_font,
                text,
                nw - if s.favorite { 18.0 } else { 0.0 },
            );
            if s.favorite {
                put_text(
                    ui,
                    egui::pos2(l + nx + used + 5.0, ty),
                    "★",
                    egui::FontId::proportional(14.0),
                    star,
                    16.0,
                );
            }
            if set.show_badge && cols[1].1 > 30.0 {
                chip_at(
                    ui,
                    egui::pos2(l + cols[1].0, cy - 9.0),
                    &it.label,
                    badge_color(ui, &it.label),
                );
            }
            if set.show_address && cols[2].1 > 30.0 {
                put_text(
                    ui,
                    egui::pos2(l + cols[2].0, cy - 7.0),
                    &address(s),
                    host_font,
                    weak,
                    cols[2].1,
                );
            }
            if set.show_folder && cols[3].1 > 30.0 {
                put_text(
                    ui,
                    egui::pos2(l + cols[3].0, cy - 7.0),
                    &s.folder,
                    small,
                    weak,
                    cols[3].1,
                );
            }
            if set.show_tags && cols[4].1 > 30.0 {
                let mut tx = l + cols[4].0;
                let end = tx + cols[4].1;
                for tag in s.tag_list() {
                    let cw = chip_w(ui, &tag);
                    if tx + cw > end {
                        break;
                    }
                    chip_at(
                        ui,
                        egui::pos2(tx, cy - 9.0),
                        &tag,
                        crate::config::tag_color(&tag),
                    );
                    tx += cw + 6.0;
                }
            }
            // Buttons in three fixed slots at the right.
            let (cw, fw, ew) = (
                btn_w(ui, &tr("Connect")),
                btn_w(ui, "SFTP"),
                btn_w(ui, &tr("Edit")),
            );
            let by = cy - BTN_H / 2.0;
            if del_btn_at(ui, egui::pos2(rect.right() - 12.0 - BTN_H, by)).clicked() {
                self.hub_delete(it.i, actions);
            }
            let ex = rect.right() - 12.0 - BTN_H - 6.0 - ew;
            let fx = ex - 6.0 - fw;
            let cx = fx - 6.0 - cw;
            if btn_at(ui, egui::pos2(cx, by), &tr("Connect"), true, accent, br)
                .0
                .clicked()
            {
                actions.push(Action::Connect(vec![s.clone()]));
            }
            if sftp
                && btn_at(ui, egui::pos2(fx, by), "SFTP", false, accent, br)
                    .0
                    .clicked()
            {
                actions.push(Action::Files(s.clone()));
            }
            if btn_at(ui, egui::pos2(ex, by), &tr("Edit"), false, accent, br)
                .0
                .clicked()
            {
                actions.push(Action::Edit(it.i));
            }
        }
        if bg.double_clicked() {
            actions.push(Action::Connect(vec![s.clone()]));
        }
        bg.context_menu(|ui| {
            if ui.button(tr("Connect")).clicked() {
                actions.push(Action::Connect(vec![s.clone()]));
                ui.close();
            }
            if sftp && ui.button("SFTP").clicked() {
                actions.push(Action::Files(s.clone()));
                ui.close();
            }
            if ui.button(tr("Edit")).clicked() {
                actions.push(Action::Edit(it.i));
                ui.close();
            }
            ui.separator();
            if crate::iconset::danger(ui, "Delete", "Delete…", true).clicked() {
                self.hub_delete(it.i, actions);
                ui.close();
            }
        });
    }

    /// Asks to delete the session (all selected sessions when it is one of
    /// several selected). Only the session entry goes; the vault is untouched.
    fn hub_delete(&self, i: usize, actions: &mut Vec<Action>) {
        let list = if self.selected.contains(&i) && self.selected.len() > 1 {
            self.selected.iter().copied().collect()
        } else {
            vec![i]
        };
        actions.push(Action::Delete(list));
    }
}
