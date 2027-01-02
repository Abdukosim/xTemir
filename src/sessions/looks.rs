//! The other looks of the Sessions panel: cards, explorer and coloured groups
//! (see `STYLES`). The classic look is drawn in `mod.rs`; clicks, menus and
//! drag and drop are the same for all.

use std::collections::{BTreeMap, HashSet};

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind,
    collapsing_header::CollapsingState, pos2, vec2,
};

use super::{
    CARDS, CLASSIC, COLORED, Column, EXPLORER, Place, cut_text, draw_tags, draw_tags_right,
    drop_target, lift, shown_address, table_columns,
};
use crate::app::{Action, App};
use crate::config::Session;
use crate::icons::{self, Look};
use crate::settings::SessionsLook;
use crate::ui::{Pic, pic_sized};

/// The tabs above the coloured groups.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Tab {
    #[default]
    All,
    Favorites,
    Recent,
}

/// How a host row is drawn right now.
pub(super) struct RowState {
    pub open: bool,
    pub selected: bool,
    pub hover: bool,
    /// Connect / SFTP / Properties show up under the pointer.
    pub buttons: bool,
    pub place: Place,
}

/// A group header of the tree.
pub(super) struct GroupRow<'a> {
    pub folder: &'a String,
    pub siblings: &'a [String],
    pub color: Option<Color32>,
    pub count: usize,
    pub state: CollapsingState,
    pub filtering: bool,
}

/// Height of a host row.
pub(super) fn row_height(look: &SessionsLook, size: f32, place: Place) -> f32 {
    let dense = look.view != 0;
    let density = usize::from(look.density.min(2));
    let text = if look.style == CARDS && (!dense || place.mini) {
        size + look.host_font
    } else {
        size
    };
    let add = match look.style {
        CARDS if place.mini => 18.0,
        CARDS if dense => 13.0,
        CARDS => [13.0, 18.0, 26.0][density],
        COLORED if dense => 11.0,
        COLORED => [8.0, 14.0, 20.0][density],
        _ if dense => 7.0,
        _ => [6.0, 11.0, 17.0][density],
    };
    text + add + look.row_pad * 2.0
}

/// `⌄` of an open and `›` of a closed part.
fn arrow(painter: &egui::Painter, c: egui::Pos2, open: bool, color: Color32) {
    let points = if open {
        [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)]
    } else {
        [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
    };
    painter.line(
        points.into_iter().map(|p| c + p).collect(),
        Stroke::new(1.3, color),
    );
}

/// A flat button with a picture, a text or both, `primary` in the accent.
fn tool(
    ui: &mut egui::Ui,
    pic: Pic,
    text: Option<&str>,
    size: egui::Vec2,
    primary: bool,
    lit: bool,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let v = ui.visuals();
    let accent = v.selection.bg_fill;
    let (fill, color) = if primary {
        let fill = if r.hovered() {
            accent.gamma_multiply(0.88)
        } else {
            accent
        };
        (fill, crate::theme::on(accent))
    } else {
        let fill = lift(v, if r.hovered() { 0.16 } else { 0.08 });
        (
            fill,
            if lit {
                crate::menu::accent()
            } else {
                v.text_color()
            },
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, v.widgets.inactive.corner_radius, fill);
    match text {
        Some(text) => {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let g = cut_text(p, text.to_string(), font, color, rect.width() - 32.0);
            let left = rect.center().x - (g.size().x + 20.0) / 2.0;
            pic_sized(p, pos2(left + 7.0, rect.center().y), pic, color, 0.85);
            p.galley(
                pos2(left + 20.0, rect.center().y - g.size().y / 2.0),
                g,
                color,
            );
        }
        None => pic_sized(p, rect.center(), pic, color, 0.9),
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A bare icon for the title of the explorer.
fn title_icon(ui: &mut egui::Ui, pic: Pic, tip: &str, lit: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let v = ui.visuals();
    let color = if lit {
        crate::menu::accent()
    } else if r.hovered() {
        v.strong_text_color()
    } else {
        v.weak_text_color()
    };
    pic_sized(ui.painter(), rect.center(), pic, color, 0.9);
    r.on_hover_text(crate::lang::tr(tip))
}

/// Text cut at `to`, in the middle of the row; returns where it ends.
fn put(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> f32 {
    if to - from.x < 10.0 || text.is_empty() {
        return from.x;
    }
    let g = cut_text(painter, text.to_string(), font, color, to - from.x);
    let end = from.x + g.size().x;
    painter.galley(pos2(from.x, from.y - g.size().y / 2.0), g, color);
    end
}

/// The same, ending at `right`; returns where it starts.
fn put_right(
    painter: &egui::Painter,
    right: egui::Pos2,
    min_x: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> f32 {
    let g = painter.layout_no_wrap(text.to_string(), font, color);
    let x = right.x - g.size().x;
    if x < min_x || text.is_empty() {
        return right.x;
    }
    painter.galley(pos2(x, right.y - g.size().y / 2.0), g, color);
    x
}

/// The picture of a protocol and its colour.
fn proto_pic(session: &Session) -> (Pic, Color32) {
    let p = crate::theme::current();
    match session.protocol.as_str() {
        "rdp" => (Pic::Screen, p.info.lerp_to_gamma(p.ok, 0.4)),
        "vnc" => (Pic::Screen, p.info),
        "ftp" | "ftps" => (Pic::Queue, p.warn),
        _ if session.sftp_only => (Pic::Queue, p.warn),
        _ if session.is_ssh() || session.is_local() || session.protocol == "serial" => {
            (Pic::Terminal, p.ok)
        }
        _ => (Pic::Screen, p.info),
    }
}

/// `5m`, `3d`: the time of `dashboard::ago` for a narrow column.
fn short_ago(t: u64) -> String {
    let text = crate::dashboard::ago(t);
    text.strip_suffix(" ago").map_or(text.clone(), String::from)
}

impl App {
    fn look_style(&self) -> u8 {
        self.settings.sessions_look.style.min(COLORED)
    }

    /// The space left and right of what is not a band in the explorer.
    pub(super) fn looks_margin(&self) -> egui::Frame {
        let x = if self.look_style() == EXPLORER {
            self.sessions_theme.theme.panel.margin_x.round() as i8
        } else {
            0
        };
        egui::Frame::new().inner_margin(egui::Margin::symmetric(x, 0))
    }

    /// The tab in use; `All` when it is not offered.
    pub(super) fn looks_tab(&self) -> Tab {
        let look = &self.settings.sessions_look;
        match self.sessions_tab {
            _ if self.look_style() != COLORED => Tab::All,
            Tab::Favorites if !look.show_favorites => Tab::All,
            Tab::Recent if !look.show_recent => Tab::All,
            tab => tab,
        }
    }

    /// The colour of a group: its own, the one of a tag with its name, the one
    /// of the group around it, or one of the theme. `None` in the other looks.
    pub(super) fn lane_color(&self, folder: &str) -> Option<Color32> {
        if self.look_style() != COLORED {
            return None;
        }
        if folder.is_empty() {
            return Some(crate::theme::current().line);
        }
        let mut at = folder;
        loop {
            let own = self
                .store
                .group_styles
                .get(at)
                .and_then(crate::tabcolor::tab_color);
            let name = at.rsplit('/').next().unwrap_or(at).to_uppercase();
            let tag = || crate::config::tag_def(&name).map(|_| crate::config::tag_color(&name));
            if let Some(c) = own.or_else(tag) {
                return Some(c);
            }
            match at.rsplit_once('/') {
                Some((head, _)) => at = head,
                None => break,
            }
        }
        // In the order the groups were made, so a new one changes no other.
        let p = crate::theme::current();
        let colors = [
            p.info,
            p.ok,
            p.warn,
            p.info.lerp_to_gamma(p.ok, 0.5),
            p.error.lerp_to_gamma(p.info, 0.5),
            p.error.lerp_to_gamma(p.warn, 0.5),
        ];
        let n = self
            .store
            .folders
            .iter()
            .filter(|f| !f.contains('/'))
            .position(|f| f == at)
            .unwrap_or(0);
        Some(colors[n % colors.len()])
    }

    fn fold_all(&mut self) {
        let open = self.groups_folded;
        self.groups_folded = !open;
        self.collapse_cmd = Some((open, 4));
    }

    fn fold_tip(&self) -> &'static str {
        if self.groups_folded {
            "Expand all groups"
        } else {
            "Collapse all groups"
        }
    }

    fn new_group(&self, actions: &mut Vec<Action>) {
        // Selected sessions go into the new group.
        let members = self.selected.iter().copied().collect();
        actions.push(Action::NewFolder(String::new(), members));
    }

    /// The buttons in the title of the explorer, from the right.
    pub(super) fn explorer_buttons(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.x = 2.0;
        if self.settings.sessions_look.view == 0
            && title_icon(ui, Pic::Queue, self.fold_tip(), false).clicked()
        {
            self.fold_all();
        }
        if self.settings.sessions_look.show_search {
            let lit = self.proto_filter.is_some() || self.fav_only;
            let r = title_icon(ui, Pic::Filter, "Filter the list", lit);
            let labels = self.proto_labels();
            self.filter_popup(&r, &labels);
        }
        if self.settings.sessions_look.show_quick {
            if title_icon(ui, Pic::FolderPlus, "+ Group", false).clicked() {
                self.new_group(actions);
            }
            if title_icon(ui, Pic::Plus, "+ Session", false).clicked() {
                actions.push(Action::New(String::new()));
            }
        }
    }

    /// The search box and the buttons above the list.
    pub(super) fn looks_top(&mut self, ui: &mut egui::Ui, height: f32, actions: &mut Vec<Action>) {
        let style = self.look_style();
        let look = self.settings.sessions_look.clone();
        let side = vec2(height, height);
        let plus = style == COLORED && look.show_quick;
        if look.show_top && (look.show_search || plus) {
            self.looks_margin().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let tools = style != EXPLORER && look.show_search;
                    let fold = tools && look.view == 0;
                    let buttons = [tools, fold, plus].into_iter().filter(|b| *b).count() as f32;
                    let room = ui.available_width()
                        - (side.x + ui.spacing().item_spacing.x) * buttons
                        - 4.0;
                    if look.show_search {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.filter)
                                .hint_text(format!("🔍 {}", crate::lang::tr("Search sessions…")))
                                .margin(vec2(8.0, 6.0))
                                .min_size(vec2(0.0, height))
                                .desired_width((room - 16.0).max(40.0)),
                        );
                    }
                    if tools {
                        let lit = self.proto_filter.is_some() || self.fav_only;
                        let r = tool(ui, Pic::Filter, None, side, false, lit)
                            .on_hover_text(crate::lang::tr("Filter the list"));
                        let labels = self.proto_labels();
                        self.filter_popup(&r, &labels);
                    }
                    if fold
                        && tool(ui, Pic::Queue, None, side, false, false)
                            .on_hover_text(crate::lang::tr(self.fold_tip()))
                            .clicked()
                    {
                        self.fold_all();
                    }
                    if plus
                        && tool(ui, Pic::Plus, None, side, true, false)
                            .on_hover_text(crate::lang::tr("+ Session"))
                            .clicked()
                    {
                        actions.push(Action::New(String::new()));
                    }
                });
            });
            ui.add_space(2.0);
        }
        if style == CARDS && look.show_top && look.show_quick {
            ui.horizontal(|ui| {
                let width =
                    ((ui.available_width() - ui.spacing().item_spacing.x - 4.0) / 2.0).max(20.0);
                let size = vec2(width.floor(), height);
                let text = crate::lang::tr("Session");
                if tool(ui, Pic::Plus, Some(&text), size, true, false).clicked() {
                    actions.push(Action::New(String::new()));
                }
                let text = crate::lang::tr("Group");
                if tool(ui, Pic::FolderPlus, Some(&text), size, false, false)
                    .on_hover_text(crate::lang::tr("Selected sessions go into the new group"))
                    .clicked()
                {
                    self.new_group(actions);
                }
            });
        }
        if style == COLORED {
            self.looks_tabs(ui, height);
        }
    }

    /// All / Favorites / Recent above the coloured groups.
    fn looks_tabs(&mut self, ui: &mut egui::Ui, height: f32) {
        let look = &self.settings.sessions_look;
        let mut tabs = vec![(Tab::All, "All", self.store.sessions.len())];
        if look.show_favorites {
            let n = self.store.sessions.iter().filter(|s| s.favorite).count();
            tabs.push((Tab::Favorites, "Favorites", n));
        }
        if look.show_recent {
            let n = self.recent_sessions(look.recent_max as usize).len();
            tabs.push((Tab::Recent, "Recent", n));
        }
        if tabs.len() < 2 {
            return;
        }
        let current = self.looks_tab();
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width() - 4.0, height), Sense::hover());
        let v = ui.visuals().clone();
        let radius = v.widgets.inactive.corner_radius;
        ui.painter().rect_filled(rect, radius, v.extreme_bg_color);
        let width = rect.width() / tabs.len() as f32;
        for (n, (tab, name, count)) in tabs.into_iter().enumerate() {
            let cell = Rect::from_min_size(
                rect.min + vec2(width * n as f32, 0.0),
                vec2(width, rect.height()),
            )
            .shrink(3.0);
            let r = ui.interact(cell, ui.scope_id().with(("tab", n)), Sense::click());
            let on = tab == current;
            if on || r.hovered() {
                ui.painter()
                    .rect_filled(cell, radius, lift(&v, if on { 0.22 } else { 0.08 }));
            }
            let color = if on {
                v.strong_text_color()
            } else {
                v.weak_text_color()
            };
            let text = cut_text(
                ui.painter(),
                format!("{} {count}", crate::lang::tr(name)),
                FontId::proportional(12.5),
                color,
                cell.width() - 6.0,
            );
            let at = cell.center() - text.size() / 2.0;
            ui.painter().galley(at, text, color);
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.sessions_tab = tab;
            }
        }
    }

    /// Every tag with the number of its hosts.
    fn tag_counts(&self) -> BTreeMap<String, usize> {
        let mut tags = BTreeMap::new();
        for tag in self.store.sessions.iter().flat_map(Session::tag_list) {
            *tags.entry(tag).or_insert(0) += 1;
        }
        tags
    }

    /// Round chips of the tags; a click filters by one.
    fn tag_pills(&mut self, ui: &mut egui::Ui, counts: bool) {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        ui.horizontal_wrapped(|ui| {
            for (tag, n) in self.tag_counts() {
                let on = self.tag_filter.as_deref() == Some(tag.as_str());
                let own = crate::config::tag_color(&tag);
                let v = ui.visuals();
                let color = if on {
                    crate::theme::on(own)
                } else {
                    v.text_color()
                };
                let text = if counts {
                    format!("{tag} {n}")
                } else {
                    tag.clone()
                };
                let width = ui.max_rect().width() - 16.0;
                let font = FontId::proportional(self.sessions_theme.theme.tags.font + 1.0);
                let g = cut_text(ui.painter(), text, font, color, width);
                let (rect, r) = ui.allocate_exact_size(g.size() + vec2(16.0, 6.0), Sense::click());
                let fill = if on {
                    own
                } else {
                    lift(ui.visuals(), if r.hovered() { 0.2 } else { 0.1 })
                };
                ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
                ui.painter().galley(rect.min + vec2(8.0, 3.0), g, color);
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.tag_filter = (!on).then_some(tag);
                }
            }
        });
    }

    /// The line at the bottom: how many hosts are connected, or the tags.
    pub(super) fn looks_footer(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let style = self.look_style();
        let look = &self.settings.sessions_look;
        let tags = look.tag_row && self.store.sessions.iter().any(|s| !s.tag_list().is_empty());
        let group = look.show_quick && look.show_top;
        if style == CLASSIC || style == CARDS || (style == COLORED && !tags && !group) {
            return;
        }
        let x = if style == EXPLORER { 10 } else { 2 };
        egui::Panel::bottom("sessions look footer")
            .resizable(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(x, 6)))
            .show(ui, |ui| {
                if style == EXPLORER {
                    let open = self
                        .store
                        .sessions
                        .iter()
                        .filter(|s| {
                            self.tabs.iter().any(|t| {
                                t.session.name == s.name
                                    && t.session.host == s.host
                                    && t.is_running()
                            })
                        })
                        .count();
                    let all = self.store.sessions.len();
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                        let color = if open > 0 {
                            crate::theme::ok()
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        ui.painter().circle_filled(rect.center(), 3.5, color);
                        let small = |text: String| egui::RichText::new(text).small().weak();
                        ui.label(small(crate::lang::msg(&format!("{open} connected"))));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(small(crate::lang::msg(&format!(
                                    "{all} sessions"
                                ))))
                                .truncate(),
                            );
                        });
                    });
                    return;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if group {
                        let text = crate::lang::tr("Group");
                        let font = egui::TextStyle::Button.resolve(ui.style());
                        let width = ui
                            .painter()
                            .layout_no_wrap(text.clone(), font, Color32::WHITE)
                            .size()
                            .x
                            + 34.0;
                        if tool(
                            ui,
                            Pic::FolderPlus,
                            Some(&text),
                            vec2(width, 22.0),
                            false,
                            false,
                        )
                        .on_hover_text(crate::lang::tr("Selected sessions go into the new group"))
                        .clicked()
                        {
                            self.new_group(actions);
                        }
                    }
                    if tags {
                        let size = vec2(ui.available_width(), 0.0);
                        ui.allocate_ui_with_layout(
                            size,
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                // Many tags scroll, so the list keeps its room.
                                egui::ScrollArea::vertical()
                                    .id_salt("footer tags")
                                    .max_height(72.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| self.tag_pills(ui, false));
                            },
                        );
                    }
                });
            });
    }

    /// The title of a part of the list; returns whether it is open.
    fn looks_section(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        title: &str,
        pic: Pic,
        count: usize,
    ) -> bool {
        let id = ui.make_persistent_id(("section open", key));
        let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
        let explorer = self.look_style() == EXPLORER;
        let size = self.settings.list_font_size;
        if !explorer {
            ui.add_space(6.0);
        }
        let (rect, r) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                size + if explorer { 10.0 } else { 14.0 },
            ),
            Sense::click(),
        );
        let v = ui.visuals();
        let p = ui.painter();
        let mid = rect.center().y;
        let weak = v.weak_text_color();
        let text = self
            .sessions_theme
            .theme
            .section
            .color
            .unwrap_or(v.text_color());
        let mut x = rect.left() + 24.0;
        let title = crate::lang::tr(title);
        let (title, font) = if explorer {
            p.rect_filled(rect, 0.0, lift(v, if r.hovered() { 0.11 } else { 0.06 }));
            p.hline(
                rect.x_range(),
                rect.top() + 0.5,
                v.widgets.noninteractive.bg_stroke,
            );
            (title.to_uppercase(), FontId::proportional(size - 2.0))
        } else {
            pic_sized(p, pos2(x + 7.0, mid), pic, crate::menu::accent(), 0.95);
            x += 22.0;
            (title, FontId::proportional(size))
        };
        arrow(p, pos2(rect.left() + 12.0, mid), open, weak);
        let end = put_right(
            p,
            pos2(rect.right() - 8.0, mid),
            x,
            &count.to_string(),
            FontId::proportional(size - 2.0),
            weak,
        );
        put(p, pos2(x, mid), end - 6.0, &title, font, text);
        if r.clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
        open
    }

    /// Runs `add` inside a part: the explorer steps in a little.
    fn looks_body(&mut self, ui: &mut egui::Ui, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let left = if self.look_style() == EXPLORER { 8 } else { 0 };
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left,
                ..Default::default()
            })
            .show(ui, |ui| add(self, ui));
    }

    /// The favorites and the hosts, as a tree, a list or a table.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn looks_list(
        &mut self,
        ui: &mut egui::Ui,
        favorites: &[usize],
        folders: &[String],
        visible: &HashSet<usize>,
        filtering: bool,
        order: &mut Vec<usize>,
        actions: &mut Vec<Action>,
    ) {
        let style = self.look_style();
        let view = self.settings.sessions_look.view;
        if !favorites.is_empty()
            && self.looks_section(ui, "favorites", "Favorites", Pic::Star, favorites.len())
        {
            self.looks_body(ui, |app, ui| {
                // Two small cards side by side, when there is room.
                let columns = if style == CARDS && ui.available_width() >= 210.0 {
                    2
                } else {
                    1
                };
                let place = Place {
                    mini: style == CARDS,
                    ..Default::default()
                };
                for pair in favorites.chunks(columns) {
                    let mut row = |ui: &mut egui::Ui, i: usize| {
                        ui.push_id(("favorite", i), |ui| {
                            app.session_row(ui, i, folders, place, actions)
                        });
                    };
                    if columns == 1 {
                        row(ui, pair[0]);
                        continue;
                    }
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.columns(columns, |uis| {
                        for (ui, &i) in uis.iter_mut().zip(pair) {
                            row(ui, i);
                        }
                    });
                }
            });
        }
        if self.looks_tab() == Tab::Recent {
            // The last ones first; groups would hide that order.
            let recent = self.recent_sessions(self.settings.sessions_look.recent_max as usize);
            for (i, _) in recent.into_iter().filter(|(i, _)| visible.contains(i)) {
                order.push(i);
                let place = Place {
                    lane: self.lane_color(&self.store.sessions[i].folder),
                    ..Default::default()
                };
                self.session_row(ui, i, folders, place, actions);
            }
        } else if view != 0 {
            if style == EXPLORER
                && !self.looks_section(ui, "hosts", "Sessions", Pic::Terminal, visible.len())
            {
                return;
            }
            self.flat(ui, folders, visible, order, actions);
        } else if style == EXPLORER {
            let groups = folders
                .iter()
                .filter(|f| !f.contains('/'))
                .filter(|f| *f != "History" || self.settings.sessions_look.show_history)
                .count();
            if self.looks_section(ui, "groups", "Groups", Pic::Folder, groups) {
                self.looks_body(ui, |app, ui| {
                    app.tree(ui, "", folders, visible, filtering, order, actions)
                });
            }
        } else {
            if style == COLORED {
                self.table_header(ui);
                ui.add_space(4.0);
            }
            self.tree(ui, "", folders, visible, filtering, order, actions);
        }
    }

    /// The header of a group and, when it is open, what is inside.
    pub(super) fn looks_group(
        &mut self,
        ui: &mut egui::Ui,
        group: GroupRow,
        folders: &[String],
        visible: &HashSet<usize>,
        order: &mut Vec<usize>,
        actions: &mut Vec<Action>,
    ) {
        let GroupRow {
            folder,
            siblings,
            color,
            count,
            mut state,
            filtering,
        } = group;
        let style = self.look_style();
        let look = self.settings.sessions_look.clone();
        let size = self.settings.list_font_size;
        let depth = folder.matches('/').count();
        let id = state.id();
        let open = filtering || state.is_open();
        if depth == 0 && style != EXPLORER {
            ui.add_space(6.0);
        }
        let height = match style {
            EXPLORER => row_height(&look, size, Place::default()),
            _ => size + 14.0,
        };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let header = r.clone();
        let lane = self.lane_color(folder);
        let v = ui.visuals().clone();
        let p = ui.painter().clone();
        let mid = rect.center().y;
        let mut x = rect.left();
        // Rows of a card or a lane start 3 points in (see `session_row`).
        let shown = rect.shrink2(vec2(look.row_margin + 3.0, 0.0));
        let full = Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
        if let Some(c) = lane {
            let round = look.group_radius.round().clamp(0.0, 30.0) as u8;
            let below = if open { 0 } else { round };
            let top = if depth == 0 { round } else { 0 };
            let corner = CornerRadius {
                nw: top,
                ne: top,
                sw: if depth == 0 { below } else { 0 },
                se: if depth == 0 { below } else { 0 },
            };
            let tint = look.group_tint + if r.hovered() { 0.08 } else { 0.0 };
            p.rect_filled(shown, corner, v.panel_fill.lerp_to_gamma(c, tint));
            let bar = Rect::from_min_size(shown.min, vec2(4.0, shown.height()));
            p.rect_filled(
                bar,
                CornerRadius {
                    ne: 0,
                    se: 0,
                    ..corner
                },
                c,
            );
            x = shown.left() + 4.0;
        } else if r.hovered() {
            let (r, round) = if style == EXPLORER {
                (full, 0.0)
            } else {
                (rect, look.row_radius)
            };
            p.rect_filled(r, round, lift(&v, 0.08));
        }
        if style != EXPLORER {
            x += depth as f32 * 12.0;
        }
        arrow(&p, pos2(x + 12.0, mid), open, v.weak_text_color());
        x += 24.0;
        let chosen = self.store.icons.get(folder).map(|t| Look::parse(t));
        // The coloured groups need no folder, only an icon somebody chose.
        if look.group_icons && (style != COLORED || chosen.is_some()) {
            let side = size + 2.0;
            let at = Rect::from_min_size(pos2(x, mid - side / 2.0), vec2(side, side));
            match &chosen {
                Some(icon) => {
                    // A child of its own: it must not move the list.
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                    icon.show(&mut child, &icons::dir_of(&self.path), side);
                }
                None => {
                    let tint = color.unwrap_or(crate::menu::accent());
                    match crate::kindicon::kind_for_group(folder) {
                        "folder" => pic_sized(&p, at.center(), Pic::Folder, tint, 0.95),
                        kind => crate::kindicon::draw(ui, at, kind, tint),
                    }
                }
            }
            x = at.right() + 7.0;
        }
        let mut end = shown.right() - 8.0;
        if look.show_counts {
            let weak = self
                .sessions_theme
                .theme
                .group
                .count_color
                .unwrap_or(v.weak_text_color());
            end = put_right(
                &p,
                pos2(end, mid),
                x,
                &count.to_string(),
                FontId::proportional(size - 2.0),
                weak,
            );
        }
        let name = folder.rsplit('/').next().unwrap_or(folder);
        let text = match color {
            Some(c) if style != COLORED => c,
            _ => v.text_color(),
        };
        put(
            &p,
            pos2(x, mid),
            end - 6.0,
            name,
            FontId::proportional(size),
            text,
        );
        if r.clicked() && !filtering {
            state.toggle(ui);
            state.store(ui.ctx());
            let open_now = state.is_open();
            if open_now && look.auto_collapse {
                for other in siblings.iter().filter(|o| *o != folder) {
                    let oid = ui.make_persistent_id(("folder", other));
                    let mut st = CollapsingState::load_with_default_open(ui.ctx(), oid, true);
                    st.set_open(false);
                    st.store(ui.ctx());
                    self.note_group(other, false);
                }
            }
            self.note_group(folder, open_now);
            ui.ctx().request_repaint();
        }
        if look.drag_drop && drop_target(ui, &r) {
            let moved = self.selected.iter().copied().collect();
            actions.push(Action::Move(moved, folder.clone()));
        }
        r.context_menu(|ui| self.group_menu(ui, folder, actions));
        if style == CARDS {
            ui.add_space(2.0);
        }
        let body = |ui: &mut egui::Ui| {
            self.tree(ui, folder, folders, visible, filtering, order, actions);
        };
        let indented = style == EXPLORER || (style == CARDS && depth > 0);
        // With a filter a group is open, whatever is remembered about it.
        match (filtering, indented) {
            (true, true) => {
                ui.indent(id, body);
            }
            (true, false) => {
                ui.scope(body);
            }
            (false, true) => {
                state.show_body_indented(&header, ui, body);
            }
            (false, false) => {
                state.show_body_unindented(ui, body);
            }
        }
    }

    /// The tags and the recent sessions below the hosts.
    pub(super) fn looks_sections(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let style = self.look_style();
        if style == COLORED {
            // They are tabs and chips there.
            return;
        }
        let tags = self.tag_counts();
        if self.settings.sessions_look.tag_row
            && !tags.is_empty()
            && self.looks_section(ui, "tags", "Tags", Pic::Tag, tags.len())
        {
            self.looks_body(ui, |app, ui| {
                if style == CARDS {
                    ui.add_space(3.0);
                    ui.scope(|ui| app.tag_pills(ui, true));
                    ui.add_space(3.0);
                    return;
                }
                for (tag, n) in tags {
                    let on = app.tag_filter.as_deref() == Some(tag.as_str());
                    let color = crate::config::tag_color(&tag);
                    if app
                        .looks_line(ui, Pic::Tag, color, &tag, &n.to_string(), on)
                        .clicked()
                    {
                        app.tag_filter = (!on).then_some(tag);
                    }
                }
            });
        }
        if !self.settings.sessions_look.show_recent {
            return;
        }
        let recent = self.recent_sessions(self.settings.sessions_look.recent_max as usize);
        if !recent.is_empty()
            && self.looks_section(ui, "recent", "Recent sessions", Pic::Clock, recent.len())
        {
            self.looks_body(ui, |app, ui| {
                let weak = ui.visuals().weak_text_color();
                for (i, t) in recent {
                    let session = app.store.sessions[i].clone();
                    let when = crate::dashboard::ago(t);
                    if app
                        .looks_line(ui, Pic::Clock, weak, &session.name, &when, false)
                        .on_hover_text(format!(
                            "{} — {}",
                            session.name,
                            crate::lang::tr("click to connect")
                        ))
                        .clicked()
                    {
                        actions.push(Action::Connect(vec![session]));
                    }
                }
            });
        }
    }

    /// A plain line of the list: a picture, a text and a note at the right.
    fn looks_line(
        &self,
        ui: &mut egui::Ui,
        pic: Pic,
        color: Color32,
        text: &str,
        note: &str,
        on: bool,
    ) -> egui::Response {
        let th = &self.sessions_theme.theme;
        let size = self.settings.list_font_size;
        let height = th.recent.row_height.max(size + 7.0);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let v = ui.visuals();
        let p = ui.painter();
        let (band, round) = if self.look_style() == EXPLORER {
            let x = ui.clip_rect().x_range();
            (Rect::from_x_y_ranges(x, rect.y_range()), 0.0)
        } else {
            (rect, th.recent.radius)
        };
        if on {
            let fill = v.panel_fill.lerp_to_gamma(v.selection.bg_fill, 0.2);
            p.rect_filled(band, round, fill);
        } else if r.hovered() {
            p.rect_filled(band, round, th.row.hover_fill.unwrap_or(lift(v, 0.08)));
        }
        let mid = rect.center().y;
        pic_sized(p, pos2(rect.left() + 17.0, mid), pic, color, 0.85);
        let x = rect.left() + 32.0;
        let end = put_right(
            p,
            pos2(rect.right() - 8.0, mid),
            x + 30.0,
            note,
            FontId::proportional(size - 2.0),
            v.weak_text_color(),
        );
        put(
            p,
            pos2(x, mid),
            end - 6.0,
            text,
            FontId::proportional(size),
            v.text_color(),
        );
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// Draws a host row in one of the looks.
    pub(super) fn looks_row(&self, ui: &egui::Ui, rect: Rect, session: &Session, row: RowState) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let style = self.look_style();
        let look = &self.settings.sessions_look;
        let th = &self.sessions_theme.theme;
        let size = self.settings.list_font_size;
        let v = ui.visuals();
        let p = ui.painter();
        let accent = v.selection.bg_fill;
        let Place { lane, last, mini } = row.place;
        let mid = rect.center().y;

        // The background.
        let band = if style == EXPLORER {
            Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range())
        } else {
            rect
        };
        let corner = match style {
            CARDS => CornerRadius::same(look.row_radius.round().clamp(0.0, 30.0) as u8),
            COLORED if last => {
                let round = look.group_radius.round().clamp(0.0, 30.0) as u8;
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: round,
                    se: round,
                }
            }
            _ => CornerRadius::ZERO,
        };
        let base = match style {
            EXPLORER => v.extreme_bg_color,
            COLORED => v.panel_fill.lerp_to_gamma(v.extreme_bg_color, 0.5),
            _ => lift(v, 0.05),
        };
        let fill = if row.selected {
            th.row
                .selected_fill
                .unwrap_or(base.lerp_to_gamma(accent, 0.2))
        } else if row.hover {
            th.row
                .hover_fill
                .unwrap_or(base.lerp_to_gamma(v.text_color(), 0.07))
        } else if look.row_bg_on {
            let [r, g, b, a] = look.row_bg;
            Color32::from_rgba_unmultiplied(r, g, b, a)
        } else {
            base
        };
        if style != EXPLORER || row.selected || row.hover || look.row_bg_on {
            p.rect_filled(band, corner, fill);
        }
        let line = v.widgets.noninteractive.bg_stroke.color;
        if look.prod_highlight && session.has_prod_tag() {
            let red = if look.prod_color_on {
                let [r, g, b] = look.prod_color;
                Color32::from_rgb(r, g, b)
            } else {
                crate::config::tag_color("PROD")
            };
            p.rect_filled(band, corner, red.gamma_multiply(0.18));
            p.rect_stroke(
                band,
                corner,
                Stroke::new(1.0, red.gamma_multiply(0.8)),
                StrokeKind::Inside,
            );
        } else if mini {
            p.rect_stroke(band, corner, Stroke::new(1.0, line), StrokeKind::Inside);
        }
        if row.selected && style == CARDS {
            p.rect_stroke(band, corner, Stroke::new(1.0, accent), StrokeKind::Inside);
        }
        if row.selected && style == EXPLORER {
            let bar = Rect::from_min_size(band.min, vec2(3.0, band.height()));
            p.rect_filled(bar, 0.0, accent);
        }
        let mut left = rect.left();
        if let Some(c) = lane {
            p.hline(
                rect.x_range(),
                rect.top(),
                Stroke::new(1.0, line.gamma_multiply(0.6)),
            );
            let bar = Rect::from_min_size(rect.min, vec2(4.0, rect.height()));
            p.rect_filled(
                bar,
                CornerRadius {
                    sw: corner.sw,
                    ..CornerRadius::ZERO
                },
                c,
            );
            left += 4.0;
        }
        if look.color_stripe
            && !session.style.is_empty()
            && let Some(c) = crate::tabcolor::tab_color(&self.store.style_of(session))
        {
            let stripe = vec2(th.row.stripe_width, rect.height() - 8.0);
            let bar = Rect::from_min_size(pos2(left + 1.0, rect.top() + 4.0), stripe);
            p.rect_filled(bar, th.row.stripe_width / 2.0, c);
        }

        // What is written on it.
        let mut text = if row.selected {
            th.row.selected_text.unwrap_or(v.text_color())
        } else {
            th.row.name_color.unwrap_or(v.text_color())
        };
        if row.selected && style == COLORED && th.row.selected_text.is_none() {
            text = crate::menu::accent();
        }
        let weak = th.row.host_color.unwrap_or(
            v.weak_text_color()
                .lerp_to_gamma(v.text_color(), if row.selected { 0.45 } else { 0.2 }),
        );
        // The buttons and the ⋮ come over the right end under the pointer.
        let right = rect.right()
            - if !row.hover {
                8.0
            } else if row.buttons {
                96.0
            } else {
                22.0
            };
        let name_font = FontId::proportional(size);
        let small = FontId::proportional(look.host_font);
        let dot = |c: egui::Pos2| {
            if !self.settings.host_status {
            } else if row.open {
                let color = th.row.dot_open.unwrap_or(crate::theme::ok());
                p.circle_filled(c, th.row.dot_size, color);
            } else {
                p.circle_stroke(c, th.row.dot_closed_size, Stroke::new(1.2, weak));
            }
        };
        let name = |from: egui::Pos2, to: f32| {
            let star = look.show_star && session.favorite && !mini;
            let room = if star { size + 3.0 } else { 0.0 };
            let end = put(p, from, to - room, &session.name, name_font.clone(), text);
            if !star || end <= from.x {
                return end;
            }
            p.text(
                pos2(end + 3.0, from.y),
                egui::Align2::LEFT_CENTER,
                "★",
                FontId::proportional(size - 1.0),
                th.row.star_color.unwrap_or(crate::theme::warn()),
            );
            end + 3.0 + size
        };
        let plain = if session.is_local() {
            String::new()
        } else {
            shown_address(session, look.ip_format)
        };
        let address = if !look.show_address {
            String::new()
        } else if let Some(c) = (row.open && look.show_cipher)
            .then(|| {
                crate::ssh::negotiated_cipher(session, false)
                    .or_else(|| crate::ssh::negotiated_cipher(session, true))
            })
            .flatten()
        {
            format!("{plain} · {}", crate::ssh::cipher_short(&c))
        } else {
            plain.clone()
        };
        let tags = self.settings.tag_cfg.badge_in_tree && !session.tag_list().is_empty();
        let icon = look.proto_badge || look.show_os_icon;

        if mini {
            let x = left + 10.0;
            let high = mid - look.host_font / 2.0 - 1.0;
            let low = mid + size / 2.0 + 1.0;
            let dot_x = right - 4.0;
            dot(pos2(dot_x, high));
            name(pos2(x, high), dot_x - 8.0);
            put(p, pos2(x, low), right, &address, small, weak);
            return;
        }
        if look.view == 2 || (style == COLORED && look.view == 0) {
            dot(pos2(rect.left() + 13.0, mid));
            for (column, from, to) in table_columns(rect, style) {
                let to = to.min(right);
                let cell = match column {
                    Column::Name => {
                        let end = name(pos2(from, mid), to);
                        if tags {
                            // Only the tags that fit before the next column.
                            let cell = Rect::from_x_y_ranges(from..=to, rect.y_range());
                            draw_tags(p, session, end + 5.0, cell, -40.0, size);
                        }
                        continue;
                    }
                    Column::Address => plain.clone(),
                    Column::Group => session.folder.clone(),
                    Column::Type => self.proto_label(session),
                    Column::Last => self
                        .settings
                        .last_connected
                        .get(&session.name)
                        .map(|&t| short_ago(t))
                        .unwrap_or_default(),
                };
                put(
                    p,
                    pos2(from, mid),
                    to,
                    &cell,
                    FontId::proportional(size - 1.0),
                    weak,
                );
            }
            return;
        }
        match style {
            CARDS if look.view == 0 => {
                let side = (rect.height() - 12.0).clamp(18.0, 34.0);
                let tile =
                    Rect::from_min_size(pos2(left + 7.0, mid - side / 2.0), vec2(side, side));
                p.rect_filled(tile, 6.0, v.extreme_bg_color);
                let (pic, _) = proto_pic(session);
                pic_sized(p, tile.center(), pic, v.text_color(), 0.85);
                if self.settings.host_status {
                    // A ring in the colour of the card keeps the dot readable.
                    let c = tile.right_bottom() - vec2(1.5, 1.5);
                    p.circle_filled(c, 5.5, fill);
                    if row.open {
                        dot(c);
                    } else {
                        p.circle_filled(c, 3.5, weak.gamma_multiply(0.6));
                    }
                }
                let x = tile.right() + 9.0;
                let mut end = right;
                if look.proto_badge && !row.hover {
                    let label = self.proto_label(session);
                    let font = FontId::proportional(size - 2.5);
                    end = put_right(p, pos2(right, mid), x + 50.0, &label, font, weak) - 6.0;
                }
                if address.is_empty() && !tags {
                    name(pos2(x, mid), end);
                    return;
                }
                let high = mid - look.host_font / 2.0 - 1.0;
                let low = mid + size / 2.0 + 1.0;
                name(pos2(x, high), end);
                let after = put(p, pos2(x, low), end, &address, small, weak);
                if tags {
                    let gap = if after > x { 6.0 } else { 0.0 };
                    let cell = Rect::from_x_y_ranges(x..=end, low - 8.0..=low + 8.0);
                    draw_tags(p, session, after + gap, cell, -40.0, size - 1.5);
                }
            }
            EXPLORER => {
                let mut x = left + 10.0;
                if icon {
                    let (pic, color) = proto_pic(session);
                    pic_sized(p, pos2(x + 7.0, mid), pic, color, 0.8);
                    x += 20.0;
                }
                let mut end = right;
                if self.settings.host_status {
                    dot(pos2(right - 4.0, mid));
                    end -= 14.0;
                }
                if tags && !row.hover {
                    end = draw_tags_right(p, session, end, rect, size, x + 70.0, true) - 4.0;
                }
                let after = name(pos2(x, mid), end);
                if end - after > 50.0 {
                    put(p, pos2(after + 7.0, mid), end, &address, small, weak);
                }
            }
            _ => {
                // The compact list, as cards or coloured.
                let mut x = left + 12.0;
                let mut end = right;
                if look.dot_right {
                    dot(pos2(right - 4.0, mid));
                    end -= 14.0;
                } else if self.settings.host_status {
                    dot(pos2(x, mid));
                    x += 11.0;
                }
                if icon {
                    let (pic, _) = proto_pic(session);
                    pic_sized(p, pos2(x + 6.0, mid), pic, weak, 0.75);
                    x += 18.0;
                }
                if tags && !row.hover {
                    end = draw_tags_right(p, session, end, rect, size, x + 70.0, true) - 4.0;
                }
                let after = name(pos2(x, mid), end);
                if !row.hover {
                    put_right(p, pos2(end, mid), after + 10.0, &address, small, weak);
                }
            }
        }
    }
}
