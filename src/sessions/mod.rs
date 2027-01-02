//! The Session Manager (the Sessions panel): its frame, group tree, filter,
//! mouse selection and drag and drop. Its look comes from `sessions_theme.toml`
//! (see `theme`).

use std::collections::HashSet;

use eframe::egui::{self, Color32, Sense, Stroke, StrokeKind, collapsing_header::CollapsingState};

use crate::app::{Action, App};
use crate::icons::{self, Look};

pub mod hub;
mod looks;
pub use looks::Tab;
pub mod theme;

/// Marks a drag of the selected sessions.
struct Dragged;

/// Panel colour pushed towards the text colour: works in dark and light themes.
fn lift(v: &egui::Visuals, amount: f32) -> Color32 {
    v.panel_fill.lerp_to_gamma(v.text_color(), amount)
}

fn drop_target(ui: &egui::Ui, response: &egui::Response) -> bool {
    if response.dnd_hover_payload::<Dragged>().is_some() {
        let stroke = Stroke::new(1.5, ui.visuals().selection.stroke.color);
        ui.painter()
            .rect_stroke(response.rect, 3.0, stroke, StrokeKind::Inside);
    }
    response.dnd_release_payload::<Dragged>().is_some()
}

/// The tag chips of a host row from `x` on: thin outline; returns where the next thing starts.
fn draw_tags(
    painter: &egui::Painter,
    session: &crate::config::Session,
    mut x: f32,
    rect: egui::Rect,
    room: f32,
    size: f32,
) -> f32 {
    for tag in session.tag_list() {
        let look = crate::config::tag_look(&tag, false);
        let c = look.border.gamma_multiply(look.opacity);
        let g = painter.layout_no_wrap(
            tag,
            egui::FontId::proportional((look.font * size / 14.0).max(7.0)),
            c,
        );
        let r = egui::Rect::from_min_size(
            egui::pos2(x, rect.center().y - g.size().y / 2.0 - 1.0),
            g.size() + egui::vec2(8.0, 2.0),
        );
        if r.right() > rect.right() - room - 40.0 {
            break;
        }
        if let Some(f) = look.fill {
            painter.rect_filled(r, 4.0, f.gamma_multiply(look.opacity));
        }
        painter.rect_stroke(r, 4.0, Stroke::new(1.0, c), egui::StrokeKind::Inside);
        painter.galley(r.min + egui::vec2(4.0, 1.0), g, c);
        x = r.right() + 5.0;
    }
    x
}

/// Tags in a column at the right edge, left edge not before `min_x`. Returns
/// the left edge of what was (or would be) drawn; `right` when nothing fits.
fn draw_tags_right(
    painter: &egui::Painter,
    session: &crate::config::Session,
    right: f32,
    rect: egui::Rect,
    size: f32,
    min_x: f32,
    paint: bool,
) -> f32 {
    let mut items = Vec::new();
    let mut total = 0.0;
    for tag in session.tag_list() {
        let look = crate::config::tag_look(&tag, false);
        let c = look.border.gamma_multiply(look.opacity);
        let g = painter.layout_no_wrap(
            tag,
            egui::FontId::proportional((look.font * size / 14.0).max(7.0)),
            c,
        );
        let w = g.size().x + 8.0;
        if right - total - w < min_x {
            break;
        }
        total += w + 5.0;
        items.push((g, look, c, w));
    }
    let mut x = right - total + 5.0;
    let left = x;
    if paint {
        for (g, look, c, w) in items {
            let r = egui::Rect::from_min_size(
                egui::pos2(x, rect.center().y - g.size().y / 2.0 - 1.0),
                egui::vec2(w, g.size().y + 2.0),
            );
            if let Some(f) = look.fill {
                painter.rect_filled(r, 4.0, f.gamma_multiply(look.opacity));
            }
            painter.rect_stroke(r, 4.0, Stroke::new(1.0, c), egui::StrokeKind::Inside);
            painter.galley(r.min + egui::vec2(4.0, 1.0), g, c);
            x = r.right() + 5.0;
        }
    }
    if total == 0.0 { right } else { left }
}

/// Where a row stands, for the looks that care.
#[derive(Clone, Copy, Default)]
struct Place {
    /// The colour of the group (only in the coloured groups).
    lane: Option<Color32>,
    /// The last row of its group.
    last: bool,
    /// One of the small cards side by side.
    mini: bool,
}

/// The address of a host in the chosen form (`SessionsLook::ip_format`).
fn shown_address(session: &crate::config::Session, format: u8) -> String {
    match format {
        0 => session.host.clone(),
        1 if !session.user.is_empty() => format!("{}@{}", session.user, session.host),
        1 => session.host.clone(),
        _ if !session.user.is_empty() => {
            format!("{}@{}:{}", session.user, session.host, session.port)
        }
        _ => format!("{}:{}", session.host, session.port),
    }
}

/// The names of the views of the panel, by `SessionsLook::view`.
pub const VIEWS: [&str; 3] = ["Tree", "Compact list", "Table"];

/// The looks of the panel, by `SessionsLook::style`; any of them goes with any view.
pub const STYLES: [&str; 4] = ["Classic", "Cards", "Explorer", "Colored groups"];
pub const CLASSIC: u8 = 0;
pub const CARDS: u8 = 1;
pub const EXPLORER: u8 = 2;
pub const COLORED: u8 = 3;

/// Text on one line, cut with "…" at `width`.
fn cut_text(
    painter: &egui::Painter,
    text: String,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

/// A column of the table.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Name,
    Address,
    Group,
    Type,
    Last,
}

/// The columns of the table that fit in a row, from the status dot to the ⋮
/// button: the coloured groups show the group by its colour, the others by name.
fn table_columns(row: egui::Rect, style: u8) -> Vec<(Column, f32, f32)> {
    use Column::*;
    let (left, right) = (row.left() + 22.0, row.right() - 20.0);
    let width = (right - left).max(0.0);
    let parts: &[(Column, f32)] = match style {
        COLORED if width >= 300.0 => &[(Name, 0.38), (Address, 0.32), (Type, 0.14), (Last, 0.16)],
        COLORED if width >= 230.0 => &[(Name, 0.44), (Address, 0.38), (Type, 0.18)],
        _ if style != COLORED && width >= 250.0 => &[(Name, 0.44), (Address, 0.32), (Group, 0.24)],
        _ => &[(Name, 0.58), (Address, 0.42)],
    };
    let mut x = left;
    parts
        .iter()
        .map(|(column, p)| {
            let from = x;
            x += width * p;
            (*column, from, x - 6.0)
        })
        .collect()
}

/// A small label such as `RDP` or `SSH` in a thin frame, at `x`; returns the
/// next free x.
fn draw_badge(
    painter: &egui::Painter,
    x: f32,
    rect: egui::Rect,
    label: &str,
    color: Color32,
    th: &theme::Row,
) -> f32 {
    let g = painter.layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(th.badge_font),
        color,
    );
    let r = egui::Rect::from_min_size(
        egui::pos2(x, rect.center().y - g.size().y / 2.0 - 1.5),
        g.size() + egui::vec2(8.0, 3.0),
    );
    painter.rect_stroke(
        r,
        th.badge_radius,
        Stroke::new(1.0, color.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    painter.galley(r.min + egui::vec2(4.0, 1.5), g, color);
    r.right() + 5.0
}

/// A section title with an arrow and a thin line: `▼ FAVORITES`. Returns
/// whether the section is open; a click on the title folds it.
fn section(ui: &mut egui::Ui, key: &str, title: &str, th: &theme::Section) -> bool {
    let id = ui.make_persistent_id(("section open", key));
    let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    ui.add_space(th.space_above);
    ui.horizontal(|ui| {
        let arrow = if !th.arrows {
            String::new()
        } else if open {
            "▼ ".into()
        } else {
            "▶ ".into()
        };
        let mut text = egui::RichText::new(format!("{arrow}{title}")).color(
            th.color
                .unwrap_or_else(|| ui.visuals().text_color().gamma_multiply(th.dim)),
        );
        if th.strong {
            text = text.strong();
        }
        let head = ui.add(
            egui::Label::new(text)
                .selectable(false)
                .sense(Sense::click()),
        );
        if head.clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
        if th.line {
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), Sense::hover());
            ui.painter().line_segment(
                [rect.left_center(), rect.right_center()],
                Stroke::new(
                    1.0,
                    th.line_color
                        .unwrap_or(ui.visuals().widgets.noninteractive.bg_stroke.color),
                ),
            );
        }
    });
    ui.add_space(th.space_below);
    open
}

impl App {
    /// The pinned Sessions panel: its frame, title, list and the strip at its edge.
    pub fn sessions_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let right = self.settings.manager_right;
        let side_panel = |id: &str| {
            if right {
                egui::Panel::right(id)
            } else {
                egui::Panel::left(id)
            }
        };
        let th = self.sessions_theme.theme.panel.clone();
        let visuals = ui.visuals().clone();
        // A little apart from the panels around it.
        let explorer = self.settings.sessions_look.style == EXPLORER;
        let fill = th.fill.unwrap_or_else(|| {
            if explorer {
                return visuals.extreme_bg_color;
            }
            visuals
                .panel_fill
                .lerp_to_gamma(visuals.faint_bg_color, 0.6)
        });
        // The width is ours, not egui's: the panel is exactly this wide and
        // the handle at its inner edge drags it, so the content can never
        // push it wider and it shrinks again when dragged back.
        let max_width = (ui.available_width() * 0.6).clamp(th.min_width, th.max_width);
        let width = self
            .settings
            .sessions_look
            .width
            .clamp(th.min_width, max_width);
        side_panel("sessions")
            .resizable(false)
            .exact_size(width)
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::symmetric(
                        // The bands of the explorer go from edge to edge.
                        if explorer {
                            0
                        } else {
                            th.margin_x.round() as i8
                        },
                        th.margin_y.round() as i8,
                    )),
            )
            .show(ui, |ui| {
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                if self.settings.sessions_look.show_top {
                    if explorer {
                        self.looks_margin()
                            .show(ui, |ui| self.manager_title(ui, actions));
                    } else {
                        self.manager_title(ui, actions);
                    }
                }
                self.manager(ui, actions);
            });
        side_panel("sessions handle")
            .exact_size(10.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(fill))
            .show(ui, |ui| self.manager_handle(ui, max_width, th.min_width));
    }

    /// The title bar of the Session Manager with its pin and close buttons.
    fn manager_title(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let title = crate::lang::tr("Sessions");
            let size = self.sessions_theme.theme.panel.title_size;
            let explorer = self.settings.sessions_look.style == EXPLORER;
            ui.label(if explorer {
                egui::RichText::new(title.to_uppercase())
                    .size(size - 3.0)
                    .weak()
            } else {
                egui::RichText::new(title).size(size).strong()
            });
            // The explorer has the number at the bottom.
            if self.settings.sessions_look.show_total && !explorer {
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(self.sessions_theme.theme.panel.count_radius)
                    .inner_margin(egui::Margin::symmetric(7, 1))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(self.store.sessions.len().to_string())
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
                let resp = resp.on_hover_text(crate::lang::tr("Hide the Session Manager"));
                let c = if resp.hovered() {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().weak_text_color()
                };
                for dx in [-3.0, 3.0] {
                    Self::chevron(ui, r.center() + egui::vec2(dx, 0.0), true, c);
                }
                if resp.clicked() {
                    self.settings.sidebar_pinned = false;
                    self.save_settings();
                }
                // Opens the Sessions as cards, in a tab.
                if self.settings.hub.enabled {
                    let color = ui.visuals().weak_text_color();
                    if crate::app::hub_button(ui, 16.0, color, "Open the Modern Hub", true, false) {
                        actions.push(Action::Hub);
                    }
                }
                if explorer {
                    self.explorer_buttons(ui, actions);
                }
            });
        });
        ui.add_space(4.0);
    }

    /// The thin strip at the inner edge of the Session Manager: a click folds
    /// it to the narrow rail.
    fn manager_handle(&mut self, ui: &mut egui::Ui, max_width: f32, min_width: f32) {
        let rect = ui.max_rect();
        let response = ui
            .interact(rect, ui.scope_id().with("handle"), Sense::click_and_drag())
            .on_hover_text(crate::lang::tr(
                "Drag to resize, click to hide the Session Manager",
            ));
        if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                // The panel's outer edge is at the window side; the pointer
                // gives the new width directly.
                let edge = ui.ctx().content_rect();
                let new = if self.settings.manager_right {
                    edge.right() - pos.x
                } else {
                    pos.x - edge.left()
                };
                self.settings.sessions_look.width = new.clamp(min_width, max_width);
            }
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() {
            self.save_settings();
        }
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let visuals = ui.visuals();
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
        }
        let color = if hovered {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color().gamma_multiply(0.7)
        };
        // A grip in the middle, with an arrow towards the edge it folds to.
        let mid = rect.center();
        let grip = egui::Rect::from_center_size(mid, egui::vec2(3.0, 36.0));
        ui.painter()
            .rect_filled(grip, 1.5, color.gamma_multiply(0.6));
        if hovered {
            let arrow = mid + egui::vec2(0.0, -30.0);
            Self::chevron(ui, arrow, !self.settings.manager_right, color);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            self.settings.sidebar_pinned = false;
            self.save_settings();
        }
    }

    /// `SSH`, `RDP`, `SFTP`, ... for the label in front of a host.
    pub fn proto_label(&self, s: &crate::config::Session) -> String {
        if s.is_ssh() {
            return if s.sftp_only { "SFTP" } else { "SSH" }.into();
        }
        match s.protocol.as_str() {
            "ftp" => "FTP".into(),
            "ftps" => "FTPS".into(),
            "serial" => "COM".into(),
            "local" => "LOCAL".into(),
            other => self
                .plugins
                .iter()
                .find(|p| p.manifest.protocol == other)
                .map(|p| p.manifest.label.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| other.to_uppercase()),
        }
    }

    /// The `⚙` button beside the search box: which hosts the list shows.
    fn filter_button(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let labels = self.proto_labels();
        let active = self.proto_filter.is_some() || self.fav_only;
        let button = egui::Button::new(egui::RichText::new("☰").color(if active {
            crate::menu::accent()
        } else {
            ui.visuals().text_color()
        }))
        .min_size(size);
        let r = ui
            .add(button)
            .on_hover_text(crate::lang::tr("Filter the list"));
        self.filter_popup(&r, &labels);
    }

    /// The protocols of the hosts, for the filter.
    fn proto_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .store
            .sessions
            .iter()
            .map(|s| self.proto_label(s))
            .collect();
        labels.sort();
        labels.dedup();
        labels
    }

    /// What opens under the filter button.
    fn filter_popup(&mut self, button: &egui::Response, labels: &[String]) {
        egui::Popup::menu(button).show(|ui| {
            ui.set_min_width(150.0);
            crate::menu::title(ui, crate::lang::tr("Protocol"));
            if ui
                .selectable_label(self.proto_filter.is_none(), crate::lang::tr("All"))
                .clicked()
            {
                self.proto_filter = None;
            }
            for l in labels {
                if ui
                    .selectable_label(self.proto_filter.as_deref() == Some(l.as_str()), l)
                    .clicked()
                {
                    self.proto_filter = Some(l.clone());
                }
            }
            ui.separator();
            ui.checkbox(&mut self.fav_only, crate::lang::tr("Favorites only"));
            if ui.button(crate::lang::tr("Clear filters")).clicked() {
                self.proto_filter = None;
                self.fav_only = false;
                self.tag_filter = None;
                self.filter.clear();
                ui.close();
            }
        });
    }

    pub fn manager(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // The filter and the two buttons share one look: same height and
        // corners.
        self.sessions_theme.refresh(ui.ctx());
        let show_top = self.settings.sessions_look.show_top;
        let style = self.settings.sessions_look.style.min(COLORED);
        if !show_top {
            // Nobody could see or clear a filter whose controls are hidden.
            self.filter.clear();
            self.proto_filter = None;
            self.fav_only = false;
        }
        let th = self.sessions_theme.theme.clone();
        let height: f32 =
            th.controls.heights[usize::from(self.settings.sessions_look.controls_size.min(2))];
        if let Some(error) = &self.sessions_theme.error {
            ui.colored_label(
                crate::theme::error(),
                crate::lang::msg(&format!("{}: {error}", theme::FILE)),
            );
        }
        ui.add_space(2.0);
        ui.scope(|ui| {
            let visuals = ui.visuals_mut();
            for w in [
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
            ] {
                w.corner_radius = egui::CornerRadius::same(th.controls.radius.round() as u8);
            }
            // Bevelled: a lighter fill and a visible edge.
            if th.controls.bevel {
                let edge = visuals
                    .widgets
                    .noninteractive
                    .bg_stroke
                    .color
                    .gamma_multiply(1.6);
                visuals.widgets.inactive.bg_stroke = Stroke::new(th.controls.stroke, edge);
                visuals.widgets.hovered.bg_stroke = Stroke::new(th.controls.stroke, edge);
                visuals.widgets.inactive.weak_bg_fill =
                    visuals.widgets.inactive.weak_bg_fill.gamma_multiply(1.25);
                visuals.extreme_bg_color = visuals.extreme_bg_color.gamma_multiply(0.9);
            }
            if style != CLASSIC {
                self.looks_top(ui, height, actions);
                return;
            }
            if show_top && self.settings.sessions_look.show_search {
                ui.horizontal(|ui| {
                    let side = egui::vec2(height, height);
                    // Only the tree has groups to fold.
                    let buttons = if self.settings.sessions_look.view == 0 {
                        2.0
                    } else {
                        1.0
                    };
                    let room = ui.available_width()
                        - side.x * buttons
                        - ui.spacing().item_spacing.x * buttons
                        - 4.0;
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text(format!("🔍 {}", crate::lang::tr("Search sessions…")))
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, height))
                            .desired_width((room - 16.0).max(40.0)),
                    );
                    self.filter_button(ui, side);
                    if buttons < 2.0 {
                        return;
                    }
                    let any_open = !self.groups_folded;
                    let tip = if any_open {
                        "Collapse all groups"
                    } else {
                        "Expand all groups"
                    };
                    if ui
                        .add(egui::Button::new(if any_open { "⏶" } else { "⏷" }).min_size(side))
                        .on_hover_text(crate::lang::tr(tip))
                        .clicked()
                    {
                        self.groups_folded = any_open;
                        self.collapse_cmd = Some((!any_open, 4));
                    }
                });
                ui.add_space(2.0);
            }
            if show_top && self.settings.sessions_look.show_quick {
                ui.horizontal(|ui| {
                    // Two equal halves; a little spare so a frame never pokes out.
                    let width = ((ui.available_width() - ui.spacing().item_spacing.x - 4.0) / 2.0)
                        .max(20.0)
                        .floor();
                    let size = egui::vec2(width, height);
                    if ui
                        .add_sized(
                            size,
                            egui::Button::new(crate::lang::tr("+ Session")).truncate(),
                        )
                        .clicked()
                    {
                        actions.push(Action::New(String::new()));
                    }
                    if ui
                        .add_sized(
                            size,
                            egui::Button::new(crate::lang::tr("+ Group")).truncate(),
                        )
                        .on_hover_text(crate::lang::tr("Selected sessions go into the new group"))
                        .clicked()
                    {
                        // Selected sessions go into the new group.
                        let members = self.selected.iter().copied().collect();
                        actions.push(Action::NewFolder(String::new(), members));
                    }
                });
            }
        });
        // Below the buttons, so that selecting never shifts the tree.
        if self.selected.len() > 1 {
            self.looks_margin().show(ui, |ui| {
                ui.weak(crate::lang::msg(&format!(
                    "{} selected",
                    self.selected.len()
                )));
            });
        }
        ui.add_space(6.0);

        let filter = self.filter.trim().to_lowercase();
        let visible: HashSet<usize> = self
            .store
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                self.tag_filter
                    .as_ref()
                    .is_none_or(|t| s.tag_list().contains(t))
                    && (!self.fav_only || s.favorite)
                    && self
                        .proto_filter
                        .as_ref()
                        .is_none_or(|p| *p == self.proto_label(s))
                    && (filter.is_empty()
                        || [&s.name, &s.host, &s.folder, &s.tags]
                            .iter()
                            .any(|v| v.to_lowercase().contains(&filter)))
            })
            .map(|(i, _)| i)
            .collect();
        let mut visible = visible;
        {
            let look = &self.settings.sessions_look;
            let history: Vec<usize> = self
                .store
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, s)| s.folder == "History")
                .map(|(i, _)| i)
                .collect();
            // The newest are the last ones added; the older stay saved but hidden.
            let keep = if look.show_history {
                look.history_max as usize
            } else {
                0
            };
            let hidden = history.len().saturating_sub(keep);
            for i in history.into_iter().take(hidden) {
                visible.remove(&i);
            }
        }
        let tab = self.looks_tab();
        match tab {
            looks::Tab::All => {}
            looks::Tab::Favorites => visible.retain(|&i| self.store.sessions[i].favorite),
            looks::Tab::Recent => {
                let recent = self.recent_sessions(self.settings.sessions_look.recent_max as usize);
                visible.retain(|i| recent.iter().any(|(r, _)| r == i));
            }
        }
        let folders = self.store.all_folders();
        // Before the list, which takes the rest of the height.
        self.looks_footer(ui, actions);

        ui.spacing_mut().scroll.floating = false;
        ui.spacing_mut().scroll.bar_inner_margin = 2.0;
        egui::ScrollArea::vertical()
            .id_salt(("sessions list", self.settings.sessions_look.width_rev))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Room left and right, so group headers and the scrollbar are not cut.
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: if style == EXPLORER { 0 } else { 6 },
                        right: if style == EXPLORER { 0 } else { 8 },
                        top: 0,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        ui.visuals_mut().indent_has_left_vline =
                            self.settings.sessions_look.guide_lines;
                        ui.add_space(4.0);
                        let mut order = Vec::new();
                        let filtering = !filter.is_empty()
                            || self.tag_filter.is_some()
                            || self.fav_only
                            || self.proto_filter.is_some()
                            || tab != looks::Tab::All;
                        let flat = self.settings.sessions_look.view != 0;
                        // The list and the table have every host once.
                        let mut favorites: Vec<usize> = visible
                            .iter()
                            .copied()
                            .filter(|&i| {
                                !flat
                                    && style != COLORED
                                    && self.store.sessions[i].favorite
                                    && self.settings.sessions_look.show_favorites
                            })
                            .collect();
                        favorites.sort_by_key(|&i| (self.store.sessions[i].name.to_lowercase(), i));
                        if style != CLASSIC {
                            // Rows join or keep their own gaps.
                            ui.spacing_mut().item_spacing.y = 0.0;
                            self.looks_list(
                                ui, &favorites, &folders, &visible, filtering, &mut order, actions,
                            );
                            favorites.clear();
                        }
                        if !favorites.is_empty()
                            && section(
                                ui,
                                "favorites",
                                &format!("{} (★)", crate::lang::tr("FAVORITES")),
                                &th.section,
                            )
                        {
                            for i in favorites {
                                ui.push_id(("favorite", i), |ui| {
                                    self.session_row(ui, i, &folders, Place::default(), actions)
                                });
                            }
                        }
                        if style != CLASSIC {
                            // Drawn above.
                        } else if flat {
                            self.flat(ui, &folders, &visible, &mut order, actions);
                        } else if section(ui, "groups", &crate::lang::tr("GROUPS"), &th.section) {
                            self.tree(ui, "", &folders, &visible, filtering, &mut order, actions);
                        }
                        self.order = order;
                        if let Some((open, left)) = self.collapse_cmd {
                            self.collapse_cmd = (left > 1).then_some((open, left - 1));
                            ui.ctx().request_repaint();
                        }
                        if self.store.sessions.is_empty() && folders.is_empty() {
                            ui.weak(crate::lang::tr("No sessions yet."));
                            if ui
                                .button(crate::lang::tr("Import PuTTY Sessions"))
                                .clicked()
                            {
                                actions.push(Action::Import);
                            }
                        }
                        if style == CLASSIC {
                            self.tags_section(ui);
                            self.recent_section(ui, actions);
                        } else {
                            self.looks_sections(ui, actions);
                        }
                        // The empty space below: drop here to leave all groups.
                        let size = ui.available_size().max(egui::vec2(0.0, 30.0));
                        let rest = ui.allocate_response(size, Sense::click());
                        if rest.clicked() {
                            self.clear_selection();
                        }
                        rest.context_menu(|ui| self.panel_menu(ui, actions));
                        if !flat && self.settings.sessions_look.drag_drop && drop_target(ui, &rest)
                        {
                            let moved = self.selected.iter().copied().collect();
                            actions.push(Action::Move(moved, String::new()));
                        }
                    });
            });
    }

    /// TAGS: click a chip to show only the hosts with that tag.
    fn tags_section(&mut self, ui: &mut egui::Ui) {
        let mut all_tags: Vec<String> = self
            .store
            .sessions
            .iter()
            .flat_map(|s| s.tag_list())
            .collect();
        all_tags.sort();
        all_tags.dedup();
        if all_tags.is_empty() || !self.settings.sessions_look.tag_row {
            return;
        }
        let th = self.sessions_theme.theme.clone();
        if section(ui, "tags", &crate::lang::tr("TAGS"), &th.section) {
            ui.horizontal_wrapped(|ui| {
                for tag in &all_tags {
                    let c = crate::config::tag_color(tag);
                    let on = self.tag_filter.as_deref() == Some(tag.as_str());
                    let text_color = if on {
                        th.tags.text_on.unwrap_or(crate::theme::on(c))
                    } else {
                        c.gamma_multiply(1.15)
                    };
                    // As large as the SSH / RDP labels of the rows, not a button.
                    let font = egui::FontId::proportional(th.tags.font);
                    let g = ui.painter().layout_no_wrap(tag.clone(), font, text_color);
                    let size = g.size() + egui::vec2(12.0, 5.0);
                    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                    let fill = if on {
                        c
                    } else {
                        c.gamma_multiply(th.tags.fill_alpha * if r.hovered() { 1.8 } else { 1.0 })
                    };
                    ui.painter().rect(
                        rect,
                        th.tags.radius.min(rect.height() / 2.0),
                        fill,
                        Stroke::new(th.tags.stroke, c),
                        StrokeKind::Inside,
                    );
                    ui.painter()
                        .galley(rect.min + egui::vec2(6.0, 2.5), g, text_color);
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.tag_filter = if on { None } else { Some(tag.clone()) };
                    }
                }
            });
        }
    }

    /// RECENT SESSIONS: the hosts connected to last, with the time.
    fn recent_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if !self.settings.sessions_look.show_recent {
            return;
        }
        let th = self.sessions_theme.theme.clone();
        let recent = self.recent_sessions(self.settings.sessions_look.recent_max as usize);
        if recent.is_empty() {
            return;
        }
        if !section(
            ui,
            "recent",
            &crate::lang::tr("RECENT SESSIONS"),
            &th.section,
        ) {
            return;
        }
        for (i, t) in recent {
            let s = self.store.sessions[i].clone();
            let (rect, r) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), th.recent.row_height),
                Sense::click(),
            );
            let weak = th.row.host_color.unwrap_or(ui.visuals().weak_text_color());
            if r.hovered() {
                ui.painter().rect_filled(
                    rect,
                    th.recent.radius,
                    th.row
                        .hover_fill
                        .unwrap_or(ui.visuals().widgets.hovered.weak_bg_fill),
                );
            }
            ui.painter().text(
                rect.left_center() + egui::vec2(10.0, 0.0),
                egui::Align2::LEFT_CENTER,
                &th.recent.icon,
                egui::FontId::proportional(14.0),
                weak,
            );
            let x = draw_badge(
                ui.painter(),
                rect.left() + 28.0,
                rect,
                &self.proto_label(&s),
                weak,
                &th.row,
            );
            let when = ui.painter().layout_no_wrap(
                crate::dashboard::ago(t),
                egui::FontId::proportional(th.recent.time_size),
                weak,
            );
            let wx = rect.right() - 8.0 - when.size().x;
            let name = ui.painter().layout_no_wrap(
                s.name.clone(),
                egui::FontId::proportional(self.settings.list_font_size),
                ui.visuals().text_color(),
            );
            ui.painter().galley(
                egui::pos2(x, rect.center().y - name.size().y / 2.0),
                name,
                ui.visuals().text_color(),
            );
            ui.painter().galley(
                egui::pos2(wx, rect.center().y - when.size().y / 2.0),
                when,
                weak,
            );
            if r.on_hover_text(format!(
                "{} — {}",
                s.name,
                crate::lang::tr("click to connect")
            ))
            .clicked()
            {
                actions.push(Action::Connect(vec![s]));
            }
        }
    }

    /// Remembers whether a group is open (when that is on).
    fn note_group(&mut self, folder: &str, open: bool) {
        if !self.settings.sessions_look.remember_open {
            return;
        }
        let closed = &mut self.settings.closed_groups;
        let had = closed.iter().any(|f| f == folder);
        if open && had {
            closed.retain(|f| f != folder);
        } else if !open && !had {
            closed.push(folder.to_string());
        } else {
            return;
        }
        self.save_settings();
    }

    /// Opens a session in place of the tab that is active now.
    fn open_in_active(&self, session: &crate::config::Session, actions: &mut Vec<Action>) {
        let old = self.tabs.get(self.active).map(|t| t.id);
        actions.push(Action::Connect(vec![session.clone()]));
        if let Some(id) = old {
            actions.push(Action::CloseTab(id));
        }
    }

    fn click_session(&mut self, i: usize, modifiers: egui::Modifiers) {
        let range = self.anchor.and_then(|anchor| {
            let a = self.order.iter().position(|&x| x == anchor)?;
            let b = self.order.iter().position(|&x| x == i)?;
            Some(a.min(b)..=a.max(b))
        });
        match range {
            Some(range) if modifiers.shift => {
                self.selected = self.order[range].iter().copied().collect();
            }
            _ if modifiers.command => {
                if !self.selected.remove(&i) {
                    self.selected.insert(i);
                }
                self.anchor = Some(i);
            }
            _ => {
                self.selected = [i].into();
                self.anchor = Some(i);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree(
        &mut self,
        ui: &mut egui::Ui,
        parent: &str,
        folders: &[String],
        visible: &HashSet<usize>,
        filtering: bool,
        order: &mut Vec<usize>,
        actions: &mut Vec<Action>,
    ) {
        let th = self.sessions_theme.theme.clone();
        let mut children: Vec<&String> = folders
            .iter()
            .filter(|f| match f.rsplit_once('/') {
                Some((head, _)) => head == parent,
                None => parent.is_empty(),
            })
            .collect();
        match self.settings.sessions_look.group_sort {
            0 => children.sort_by_key(|f| {
                self.store
                    .folders
                    .iter()
                    .position(|x| x == *f)
                    .unwrap_or(usize::MAX)
            }),
            2 => children.sort_by_key(|f| {
                let prefix = format!("{f}/");
                let n = self
                    .store
                    .sessions
                    .iter()
                    .filter(|s| &s.folder == *f || s.folder.starts_with(&prefix))
                    .count();
                std::cmp::Reverse(n)
            }),
            _ => {}
        }
        let siblings: Vec<String> = children.iter().map(|f| (*f).clone()).collect();
        for folder in children {
            if folder == "History" && !self.settings.sessions_look.show_history {
                continue;
            }
            let prefix = format!("{folder}/");
            let has_match = visible.iter().any(|&i| {
                let f = &self.store.sessions[i].folder;
                f == folder || f.starts_with(&prefix)
            });
            if filtering && !has_match {
                continue;
            }
            let name = folder.rsplit('/').next().unwrap_or(folder);
            let chosen = self.store.icons.get(folder).map(|t| Look::parse(t));
            let size = self.settings.list_font_size;
            let icon_dir = icons::dir_of(&self.path);
            let id = ui.make_persistent_id(("folder", folder));
            let remembered_open = !(self.settings.sessions_look.remember_open
                && self.settings.closed_groups.contains(folder));
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, remembered_open);
            if let Some((open, _)) = self.collapse_cmd {
                state.set_open(open);
                state.store(ui.ctx());
                self.note_group(folder, open);
            }
            let was_open = state.is_open();
            if filtering {
                state.set_open(true);
            }
            // The heading is tinted with the group's colour, when it has one.
            let color = self
                .store
                .group_styles
                .get(folder)
                .and_then(crate::tabcolor::tab_color);
            // A group named like a tag (PROD, TEST, DEV) takes its color.
            let upper = name.to_uppercase();
            let auto = crate::config::tag_def(&upper).map(|_| crate::config::tag_color(&upper));
            let color = color.or(auto);
            let count = self
                .store
                .sessions
                .iter()
                .filter(|s| &s.folder == folder || s.folder.starts_with(&prefix))
                .count();
            if self.settings.sessions_look.style != CLASSIC {
                let group = looks::GroupRow {
                    folder,
                    siblings: &siblings,
                    color,
                    count,
                    state,
                    filtering,
                };
                self.looks_group(ui, group, folders, visible, order, actions);
                continue;
            }
            let style = match th.group.style.as_str() {
                "cards" => 0,
                "flat" => 1,
                "compact" => 2,
                _ => self.settings.sessions_look.group_style.min(2),
            };
            let bg = th
                .group
                .background
                .unwrap_or(self.settings.sessions_look.group_bg);
            let back = ui.painter().add(egui::Shape::Noop);
            ui.add_space(th.group.gap_above);
            let header = state.show_header(ui, |ui| {
                ui.set_min_height(
                    size + if style == 2 {
                        4.0
                    } else {
                        th.group.extra_height
                    },
                );
                if self.settings.sessions_look.group_icons {
                    match &chosen {
                        Some(look) => look.show(ui, &icon_dir, size + th.group.icon_extra),
                        None => crate::kindicon::show(
                            ui,
                            crate::kindicon::kind_for_group(folder),
                            color.unwrap_or(ui.visuals().text_color().gamma_multiply(0.75)),
                            size + th.group.icon_extra,
                        ),
                    }
                }
                if style == 2 {
                    let tint = color.unwrap_or(ui.visuals().text_color().gamma_multiply(0.8));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(name.to_uppercase())
                                .size(size - 1.5)
                                .strong()
                                .color(tint),
                        )
                        .selectable(false),
                    );
                } else {
                    ui.add(
                        egui::Label::new(egui::RichText::new(name).size(size).strong())
                            .selectable(false),
                    );
                }
                if self.settings.sessions_look.show_counts {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(count.to_string())
                                .size(size - 2.0)
                                .color(
                                    th.group
                                        .count_color
                                        .unwrap_or(ui.visuals().weak_text_color()),
                                ),
                        );
                    });
                }
            });
            let (_, head, _) = header
                .body(|ui| self.tree(ui, folder, folders, visible, filtering, order, actions));
            if !filtering {
                let open_now =
                    CollapsingState::load_with_default_open(ui.ctx(), id, remembered_open)
                        .is_open();
                if open_now != was_open {
                    if open_now && self.settings.sessions_look.auto_collapse {
                        for other in siblings.iter().filter(|o| *o != folder) {
                            let oid = ui.make_persistent_id(("folder", other));
                            let mut st =
                                CollapsingState::load_with_default_open(ui.ctx(), oid, true);
                            st.set_open(false);
                            st.store(ui.ctx());
                            self.note_group(other, false);
                        }
                        ui.ctx().request_repaint();
                    }
                    self.note_group(folder, open_now);
                }
            }
            {
                let mut rect = head.response.rect;
                rect.max.x = ui.max_rect().max.x;
                let visuals = ui.visuals();
                let radius = self.settings.sessions_look.group_radius;
                let corner = egui::CornerRadius::same(radius.round().clamp(0.0, 30.0) as u8);
                let fill = match color {
                    Some(c) => c.gamma_multiply(self.settings.sessions_look.group_tint),
                    None => th.group.fill.unwrap_or(lift(visuals, 0.08)),
                };
                let edge = th.group.border_color.unwrap_or(
                    visuals
                        .widgets
                        .noninteractive
                        .bg_stroke
                        .color
                        .lerp_to_gamma(visuals.text_color(), 0.25),
                );
                let line = visuals.widgets.noninteractive.bg_stroke.color;
                let painter = ui.painter().clone();
                // One corner radius for the fill, the frame and the colour bar.
                if bg {
                    // Flat and compact headers are fainter than cards.
                    let fill = if style == 0 {
                        fill
                    } else {
                        lift(visuals, 0.04)
                    };
                    painter.set(back, egui::Shape::rect_filled(rect, corner, fill));
                }
                if style == 0 && th.group.border {
                    painter.rect_stroke(
                        rect.shrink(0.5),
                        corner,
                        Stroke::new(1.0, edge),
                        egui::StrokeKind::Inside,
                    );
                }
                if style != 0 && !bg {
                    painter.line_segment(
                        [rect.left_bottom(), rect.right_bottom()],
                        Stroke::new(1.0, line),
                    );
                }
                if bg && style == 0 && th.group.shine {
                    painter.line_segment(
                        [
                            rect.left_top() + egui::vec2(radius.min(7.0), 1.5),
                            rect.right_top() + egui::vec2(-radius.min(7.0), 1.5),
                        ],
                        Stroke::new(1.0, Color32::from_white_alpha(22)),
                    );
                }
                if let Some(c) = color.filter(|_| bg && style != 2 && th.group.accent_width > 0.0) {
                    let bar = egui::Rect::from_min_size(
                        rect.min,
                        egui::vec2(th.group.accent_width, rect.height()),
                    );
                    painter.rect_filled(
                        bar,
                        egui::CornerRadius {
                            nw: corner.nw,
                            sw: corner.sw,
                            ne: 0,
                            se: 0,
                        },
                        c,
                    );
                }
            }
            // The whole row (not the arrow) toggles, takes drops and has a menu.
            let mut rect = head.response.rect;
            rect.min.x += size + 4.0;
            rect.max.x = ui.max_rect().max.x;
            let row = ui.interact(rect, id.with("row"), Sense::click());
            if row.clicked() {
                let mut state =
                    CollapsingState::load_with_default_open(ui.ctx(), id, remembered_open);
                state.toggle(ui);
                state.store(ui.ctx());
            }
            if self.settings.sessions_look.drag_drop && drop_target(ui, &row) {
                let moved = self.selected.iter().copied().collect();
                actions.push(Action::Move(moved, folder.clone()));
            }
            row.context_menu(|ui| self.group_menu(ui, folder, actions));
        }

        let mut here: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&i| self.store.sessions[i].folder == parent)
            .collect();
        self.sort_hosts(&mut here);
        let style = self.settings.sessions_look.style;
        if parent.is_empty() && !here.is_empty() && (style == CARDS || style == COLORED) {
            // Hosts without a group stand apart from the last group.
            ui.add_space(8.0);
        }
        let lane = self.lane_color(parent);
        let last = here.last().copied();
        for i in here {
            order.push(i);
            let place = Place {
                lane,
                last: last == Some(i) && !parent.contains('/'),
                mini: false,
            };
            self.session_row(ui, i, folders, place, actions);
        }
    }

    /// The right-click menu of a group.
    fn group_menu(&mut self, ui: &mut egui::Ui, folder: &str, actions: &mut Vec<Action>) {
        let prefix = format!("{folder}/");
        let chosen = self.store.icons.get(folder).map(|t| Look::parse(t));
        let shown = folder.rsplit('/').next().unwrap_or(folder).to_string();
        crate::menu::header(ui, crate::menu::Mark::Icon("Group"), &shown, "");
        if crate::iconset::button(ui, "New Session…", "New Session…", true).clicked() {
            actions.push(Action::New(folder.to_string()));
        }
        if crate::iconset::button(ui, "New Subgroup", "New Subgroup…", true).clicked() {
            actions.push(Action::NewFolder(folder.to_string(), Vec::new()));
        }
        if crate::iconset::button(ui, "Name and Icon", "Name and Icon…", true).clicked() {
            actions.push(Action::EditFolder(folder.to_string()));
        }
        if crate::iconset::button(ui, "Name and Icon", "Group look settings…", true).clicked() {
            actions.push(Action::Options(crate::options::Page::SessionsPanel));
        }
        let mut new_icon: Option<Option<String>> = None;
        crate::iconset::submenu(ui, "Name and Icon", &crate::lang::tr("Icon"), |ui| {
            let tint = chosen
                .as_ref()
                .map_or(ui.visuals().weak_text_color(), |l| l.color);
            if ui.button(crate::lang::tr("Automatic (by name)")).clicked() {
                new_icon = Some(None);
                ui.close();
            }
            for (kind, label) in crate::kindicon::KINDS {
                ui.horizontal(|ui| {
                    crate::kindicon::show(ui, kind, tint, 16.0);
                    if ui.button(crate::lang::tr(label)).clicked() {
                        new_icon = Some(Some(format!(
                            "kind:{kind} #{:02x}{:02x}{:02x}",
                            tint.r(),
                            tint.g(),
                            tint.b()
                        )));
                        ui.close();
                    }
                });
            }
        });
        if let Some(choice) = new_icon {
            match choice {
                Some(text) => {
                    self.store.icons.insert(folder.to_string(), text);
                }
                None => {
                    self.store.icons.remove(folder);
                }
            }
            self.save();
        }
        if crate::iconset::button(ui, "Set Color", "Set Color…", true).clicked() {
            actions.push(Action::SetColor(crate::app::ColorTarget::Group(
                folder.to_string(),
            )));
        }
        if crate::iconset::button(
            ui,
            "Login for All Sessions",
            "Login for All Sessions…",
            true,
        )
        .on_hover_text(crate::lang::tr(
            "One KeePass login (and login script) for every session in the group",
        ))
        .clicked()
        {
            actions.push(Action::GroupLogin(folder.to_string()));
        }
        let inside: Vec<_> = self
            .store
            .sessions
            .iter()
            .filter(|s| s.is_ssh() && (s.folder == folder || s.folder.starts_with(&prefix)))
            .cloned()
            .collect();
        if crate::iconset::button(ui, "Snippet", "Run a script…", !inside.is_empty())
            .on_hover_text(crate::lang::tr(
                "Runs a snippet or a script on every SSH host of the group",
            ))
            .clicked()
        {
            actions.push(Action::ScriptOnHosts(inside));
        }
        if !self.settings.gateways.is_empty()
            && crate::iconset::button(
                ui,
                "Gateway for All Sessions",
                "Gateway for All Sessions…",
                true,
            )
            .on_hover_text(crate::lang::tr(
                "Send every session in the group through one gateway",
            ))
            .clicked()
        {
            actions.push(Action::GroupGateway(folder.to_string()));
        }
        if crate::iconset::danger(ui, "Delete Group", "Delete Group", true).clicked() {
            actions.push(Action::DeleteFolder(folder.to_string()));
        }
    }

    /// Puts hosts in the order chosen in the settings.
    fn sort_hosts(&self, here: &mut [usize]) {
        here.sort_by_key(|&i| (self.store.sessions[i].name.to_lowercase(), i));
        match self.settings.sessions_look.sort {
            1 => here.reverse(),
            2 => here.sort_by_key(|&i| {
                let host = self.store.sessions[i].host.to_lowercase();
                match host.parse::<std::net::Ipv4Addr>() {
                    Ok(a) => (0, u32::from(a), String::new(), i),
                    Err(_) => (1, 0, host, i),
                }
            }),
            3 => here.sort_by_key(|&i| {
                std::cmp::Reverse(
                    self.settings
                        .last_connected
                        .get(&self.store.sessions[i].name)
                        .copied()
                        .unwrap_or(0),
                )
            }),
            4 => here.sort_by_key(|&i| !self.store.sessions[i].has_prod_tag()),
            5 => here.sort(),
            6 => here.sort_by_key(|&i| self.store.sessions[i].folder.to_lowercase()),
            7 => here.sort_by_key(|&i| self.proto_label(&self.store.sessions[i])),
            _ => {}
        }
    }

    /// The compact list and the table: every host once, without groups.
    fn flat(
        &mut self,
        ui: &mut egui::Ui,
        folders: &[String],
        visible: &HashSet<usize>,
        order: &mut Vec<usize>,
        actions: &mut Vec<Action>,
    ) {
        let mut hosts: Vec<usize> = visible.iter().copied().collect();
        self.sort_hosts(&mut hosts);
        if self.settings.sessions_look.view == 2 {
            self.table_header(ui);
        }
        for i in hosts {
            order.push(i);
            let place = Place {
                lane: self.lane_color(&self.store.sessions[i].folder),
                ..Default::default()
            };
            self.session_row(ui, i, folders, place, actions);
        }
    }

    /// The column titles of the table; a click sorts by that column.
    fn table_header(&mut self, ui: &mut egui::Ui) {
        let size = (self.settings.list_font_size - 2.0).max(9.0);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), size + 10.0),
            Sense::hover(),
        );
        let look = &self.settings.sessions_look;
        let inner = rect.shrink2(egui::vec2(look.row_margin + 3.0, 0.0));
        let mut sort = look.sort;
        for (column, from, to) in table_columns(inner, look.style) {
            let cell = egui::Rect::from_x_y_ranges(from..=to, rect.y_range());
            let r = ui
                .interact(
                    cell,
                    ui.scope_id().with(("column", column as u8)),
                    Sense::click(),
                )
                .on_hover_text(crate::lang::tr("Click to sort by this column"));
            let (title, mark) = match (column, sort) {
                (Column::Name, 0) => ("Name", " ⏶"),
                (Column::Name, 1) => ("Name", " ⏷"),
                (Column::Name, _) => ("Name", ""),
                (Column::Address, 2) => ("Address", " ⏶"),
                (Column::Address, _) => ("Address", ""),
                (Column::Group, 6) => ("Group", " ⏶"),
                (Column::Group, _) => ("Group", ""),
                (Column::Type, 7) => ("Type", " ⏶"),
                (Column::Type, _) => ("Type", ""),
                (Column::Last, 3) => ("Last", " ⏷"),
                (Column::Last, _) => ("Last", ""),
            };
            let color = if r.hovered() {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let text = cut_text(
                ui.painter(),
                format!("{}{mark}", crate::lang::tr(title)),
                egui::FontId::proportional(size),
                color,
                cell.width(),
            );
            let pos = egui::pos2(from, rect.center().y - text.size().y / 2.0);
            ui.painter().galley(pos, text, color);
            if r.clicked() {
                sort = match column {
                    Column::Name if sort == 0 => 1,
                    Column::Name => 0,
                    Column::Address => 2,
                    Column::Group => 6,
                    Column::Type => 7,
                    Column::Last => 3,
                };
            }
        }
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        );
        if sort != self.settings.sessions_look.sort {
            self.settings.sessions_look.sort = sort;
            self.save_settings();
        }
    }

    /// The menu of the empty space of the panel: its view, and the way back
    /// to a hidden top area.
    fn panel_menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        crate::menu::section(ui, "View");
        for (n, name) in VIEWS.into_iter().enumerate() {
            let on = usize::from(self.settings.sessions_look.view) == n;
            if crate::menu::Item::new("", crate::lang::tr(name))
                .radio(on)
                .show(ui)
                .clicked()
            {
                self.settings.sessions_look.view = n as u8;
                self.save_settings();
                ui.close();
            }
        }
        crate::menu::section(ui, "Style");
        for (n, name) in STYLES.into_iter().enumerate() {
            let on = usize::from(self.settings.sessions_look.style) == n;
            if crate::menu::Item::new("", crate::lang::tr(name))
                .radio(on)
                .show(ui)
                .clicked()
            {
                self.settings.sessions_look.style = n as u8;
                self.save_settings();
                ui.close();
            }
        }
        crate::menu::separator(ui);
        if crate::menu::Item::new("", crate::lang::tr("Top area"))
            .switch(self.settings.sessions_look.show_top)
            .show(ui)
            .clicked()
        {
            self.settings.sessions_look.show_top ^= true;
            self.save_settings();
            ui.close();
        }
        if crate::iconset::button(ui, "Global Options…", "Sessions panel settings…", true).clicked()
        {
            actions.push(Action::Options(crate::options::Page::SessionsPanel));
            ui.close();
        }
    }

    /// One session as a row: colour stripe, status dot, name (cut with "…"
    /// when long), and Connect / SFTP / Edit buttons while the pointer is on it.
    fn session_row(
        &mut self,
        ui: &mut egui::Ui,
        i: usize,
        folders: &[String],
        place: Place,
        actions: &mut Vec<Action>,
    ) {
        let session = self.store.sessions[i].clone();
        let open = self.tabs.iter().any(|t| {
            t.session.name == session.name && t.session.host == session.host && t.is_running()
        });
        let th = self.sessions_theme.theme.clone();
        let size = self.settings.list_font_size;
        let selected = self.selected.contains(&i);
        // A row of its own: status dot, name, the host on the right and
        // the session's own colour as a bar at the left edge.
        let width = ui.available_width();
        let view = self.settings.sessions_look.view;
        let mut height = if view != 0 {
            // The list and the table are as dense as the text allows.
            size + 7.0 + self.settings.sessions_look.row_pad * 2.0
        } else {
            size + th.row.height_add[usize::from(self.settings.sessions_look.density.min(2))]
                + (self.settings.sessions_look.row_pad + 2.0) * 2.0
        };
        let mut look_now = self.settings.sessions_look.clone();
        let style = look_now.style.min(COLORED);
        if style != CLASSIC {
            height = looks::row_height(&look_now, size, place);
            look_now.hover_buttons &= !place.mini;
        }
        if view == 2 || style != CLASSIC {
            look_now.wrap_names = false;
            look_now.dot_right = false;
        }
        let icon_room = if look_now.proto_badge {
            42.0
        } else if look_now.show_os_icon {
            size + 6.0
        } else {
            0.0
        };
        // The ⋮ button at the right edge.
        let dots_w = 18.0;
        let tag_room = if self.settings.tag_cfg.badge_in_tree {
            session.tag_list().len() as f32 * 48.0
        } else {
            0.0
        };
        let name_width = (width - 34.0 - icon_room - tag_room - 84.0).max(40.0);
        if look_now.wrap_names {
            let mut job = egui::text::LayoutJob::simple(
                session.name.clone(),
                egui::FontId::proportional(size),
                Color32::WHITE,
                name_width,
            );
            job.wrap.max_rows = 3;
            let lines = ui.painter().layout_job(job).size().y;
            height = height.max(lines + 10.0);
        }
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, height),
            if look_now.drag_drop {
                Sense::click_and_drag()
            } else {
                Sense::click()
            },
        );
        ui.add_space(
            look_now.row_gap
                + match style {
                    CLASSIC if view == 0 => 2.0,
                    CARDS => 4.0,
                    _ => 0.0,
                },
        );
        let hit = rect;
        let rect = rect.shrink2(egui::vec2(look_now.row_margin + 3.0, 0.0));
        let _ = hit;
        let status = crate::lang::tr(if open { "Connected" } else { "Disconnected" });
        let who = if session.user.is_empty() {
            format!("{}:{}", session.host, session.port)
        } else {
            format!("{}@{}:{}", session.user, session.host, session.port)
        };
        let cipher_note = if session.is_ssh() {
            let one = |sftp: bool, label: &str| {
                crate::ssh::negotiated_cipher(&session, sftp)
                    .map(|c| format!("\n{label}: {}", crate::ssh::cipher_short(&c)))
                    .unwrap_or_default()
            };
            format!("{}{}", one(false, "SSH cipher"), one(true, "SFTP cipher"))
        } else {
            String::new()
        };
        // Without the tree the group is only seen here.
        let group_note = if view != 0 && !session.folder.is_empty() {
            format!("\n{}: {}", crate::lang::tr("Group"), session.folder)
        } else {
            String::new()
        };
        let response = response.on_hover_text(format!(
            "{}\n{who} · {status}{group_note}{cipher_note}",
            session.name
        ));
        let hover = response.hovered() || ui.rect_contains_pointer(rect);
        if style != CLASSIC {
            let row = looks::RowState {
                open,
                selected,
                hover,
                buttons: look_now.hover_buttons,
                place,
            };
            self.looks_row(ui, rect, &session, row);
        } else if ui.is_rect_visible(rect) {
            let visuals = ui.visuals();
            let painter = ui.painter();
            let rad = self.settings.sessions_look.row_radius;
            let lime = crate::theme::skin(ui.ctx()).lime;
            if selected {
                if lime {
                    // A soft neon glow around the picked row.
                    let a = visuals.selection.bg_fill;
                    for &(grow, alpha) in &[(4.0f32, 14u8), (2.5, 28), (1.2, 50)] {
                        painter.rect_stroke(
                            rect.expand(grow),
                            rad + grow,
                            Stroke::new(
                                1.5,
                                Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), alpha),
                            ),
                            StrokeKind::Outside,
                        );
                    }
                }
                painter.rect_filled(
                    rect,
                    rad,
                    th.row.selected_fill.unwrap_or(if lime {
                        // Dark olive, not full neon: light text stays readable.
                        visuals
                            .panel_fill
                            .lerp_to_gamma(visuals.selection.bg_fill, 0.22)
                    } else {
                        // A faint tint of the theme accent, never a muddy mix.
                        visuals
                            .panel_fill
                            .lerp_to_gamma(visuals.selection.bg_fill, 0.16)
                    }),
                );
                painter.rect_stroke(
                    rect.shrink(0.5),
                    rad,
                    Stroke::new(
                        if lime { 1.5 } else { 1.0 },
                        if lime {
                            visuals.selection.bg_fill
                        } else {
                            visuals.selection.bg_fill.gamma_multiply(0.7)
                        },
                    ),
                    StrokeKind::Inside,
                );
                {
                    // Accent bar on the left edge.
                    let bar = egui::Rect::from_min_size(
                        rect.min + egui::vec2(0.0, 3.0),
                        egui::vec2(3.0, rect.height() - 6.0),
                    );
                    painter.rect_filled(bar, 1.5, visuals.selection.bg_fill);
                }
            } else if response.hovered() {
                painter.rect_filled(rect, rad, th.row.hover_fill.unwrap_or(lift(visuals, 0.10)));
            } else if self.settings.sessions_look.row_bg_on {
                let [r, g, b, a] = self.settings.sessions_look.row_bg;
                painter.rect_filled(rect, rad, Color32::from_rgba_unmultiplied(r, g, b, a));
            } else {
                painter.rect_filled(rect, rad, lift(visuals, 0.035));
            }
            if self.settings.sessions_look.prod_highlight
                && session.has_prod_tag()
                && !(lime && selected)
            {
                let red = if self.settings.sessions_look.prod_color_on {
                    let [r, g, b] = self.settings.sessions_look.prod_color;
                    Color32::from_rgb(r, g, b)
                } else {
                    crate::config::tag_color("PROD")
                };
                let rad = self.settings.sessions_look.row_radius;
                // A soft red glow around the row.
                let glow: &[(f32, u8)] = if th.row.prod_glow {
                    &[(5.0, 14u8), (3.5, 26), (2.0, 44)]
                } else {
                    &[]
                };
                for &(grow, alpha) in glow {
                    painter.rect_stroke(
                        rect.expand(grow),
                        rad + grow,
                        Stroke::new(
                            1.5,
                            Color32::from_rgba_unmultiplied(red.r(), red.g(), red.b(), alpha),
                        ),
                        egui::StrokeKind::Outside,
                    );
                }
                painter.rect_filled(
                    rect,
                    rad,
                    red.gamma_multiply(if selected { 0.18 } else { 0.28 }),
                );
                painter.rect_stroke(
                    rect.shrink(0.5),
                    rad,
                    Stroke::new(1.5, red.gamma_multiply(0.95)),
                    egui::StrokeKind::Inside,
                );
            }
            let own = !session.style.is_empty() && self.settings.sessions_look.color_stripe;
            if let Some(color) = own
                .then(|| crate::tabcolor::tab_color(&self.store.style_of(&session)))
                .flatten()
            {
                let bar = egui::Rect::from_min_size(
                    rect.min + egui::vec2(0.0, 4.0),
                    egui::vec2(th.row.stripe_width, rect.height() - 8.0),
                );
                painter.rect_filled(bar, th.row.stripe_width / 2.0, color);
            }
            let row_rect = rect;
            let rect =
                egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x - dots_w, rect.max.y));
            let text = if selected {
                th.row.selected_text.unwrap_or(if lime {
                    Color32::WHITE
                } else {
                    visuals.text_color()
                })
            } else {
                th.row.name_color.unwrap_or(visuals.text_color())
            };
            let weak = if lime && selected {
                visuals
                    .weak_text_color()
                    .lerp_to_gamma(visuals.text_color(), 0.6)
            } else {
                th.row.host_color.unwrap_or(
                    visuals
                        .weak_text_color()
                        .lerp_to_gamma(visuals.text_color(), 0.35),
                )
            };
            let dot = if look_now.dot_right {
                rect.right_center() - egui::vec2(12.0, 0.0)
            } else {
                rect.left_center() + egui::vec2(12.0, 0.0)
            };
            let dot_right = look_now.dot_right;
            if !self.settings.host_status {
            } else if open {
                painter.circle_filled(
                    dot,
                    th.row.dot_size,
                    th.row.dot_open.unwrap_or(crate::theme::ok()),
                );
            } else {
                painter.circle_stroke(dot, th.row.dot_closed_size, Stroke::new(1.3, weak));
            }
            if view == 2 {
                let cells = [
                    session.name.clone(),
                    if session.is_local() {
                        String::new()
                    } else {
                        shown_address(&session, look_now.ip_format)
                    },
                    session.folder.clone(),
                ];
                // The buttons under the pointer cover the last columns.
                let end = if hover && look_now.hover_buttons {
                    rect.right() - 84.0
                } else {
                    rect.right()
                };
                let columns = table_columns(row_rect, CLASSIC);
                for (n, ((_, from, to), cell)) in columns.into_iter().zip(cells).enumerate() {
                    let mut to = to.min(end);
                    if to - from < 12.0 {
                        continue;
                    }
                    let star = n == 0 && look_now.show_star && session.favorite;
                    if star {
                        to -= size + 2.0;
                    }
                    let (font, color) = if n == 0 {
                        (egui::FontId::proportional(size), text)
                    } else {
                        (egui::FontId::proportional(size - 1.0), weak)
                    };
                    let g = cut_text(painter, cell, font, color, to - from);
                    let after = from + g.size().x + 3.0;
                    painter.galley(
                        egui::pos2(from, rect.center().y - g.size().y / 2.0),
                        g,
                        color,
                    );
                    if star {
                        painter.text(
                            egui::pos2(after, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "★",
                            egui::FontId::proportional(size - 1.0),
                            th.row.star_color.unwrap_or(crate::theme::warn()),
                        );
                    }
                }
            } else {
                let font = egui::FontId::proportional(size);
                let room = if hover {
                    84.0
                } else if dot_right {
                    26.0
                } else {
                    10.0
                };
                // The tags come first, then the name: thin outline, no fill.
                let mut x = if dot_right {
                    rect.left() + 10.0
                } else {
                    dot.x + 10.0
                };
                if self.settings.sessions_look.proto_badge {
                    let label = self.proto_label(&session);
                    x = draw_badge(painter, x, rect, &label, weak, &th.row);
                } else if self.settings.sessions_look.show_os_icon {
                    let isz = (size + 2.0 + self.settings.sessions_look.icon_delta).max(8.0);
                    let r = egui::Rect::from_min_size(
                        egui::pos2(x, rect.center().y - isz / 2.0),
                        egui::vec2(isz, isz),
                    );
                    crate::kindicon::draw(ui, r, crate::kindicon::kind_for_session(&session), weak);
                    x += isz + 4.0;
                }
                let tags_on = self.settings.tag_cfg.badge_in_tree;
                let after = self.settings.sessions_look.tag_after;
                let tags_right = self.settings.sessions_look.tags_right;
                if tags_on && !after && !tags_right {
                    x = draw_tags(painter, &session, x, rect, room, size);
                }
                // Tags in an even column at the right edge, the host left of them.
                let edge = rect.right() - if dot_right { 24.0 } else { 8.0 };
                let mut right_edge = edge;
                if tags_on && tags_right && !hover {
                    let min_x = x + 60.0;
                    right_edge = draw_tags_right(painter, &session, edge, rect, size, min_x, true);
                }
                let room = if tags_on && tags_right && !hover {
                    room + (edge - right_edge)
                } else {
                    room
                };
                let avail = (rect.right() - x - room).max(20.0);
                let job = if self.settings.sessions_look.wrap_names {
                    let mut j = egui::text::LayoutJob::simple(
                        session.name.clone(),
                        font.clone(),
                        text,
                        avail.min(name_width),
                    );
                    j.wrap.max_rows = 3;
                    j
                } else {
                    let mut j = egui::text::LayoutJob::simple_singleline(
                        session.name.clone(),
                        font.clone(),
                        text,
                    );
                    j.wrap = egui::text::TextWrapping::truncate_at_width(avail);
                    j
                };
                let name = painter.layout_job(job);
                let name_pos = egui::pos2(x, rect.center().y - name.size().y / 2.0);
                let name_right = name_pos.x + name.size().x;
                painter.galley(name_pos, name, text);
                let mut chip_x = name_right + 6.0;
                if self.settings.sessions_look.show_star && session.favorite {
                    painter.text(
                        egui::pos2(chip_x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "★",
                        egui::FontId::proportional(size),
                        th.row.star_color.unwrap_or(crate::theme::warn()),
                    );
                    chip_x += size + 4.0;
                }
                if tags_on && tags_right && !hover && right_edge < edge {
                    draw_tags_right(painter, &session, edge, rect, size, x + 60.0, true);
                }
                if tags_on && after && !tags_right {
                    chip_x = draw_tags(painter, &session, chip_x, rect, room, size);
                }
                // The host, if there is room for it.
                let look = &self.settings.sessions_look;
                let who_host = shown_address(&session, look.ip_format);
                let host = if session.is_local() || !look.show_address {
                    String::new()
                } else if let Some(c) = (open && look.show_cipher)
                    .then(|| {
                        crate::ssh::negotiated_cipher(&session, false)
                            .or_else(|| crate::ssh::negotiated_cipher(&session, true))
                    })
                    .flatten()
                {
                    format!("{} · {}", who_host, crate::ssh::cipher_short(&c))
                } else {
                    who_host
                };
                let small = egui::FontId::monospace(look.host_font);
                let host = painter.layout_no_wrap(host, small, weak);
                let host_x = right_edge - if right_edge < edge { 6.0 } else { 0.0 } - host.size().x;
                if !hover && host_x > chip_x + 8.0 {
                    painter.galley(
                        egui::pos2(host_x, rect.center().y - host.size().y / 2.0),
                        host,
                        weak,
                    );
                }
            }
        }
        let mut button_hit = false;
        if hover && look_now.hover_buttons {
            let side = th.row.button_side;
            let accent = ui.visuals().selection.bg_fill;
            for (n, tip) in ["Connect", "Open SFTP", "Properties"]
                .into_iter()
                .enumerate()
            {
                let x = rect.right() - dots_w - 6.0 - side * (3 - n) as f32 - 3.0 * (2 - n) as f32;
                let b = egui::Rect::from_min_size(
                    egui::pos2(x, rect.center().y - 9.0),
                    egui::vec2(side - 4.0, 18.0),
                );
                let r = ui
                    .interact(b, ui.scope_id().with(("row button", i, n)), Sense::click())
                    .on_hover_text(crate::lang::tr(tip));
                let p = ui.painter();
                // One look for all three, like the icons in Settings: line
                // icons in the text colour, the theme accent on hover.
                let tone = if r.hovered() {
                    accent
                } else {
                    ui.visuals().weak_text_color()
                };
                if r.hovered() {
                    p.rect_filled(b, th.row.button_radius, accent.gamma_multiply(0.18));
                }
                let c = b.center();
                // A picked icon style (not the thin lines) draws its own icon.
                let icons = crate::iconset::current(ui);
                let key = ["Connect selected session", "Open SFTP", "Global Options…"][n];
                let picked = (!crate::iconset::is_plain(&icons.style))
                    .then(|| crate::iconset::icon(ui, &icons, key, true))
                    .flatten();
                if let Some(image) = picked {
                    image.paint_at(ui, egui::Rect::from_center_size(c, egui::Vec2::splat(14.0)));
                } else {
                    // The same size and weight for all three.
                    use crate::ui::Pic;
                    let pic = [Pic::Play, Pic::Queue, Pic::Gear][n];
                    let k = [0.72, 0.68, 0.8][n];
                    crate::ui::pic_sized(p, c, pic, tone, k);
                }
                if r.clicked() {
                    button_hit = true;
                    match n {
                        0 => actions.push(Action::Connect(vec![session.clone()])),
                        1 => actions.push(Action::Files(session.clone())),
                        _ => actions.push(Action::Edit(i)),
                    }
                }
            }
        }
        // ⋮ opens the same menu as a right click.
        let dots = egui::Rect::from_center_size(
            egui::pos2(rect.right() - dots_w / 2.0 - 1.0, rect.center().y),
            egui::vec2(dots_w, 22.0),
        );
        let dots_resp = ui
            .interact(dots, ui.scope_id().with(("row menu", i)), Sense::click())
            .on_hover_text(crate::lang::tr("More"));
        // The other looks keep a row calm until the pointer is on it.
        if ui.is_rect_visible(rect) && (style == CLASSIC || hover) {
            let c = if dots_resp.hovered() || hover {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color().gamma_multiply(0.8)
            };
            for dy in [-4.5, 0.0, 4.5] {
                ui.painter()
                    .circle_filled(dots.center() + egui::vec2(0.0, dy), 1.6, c);
            }
        }
        if dots_resp.clicked() {
            button_hit = true;
            if !self.selected.contains(&i) {
                self.selected = [i].into();
                self.anchor = Some(i);
            }
        }
        egui::Popup::menu(&dots_resp).show(|ui| self.session_menu(ui, i, folders, actions));
        if response.clicked() && !button_hit {
            let modifiers = ui.input(|input| input.modifiers);
            self.click_session(i, modifiers);
            if look_now.single_click == 1 && !modifiers.shift && !modifiers.command {
                self.open_in_active(&session, actions);
            }
        }
        // Acting on an unselected row selects just that row.
        if (response.secondary_clicked() || response.drag_started()) && !self.selected.contains(&i)
        {
            self.selected = [i].into();
            self.anchor = Some(i);
        }
        if response.dragged() {
            response.dnd_set_drag_payload(Dragged);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if response.double_clicked() && !button_hit && look_now.single_click == 0 {
            match self.settings.sessions_look.dblclick {
                1 => actions.push(Action::Files(session.clone())),
                2 => actions.push(Action::Edit(i)),
                3 => self.open_in_active(&session, actions),
                _ => actions.push(Action::Connect(vec![session.clone()])),
            }
        }
        response.context_menu(|ui| self.session_menu(ui, i, folders, actions));
    }

    fn session_menu(
        &self,
        ui: &mut egui::Ui,
        clicked: usize,
        folders: &[String],
        actions: &mut Vec<Action>,
    ) {
        let selected: Vec<usize> = self.selected.iter().copied().collect();
        let sessions: Vec<_> = selected
            .iter()
            .filter_map(|&i| self.store.sessions.get(i).cloned())
            .collect();
        let many = selected.len() > 1;
        if let Some(s) = self.store.sessions.get(clicked).filter(|_| !many) {
            let dot = crate::tabcolor::tab_color(&self.store.style_of(s))
                .unwrap_or(ui.visuals().weak_text_color());
            let detail = if s.user.is_empty() {
                s.host.clone()
            } else {
                format!("{}@{}", s.user, s.host)
            };
            crate::menu::header_sub(
                ui,
                crate::menu::Mark::Dot(dot),
                &s.name,
                &detail,
                &crate::lang::tr("Session Actions"),
            );
        }
        let connect = if many {
            format!("Connect {} Sessions", selected.len())
        } else {
            "Connect".into()
        };
        if crate::iconset::button(ui, "Connect selected session", &connect, true).clicked() {
            actions.push(Action::Connect(sessions.clone()));
        }
        if !many {
            if crate::iconset::button(ui, "Open SFTP", "Open SFTP", true).clicked()
                && let Some(s) = sessions.first()
            {
                actions.push(Action::Files(s.clone()));
            }
            if crate::iconset::button(ui, "Properties", "Host settings…", true).clicked() {
                actions.push(Action::Edit(clicked));
            }
            if sessions.first().is_some_and(crate::config::Session::is_ssh)
                && crate::iconset::button(ui, "Lock xTemir", "Install SSH key on server…", true)
                    .on_hover_text(crate::lang::tr(
                        "Makes a key for xTemir and puts it on the server (like ssh-copy-id). \
                         The password is asked once.",
                    ))
                    .clicked()
            {
                actions.push(Action::InstallKey(clicked));
            }
            let fav = s_favorite(&self.store.sessions, clicked);
            if crate::menu::Item::new("Favorite", crate::lang::tr("Favorite"))
                .radio(fav)
                .show(ui)
                .clicked()
            {
                actions.push(Action::Favorite(clicked));
            }
            if crate::iconset::button(ui, "Duplicate", "Duplicate…", true).clicked() {
                actions.push(Action::Duplicate(clicked));
            }
            if crate::iconset::button(ui, "Set Color", "Set Color…", true).clicked() {
                actions.push(Action::SetColor(crate::app::ColorTarget::Session(clicked)));
            }
            if crate::iconset::button(ui, "Add Tag", "Add tag…", true).clicked() {
                actions.push(Action::AddTag(clicked));
            }
        }
        let running = selected.iter().any(|&i| {
            self.store.sessions.get(i).is_some_and(|s| {
                self.tabs
                    .iter()
                    .any(|t| t.session.name == s.name && t.session.host == s.host && t.is_running())
            })
        });
        if crate::iconset::button(ui, "Disconnect", "Disconnect", running).clicked() {
            actions.push(Action::DisconnectSessions(selected.clone()));
        }
        let ssh: Vec<_> = sessions.iter().filter(|s| s.is_ssh()).cloned().collect();
        if !ssh.is_empty()
            && crate::iconset::button(ui, "Snippet", "Run a script…", true)
                .on_hover_text(crate::lang::tr("Runs a snippet or a script on these hosts"))
                .clicked()
        {
            actions.push(Action::ScriptOnHosts(ssh));
        }
        crate::menu::separator(ui);
        if crate::iconset::button(ui, "Group Selected", "Group Selected…", true).clicked() {
            actions.push(Action::NewFolder(String::new(), selected.clone()));
        }
        crate::iconset::submenu(ui, "Move to", &crate::lang::tr("Move to"), |ui| {
            if crate::menu::Item::new("Group", crate::lang::tr("(no group)"))
                .show(ui)
                .clicked()
            {
                actions.push(Action::Move(selected.clone(), String::new()));
            }
            for folder in folders {
                if crate::menu::Item::new("Group", folder.as_str())
                    .show(ui)
                    .clicked()
                {
                    actions.push(Action::Move(selected.clone(), folder.clone()));
                }
            }
        });
        crate::menu::separator(ui);
        if crate::iconset::danger(ui, "Delete", "Delete…", true).clicked() {
            actions.push(Action::Delete(selected));
        }
    }
}

fn s_favorite(sessions: &[crate::config::Session], i: usize) -> bool {
    sessions.get(i).is_some_and(|s| s.favorite)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_exist_in_the_built_in_fonts() {
        use skrifa::MetadataProvider;

        let definitions = egui::FontDefinitions::default();
        let fonts = &definitions.families[&egui::FontFamily::Proportional];
        let missing: Vec<&&str> = crate::icons::GLYPHS
            .iter()
            .chain(&["⏶", "⏷", "★", "⬆", "⟳", "➡", "⬅", "📄", "×"])
            .filter(|s| {
                let c = s.chars().next().unwrap_or(' ');
                !fonts.iter().any(|name| {
                    let data = &definitions.font_data[name];
                    skrifa::FontRef::from_index(AsRef::<[u8]>::as_ref(&*data.font), data.index)
                        .is_ok_and(|font| font.charmap().map(c).is_some())
                })
            })
            .collect();
        assert!(missing.is_empty(), "missing glyphs: {missing:?}");
    }
}
