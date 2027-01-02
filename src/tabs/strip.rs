//! Drawing of the tab bar.

use eframe::egui::{self, Color32, Sense};

use super::NewsKind;
use super::style::{Close, Look, Prod, Proto, Width};
use crate::app::{Action, App, Content, Tab, outline_icon_scaled};
use crate::settings::Side;
use crate::theme;

/// What is carried while a tab is dragged: its id.
struct DraggedTab(u64);

/// Widest name of a tab of automatic width, and of a pinned tab.
const NAME_WIDTH: f32 = 180.0;
const PINNED_NAME_WIDTH: f32 = 64.0;

/// A small ring that fills as a file transfer goes on, in place of the
/// status dot of a tab.
fn transfer_ring(ui: &egui::Ui, center: egui::Pos2, done: f32) {
    let r = 5.0;
    let track = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter()
        .circle_stroke(center, r, egui::Stroke::new(2.0, track));
    let steps = 24;
    let end = (done.clamp(0.0, 1.0) * steps as f32).round() as usize;
    let points: Vec<egui::Pos2> = (0..=end)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * k as f32 / steps as f32;
            center + egui::vec2(a.cos(), a.sin()) * r
        })
        .collect();
    if points.len() > 1 {
        ui.painter().add(egui::Shape::line(
            points,
            egui::Stroke::new(2.0, crate::menu::accent()),
        ));
    }
}

/// Cuts a name to `max` points, keeping the number of the tab (`suffix`); the
/// tooltip has all of it.
fn fit(ui: &egui::Ui, name: &str, suffix: &str, font: &egui::FontId, max: f32) -> String {
    let width = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    let full = format!("{name}{suffix}");
    if width(&full) <= max {
        return full;
    }
    let ends: Vec<usize> = name.char_indices().map(|(i, _)| i).collect();
    // The most characters that fit, but never less than one.
    let (mut low, mut high) = (1, ends.len().saturating_sub(1).max(1));
    while low < high {
        let mid = (low + high).div_ceil(2);
        if width(&format!("{}…{suffix}", &name[..ends[mid]])) <= max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let end = ends.get(low).copied().unwrap_or(name.len());
    format!("{}…{suffix}", &name[..end])
}

/// The icon of what a tab holds, when it is not a terminal or files.
fn kind_icon(tab: &Tab) -> Option<&'static str> {
    match tab.content {
        Content::Dashboard => Some("tb-dashboard"),
        Content::Hub | Content::Files(_) | Content::Asleep { files: true } => None,
        _ => match tab.session.protocol.as_str() {
            "rdp" => Some("tb-device-desktop"),
            "vnc" => Some("tb-devices-pc"),
            "serial" => Some("tb-plug"),
            _ => None,
        },
    }
}

/// `c`, moved towards the text colour until it reads on `back` with a contrast
/// of at least `want`.
fn readable(c: Color32, back: Color32, text: Color32, want: f32) -> Color32 {
    (0..=10)
        .map(|k| c.lerp_to_gamma(text, k as f32 / 10.0))
        .find(|c| theme::contrast(*c, back) >= want)
        .unwrap_or(text)
}

/// The dot of a tab in the background where something happened.
fn news_dot(ui: &egui::Ui, center: egui::Pos2, kind: NewsKind, accent: Color32, back: Color32) {
    let c = match kind {
        NewsKind::None => return,
        NewsKind::Output => accent,
        NewsKind::Bell => theme::warn(),
    };
    ui.painter().circle_filled(center, 4.5, back);
    ui.painter().circle_filled(center, 3.0, c);
}

impl App {
    /// The tabs, and a list of all of them for when they do not fit.
    pub(crate) fn tab_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut pick = None;
        let labels = self.tab_labels();
        let vertical = self.settings.tab_bar.is_vertical();
        let mut head = |this: &mut Self, ui: &mut egui::Ui, actions: &mut Vec<Action>| {
            if !this.show_manager {
                // The session list is hidden: a small menu connects quickly.
                let folders = this.store.all_folders();
                ui.menu_button(
                    egui::RichText::new(crate::lang::tr("Sessions")).size(12.0),
                    |ui| {
                        ui.set_min_width(180.0);
                        egui::ScrollArea::vertical()
                            .max_height(420.0)
                            .show(ui, |ui| {
                                if this.store.sessions.is_empty() {
                                    ui.weak(crate::lang::tr("No sessions yet"));
                                }
                                this.quick_menu(ui, "", &folders, actions);
                            });
                    },
                )
                .response
                .on_hover_text(crate::lang::tr("Connect to a session"));
            }
            ui.menu_button(egui::RichText::new("▼").size(9.0), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        for (i, label) in labels.iter().enumerate() {
                            let color = this.tabs.get(i).map_or(theme::ok(), |t| t.phase().color());
                            let row = ui.horizontal(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(egui::vec2(10.0, 16.0), Sense::hover());
                                ui.painter().circle_filled(dot.center(), 4.0, color);
                                if let Some(tab) = this.tabs.get(i) {
                                    let at = dot.center() + egui::vec2(4.0, -4.0);
                                    let back = ui.visuals().window_fill;
                                    let accent = crate::menu::accent();
                                    news_dot(ui, at, tab.news.kind, accent, back);
                                }
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 22.0),
                                    Sense::click(),
                                );
                                if i == this.active || resp.hovered() {
                                    let v = ui.visuals();
                                    let fill = if i == this.active {
                                        v.window_fill.lerp_to_gamma(v.selection.bg_fill, 0.18)
                                    } else {
                                        v.widgets.hovered.weak_bg_fill
                                    };
                                    ui.painter().rect_filled(rect, 4.0, fill);
                                }
                                let font = egui::TextStyle::Button.resolve(ui.style());
                                let galley = ui.painter().layout(
                                    label.to_string(),
                                    font,
                                    ui.visuals().text_color(),
                                    (rect.width() - 10.0).max(10.0),
                                );
                                let galley = if galley.rows.len() > 1 {
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        label.to_string(),
                                        egui::TextStyle::Button.resolve(ui.style()),
                                        ui.visuals().text_color(),
                                    );
                                    job.wrap.max_width = (rect.width() - 10.0).max(10.0);
                                    job.wrap.max_rows = 1;
                                    job.wrap.break_anywhere = true;
                                    ui.fonts_mut(|f| f.layout_job(job))
                                } else {
                                    galley
                                };
                                let pos = egui::pos2(
                                    rect.left() + 4.0,
                                    rect.center().y - galley.size().y / 2.0,
                                );
                                ui.painter().galley(pos, galley, ui.visuals().text_color());
                                resp.on_hover_text(label)
                            });
                            if row.inner.clicked() {
                                pick = Some(i);
                                ui.close();
                            }
                        }
                    });
                if !this.closed_tabs.is_empty()
                    && crate::menu::Item::new("Reconnect", crate::lang::tr("Reopen Closed Tab"))
                        .keys(&this.shortcut_text("reopen_tab"))
                        .show(ui)
                        .clicked()
                {
                    actions.push(Action::ReopenTab);
                    ui.close();
                }
                if this.tabs.is_empty() {
                    ui.weak(crate::lang::tr("No tabs"));
                } else {
                    ui.separator();
                    if crate::iconset::button(ui, "Close All Tabs", "Close All Tabs", true)
                        .clicked()
                    {
                        actions.push(Action::CloseTabs(super::unpinned(&this.tabs)));
                        ui.close();
                    }
                }
            });
        };
        if vertical {
            ui.horizontal(|ui| head(self, ui, actions));
            ui.add_space(2.0);
            self.tab_strip(ui, actions, &labels);
        } else {
            ui.horizontal(|ui| {
                head(self, ui, actions);
                self.tab_strip(ui, actions, &labels);
            });
        }
        if let Some(i) = pick {
            self.active = i;
            self.focus_terminal = true;
        }
    }

    /// Where the tab bar is.
    pub(crate) fn tab_bar_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        crate::iconset::submenu(ui, "Tab Bar Position", "Tab Bar Position", |ui| {
            crate::menu::section(ui, "Tab bar");
            for side in Side::ALL {
                let on = self.settings.tab_bar == side;
                if crate::menu::Item::new("", crate::lang::tr(side.name()))
                    .radio(on)
                    .show(ui)
                    .clicked()
                {
                    actions.push(Action::TabBar(side));
                    ui.close();
                }
            }
        });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, labels: &[String]) {
        let side = self.settings.tab_bar;
        let vertical = side.is_vertical();
        // The wheel scrolls the tabs sideways, and a tab that is chosen (or opened)
        // is brought into view.
        let wheel = if !vertical && ui.rect_contains_pointer(ui.max_rect()) {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        // Arrow buttons appear when the tabs do not fit.
        let layout_id = ui.make_persistent_id("tabs layout");
        let (overflow, offset, view) = ui
            .data_mut(|d| d.get_temp::<(bool, f32, egui::Rect)>(layout_id))
            .unwrap_or((false, 0.0, egui::Rect::NOTHING));
        // Also once more when the arrows appear: they take room from the tabs,
        // and the end of the tab that was just opened would be cut off.
        let seen_id = ui.make_persistent_id("tabs seen");
        let seen = (self.active, self.tabs.len(), overflow);
        let changed = ui.data_mut(|d| d.get_temp::<(usize, usize, bool)>(seen_id)) != Some(seen);
        ui.data_mut(|d| d.insert_temp(seen_id, seen));
        let mut jump = None;
        if overflow && !vertical {
            if ui
                .add(egui::Button::new("<").frame(false).small())
                .on_hover_text(crate::lang::tr("Scroll tabs left"))
                .clicked()
            {
                jump = Some((offset - 240.0).max(0.0));
            }
            if ui
                .add(egui::Button::new(">").frame(false).small())
                .on_hover_text(crate::lang::tr("Scroll tabs right"))
                .clicked()
            {
                jump = Some(offset + 240.0);
            }
        }

        let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let default_tab = crate::tabcolor::parse(&self.settings.tab_color);
        let size = self.settings.tab_size.clamp(0.7, 1.8);
        let tb = self.settings.tabbar.clone();
        let look = tb.look;
        let tt = self.tab_theme.on(&theme::current());
        let accent = crate::tabcolor::parse(&tb.accent).unwrap_or(tt.accent);
        let protos: Vec<String> = self
            .tabs
            .iter()
            .map(|t| {
                if matches!(t.content, Content::Dashboard) {
                    return String::new();
                }
                let label = self
                    .plugins
                    .iter()
                    .find(|p| p.manifest.protocol == t.session.protocol)
                    .map(|p| p.label().to_string());
                super::style::proto_label(&t.session, label.as_deref())
            })
            .collect();
        let colors: Vec<Option<Color32>> = self
            .tabs
            .iter()
            .map(|t| crate::tabcolor::tab_color(&self.store.style_of(&t.session)).or(default_tab))
            .collect();
        // A tab of a PROD-like session is red, whatever its own color.
        let alerts: Vec<Option<Color32>> = self
            .tabs
            .iter()
            .map(|t| {
                t.session
                    .alert_tag()
                    .filter(|a| a.banner && tb.prod != Prod::Off)
                    .map(|a| crate::config::def_color(&a))
            })
            .collect();
        let dragging = egui::DragAndDrop::payload::<DraggedTab>(ui.ctx()).map(|d| d.0);
        // A tab held near an end of the bar scrolls it.
        let mut drag_scroll = egui::Vec2::ZERO;
        if dragging.is_some()
            && let Some(p) = ui.input(|i| i.pointer.interact_pos())
            && view.expand(24.0).contains(p)
        {
            let (at, start, end) = if vertical {
                (p.y, view.top(), view.bottom())
            } else {
                (p.x, view.left(), view.right())
            };
            let step = if at < start + 28.0 {
                8.0
            } else if at > end - 28.0 {
                -8.0
            } else {
                0.0
            };
            if step != 0.0 {
                drag_scroll = if vertical {
                    egui::vec2(0.0, step)
                } else {
                    egui::vec2(step, 0.0)
                };
                ui.ctx().request_repaint();
            }
        }
        // Where each tab was drawn, for dropping a dragged tab.
        let mut slots: Vec<(u64, egui::Rect)> = Vec::new();

        // The + button stays outside the part that scrolls.
        let mut area = if vertical {
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height((ui.available_height() - 28.0).max(40.0))
        } else {
            egui::ScrollArea::horizontal().max_width((ui.available_width() - 30.0).max(40.0))
        }
        .scroll_bar_visibility(if vertical {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        });
        if let Some(x) = jump {
            area = area.horizontal_scroll_offset(x);
        }
        let out = area.show(ui, |ui| {
            if wheel != 0.0 {
                ui.scroll_with_delta(egui::vec2(wheel, 0.0));
            }
            if drag_scroll != egui::Vec2::ZERO {
                ui.scroll_with_delta(drag_scroll);
            }
            let body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = if vertical {
                    egui::vec2(4.0, 2.0)
                } else {
                    egui::vec2(2.0, 2.0)
                };
                // Tab size: the text and the room around it grow together.
                let compact = look == Look::Compact;
                let scale = if compact { size * 0.92 } else { size };
                for id in [egui::TextStyle::Body, egui::TextStyle::Button] {
                    if let Some(f) = ui.style_mut().text_styles.get_mut(&id) {
                        f.size *= scale;
                    }
                }
                let pad_y = ((if compact { 1.5 } else { 4.0 }) * size).round() as i8;
                let pad_x = ((if compact { 7.0 } else { 9.0 }) * size).round() as i8;
                let line_h = (if compact { 14.0 } else { 16.0 }) * size;
                let radius = match look {
                    Look::Classic => {
                        egui::CornerRadius::same((12.0 * size).round().min(40.0) as u8)
                    }
                    Look::Compact => {
                        egui::CornerRadius::same(tt.radius.round().clamp(0.0, 5.0) as u8)
                    }
                    Look::Minimal => egui::CornerRadius::ZERO,
                };
                let visuals = ui.visuals().clone();
                let full = ui.available_width();
                let fixed_w = tb.width == Width::Fixed;
                let ranged = tb.width == Width::Range;
                for (i, tab) in self.tabs.iter().enumerate() {
                    let current = i == self.active;
                    let pinned = tab.pinned;
                    let color = colors[i];
                    // How far a file transfer of an SFTP tab has come.
                    let transfer = match &tab.content {
                        Content::Files(view) => view.progress(),
                        _ => None,
                    };
                    // Painted under the tab once its size and hover are known.
                    let back = ui.painter().add(egui::Shape::Noop);
                    // Room taken by all but the name, as of the last frame.
                    let extra_id = egui::Id::unique(("tab extra", tab.id));
                    let extra = ui
                        .data(|d| d.get_temp::<f32>(extra_id))
                        .unwrap_or(70.0 * size);
                    let frame = egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let row_left = ui.cursor().left();
                                if vertical {
                                    ui.set_width(ui.available_width());
                                } else if fixed_w && !pinned {
                                    ui.set_width(
                                        (tb.fixed_width - 2.0 * f32::from(pad_x)).max(60.0),
                                    );
                                } else if ranged && !pinned {
                                    ui.set_min_width(
                                        (tb.min_width - 2.0 * f32::from(pad_x)).max(40.0),
                                    );
                                }
                                // Whether the pointer is over this tab (as of the last frame).
                                let rect_id = egui::Id::unique(("tab rect", tab.id));
                                let over = ui
                                    .data(|d| d.get_temp::<egui::Rect>(rect_id))
                                    .zip(ui.input(|i| i.pointer.hover_pos()))
                                    .is_some_and(|(r, p)| r.contains(p));
                                // What the state icon and the name are read on.
                                let back_c = match alerts[i] {
                                    Some(c) if look != Look::Minimal => {
                                        let t = if current { 0.45 } else { 0.22 };
                                        visuals.panel_fill.lerp_to_gamma(c, t)
                                    }
                                    _ => visuals.panel_fill,
                                };
                                let state = match tab.content {
                                    Content::Asleep { .. } => tt.dim,
                                    _ => tab.phase().dot_color(),
                                };
                                let state = readable(state, back_c, tt.text, 3.0);
                                let news_c = readable(accent, back_c, tt.text, 3.0);
                                let mut news_at = None;
                                // A pinned tab has no close button.
                                let close_shown = tb.close != Close::Hover || current || over;
                                let close_left = tb.close == Close::Left;
                                let close_fn = |ui: &mut egui::Ui| -> egui::Response {
                                    let (r, resp) = ui.allocate_exact_size(
                                        egui::vec2(12.0 * size, line_h),
                                        Sense::click(),
                                    );
                                    if close_shown {
                                        ui.painter().text(
                                            r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "×",
                                            egui::FontId::proportional(14.0 * size),
                                            if resp.hovered() { tt.text } else { tt.dim },
                                        );
                                    }
                                    resp
                                };
                                let mut left_close = None;
                                if close_left && !pinned {
                                    left_close = Some(close_fn(ui));
                                }
                                let icon_tip = match tab.content {
                                    Content::Files(_) | Content::Asleep { files: true } => {
                                        "Open SFTP"
                                    }
                                    Content::Hub => "Modern Hub",
                                    _ => "New Local Terminal",
                                };
                                let kind = kind_icon(tab);
                                let picked = (self.settings.tab_icons && kind.is_none())
                                    .then(|| {
                                        let icons = crate::iconset::current(ui);
                                        (!crate::iconset::is_plain(&icons.style))
                                            .then(|| {
                                                crate::iconset::icon(ui, &icons, icon_tip, true)
                                            })
                                            .flatten()
                                    })
                                    .flatten();
                                // The state is the colour of the drawn icon; with
                                // a picture or without icons it is a dot.
                                let tinted =
                                    tb.host_dot && self.settings.tab_icons && picked.is_none();
                                let proto_dot = tb.proto == Proto::Dot && !protos[i].is_empty();
                                if transfer.is_some() || proto_dot || (tb.host_dot && !tinted) {
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, line_h),
                                        Sense::hover(),
                                    );
                                    if let Some(done) = transfer {
                                        transfer_ring(ui, dot.center(), done);
                                    } else {
                                        let c = if proto_dot {
                                            tt.proto_color(&protos[i])
                                        } else {
                                            state
                                        };
                                        ui.painter().circle_filled(dot.center(), 3.5, c);
                                    }
                                    news_at = Some(dot.center() + egui::vec2(3.5, -4.5));
                                }
                                if self.settings.tab_icons {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(16.0 * size, line_h),
                                        Sense::hover(),
                                    );
                                    let r = egui::Rect::from_center_size(
                                        r.center(),
                                        egui::Vec2::splat(16.0 * size),
                                    );
                                    let plain =
                                        matches!(tab.content, Content::Dashboard | Content::Hub);
                                    let ink = if tinted && !plain {
                                        state
                                    } else {
                                        visuals.weak_text_color()
                                    };
                                    if let Some(image) = picked {
                                        image.paint_at(ui, r);
                                    } else if let Some(kind) = kind {
                                        crate::kindicon::draw(ui, r.expand(size), kind, ink);
                                    } else {
                                        outline_icon_scaled(
                                            ui.painter(),
                                            r.center(),
                                            icon_tip,
                                            ink,
                                            size,
                                        );
                                    }
                                    news_at = Some(r.right_top() + egui::vec2(-1.0, 1.0));
                                }
                                // The tags come before the name: a thin outline.
                                // Only as many as leave room for the name, where
                                // the width of a tab has a limit.
                                let alert_name = alerts[i].and_then(|_| {
                                    tab.session.alert_tag().map(|t| t.name.to_uppercase())
                                });
                                let wide = |ui: &egui::Ui, text: &str, font: f32, pad: f32| {
                                    ui.painter()
                                        .layout_no_wrap(
                                            text.to_string(),
                                            egui::FontId::proportional(font),
                                            Color32::WHITE,
                                        )
                                        .size()
                                        .x
                                        + 2.0 * pad
                                        + 6.0
                                };
                                let inner = if vertical {
                                    Some(full)
                                } else if fixed_w {
                                    Some(tb.fixed_width)
                                } else if ranged {
                                    Some(tb.max_width)
                                } else {
                                    None
                                };
                                let mut room = inner.map_or(f32::INFINITY, |w| {
                                    let used = ui.cursor().left() - row_left;
                                    let close = if close_left { 0.0 } else { 12.0 * size + 6.0 };
                                    w - 2.0 * f32::from(pad_x) - used - close - 56.0 * size
                                });
                                let chip_w = alert_name
                                    .as_deref()
                                    .map_or(0.0, |n| wide(ui, n, 8.5 * size.max(0.9), 5.0));
                                // Too narrow for the word: PROD is a dot then.
                                let prod_dot = tb.prod == Prod::Dot || chip_w > room;
                                room -= if prod_dot { 14.0 } else { chip_w };
                                if self.settings.tag_cfg.tab_show && !pinned {
                                    for tag in tab.session.tag_list() {
                                        if !crate::config::tag_def(&tag).is_none_or(|d| d.on_tab) {
                                            continue;
                                        }
                                        // The alert tag (PROD) is drawn once, by
                                        // its own setting.
                                        if tab.session.alert_tag().is_some_and(|a| {
                                            a.banner && a.name.eq_ignore_ascii_case(&tag)
                                        }) {
                                            continue;
                                        }
                                        let look = crate::config::tag_look(&tag, true);
                                        let c = look.border.gamma_multiply(look.opacity);
                                        let need = wide(ui, &tag, look.font * size, 5.0);
                                        if need > room {
                                            break;
                                        }
                                        room -= need;
                                        let stroke = if self.settings.tag_cfg.tab_border {
                                            egui::Stroke::new(1.0, c)
                                        } else {
                                            egui::Stroke::NONE
                                        };
                                        egui::Frame::new()
                                            .stroke(stroke)
                                            .fill(
                                                look.fill.map_or(egui::Color32::TRANSPARENT, |f| {
                                                    f.gamma_multiply(look.opacity)
                                                }),
                                            )
                                            .corner_radius(4.0)
                                            .inner_margin(egui::Margin::symmetric(4, 0))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(tag)
                                                        .size(look.font * size)
                                                        .strong()
                                                        .color(c),
                                                );
                                            });
                                    }
                                }
                                let limit = if pinned {
                                    PINNED_NAME_WIDTH * size
                                } else if vertical {
                                    full - extra
                                } else if ranged {
                                    tb.max_width - extra
                                } else if fixed_w {
                                    tb.fixed_width - extra
                                } else {
                                    NAME_WIDTH * size
                                }
                                .max(30.0);
                                let font = egui::TextStyle::Body.resolve(ui.style());
                                let name = tab.title();
                                let suffix = labels[i].strip_prefix(&name).unwrap_or_default();
                                let shown = fit(ui, &name, suffix, &font, limit);
                                let title = ui.add(
                                    egui::Label::new(egui::RichText::new(shown).font(font).color(
                                        if current || over {
                                            tt.text
                                        } else {
                                            readable(tt.dim, back_c, tt.text, 4.5)
                                        },
                                    ))
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .selectable(false)
                                    .sense(Sense::click_and_drag()),
                                );
                                if let Some(done) = transfer {
                                    ui.label(
                                        egui::RichText::new(format!("{:.0}%", done * 100.0))
                                            .small()
                                            .strong()
                                            .color(crate::menu::accent()),
                                    );
                                }
                                if !pinned {
                                    let chip =
                                        |ui: &mut egui::Ui, text: &str, c: Color32, solid: bool| {
                                            let fill =
                                                if solid { c } else { c.gamma_multiply(0.22) };
                                            let ink = if solid { theme::on(c) } else { c };
                                            egui::Frame::new()
                                                .fill(fill)
                                                .corner_radius(4.0)
                                                .inner_margin(egui::Margin::symmetric(
                                                    5,
                                                    i8::from(!compact),
                                                ))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(text)
                                                            .size(8.5 * size.max(0.9))
                                                            .strong()
                                                            .color(ink),
                                                    );
                                                });
                                        };
                                    if let Some(name) = &alert_name {
                                        if prod_dot {
                                            let (r, _) = ui.allocate_exact_size(
                                                egui::vec2(8.0, line_h),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(r.center(), 3.5, tt.prod);
                                        } else {
                                            chip(ui, name, tt.prod, true);
                                        }
                                    }
                                    if !protos[i].is_empty() {
                                        match tb.proto {
                                            Proto::Text => {
                                                ui.label(
                                                    egui::RichText::new(format!("• {}", protos[i]))
                                                        .size(11.0 * size)
                                                        .color(tt.dim),
                                                );
                                            }
                                            Proto::Badge => {
                                                chip(
                                                    ui,
                                                    &protos[i].to_uppercase(),
                                                    tt.proto_color(&protos[i]),
                                                    false,
                                                );
                                            }
                                            Proto::Dot | Proto::Off => {}
                                        }
                                    }
                                }
                                if pinned {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(12.0 * size, line_h),
                                        Sense::hover(),
                                    );
                                    let r = egui::Rect::from_center_size(
                                        r.center(),
                                        egui::Vec2::splat(12.0 * size),
                                    );
                                    crate::kindicon::draw(ui, r, "tb-pinned", tt.dim);
                                }
                                let at = news_at.unwrap_or_else(|| {
                                    title.rect.left_top() + egui::vec2(-4.0, 2.0)
                                });
                                news_dot(ui, at, tab.news.kind, news_c, back_c);
                                // Room of everything but the name, for the next frame.
                                // (The cursor, not the width: a wide tab has empty room.)
                                let after = ui.cursor().left() - 6.0 - title.rect.right();
                                let close_w = if pinned || close_left {
                                    0.0
                                } else {
                                    12.0 * size + 6.0
                                };
                                let extra = title.rect.left() - row_left
                                    + after.max(0.0)
                                    + close_w
                                    + 2.0 * f32::from(pad_x);
                                ui.data_mut(|d| d.insert_temp(extra_id, extra));
                                if let Some(left) = left_close {
                                    Some(left)
                                } else if pinned {
                                    None
                                } else if vertical || fixed_w {
                                    Some(
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| close_fn(ui),
                                        )
                                        .inner,
                                    )
                                } else {
                                    Some(close_fn(ui))
                                }
                            })
                            .inner
                        });
                    let close = frame.inner;
                    let rect = frame.response.rect;
                    let hovered = ui
                        .input(|i| i.pointer.hover_pos())
                        .is_some_and(|p| rect.contains(p));
                    let fill = if look == Look::Minimal {
                        Color32::TRANSPARENT
                    } else if let Some(c) = alerts[i] {
                        visuals
                            .panel_fill
                            .lerp_to_gamma(c, if current { 0.45 } else { 0.22 })
                    } else if let Some(c) = color {
                        let alpha: u8 = if current {
                            60
                        } else if hovered {
                            40
                        } else {
                            20
                        };
                        visuals
                            .panel_fill
                            .lerp_to_gamma(c, f32::from(alpha) / 255.0)
                    } else if current {
                        tt.active
                    } else if hovered {
                        tt.hover
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique(("tab rect", tab.id)), rect));
                    ui.painter()
                        .set(back, egui::Shape::rect_filled(rect, radius, fill));
                    if let Some(c) = color
                        && look != Look::Minimal
                    {
                        ui.painter().rect_stroke(
                            rect.shrink(0.75),
                            radius,
                            egui::Stroke::new(
                                if current { 1.8 } else { 1.0 },
                                if current { c } else { c.gamma_multiply(0.6) },
                            ),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if dragging == Some(tab.id) {
                        ui.painter().rect_stroke(
                            rect.shrink(1.0),
                            radius,
                            egui::Stroke::new(1.5, visuals.selection.bg_fill),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // A line under the tab: red for PROD, else by the look.
                    let line = |inset: f32, width: f32, c: Color32| {
                        let line = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + inset, rect.bottom() - width),
                            egui::pos2(rect.right() - inset, rect.bottom()),
                        );
                        ui.painter().rect_filled(line, 1.0, c);
                    };
                    let mark = color.unwrap_or(accent);
                    match (alerts[i], look) {
                        (Some(c), Look::Minimal) if current => line(0.0, 3.0, c),
                        (Some(c), _) => line(0.0, 2.0, c),
                        (None, Look::Classic) if current => line(14.0, 2.0, accent),
                        (None, Look::Minimal) if current => line(0.0, 3.0, mark),
                        (None, Look::Minimal) if hovered => line(0.0, 2.0, tt.border),
                        (None, Look::Minimal) => {
                            if let Some(c) = color {
                                line(0.0, 1.0, c.gamma_multiply(0.6));
                            }
                        }
                        _ => {}
                    }
                    slots.push((tab.id, rect));
                    if current && changed {
                        ui.scroll_to_rect(rect, None);
                    }
                    // The whole tab answers, not only its text: a right-click on
                    // the padding or the icon opens the menu too. The close
                    // button sits under it and is told apart by position.
                    let whole = ui.interact(
                        rect,
                        ui.scope_id().with(("tab", tab.id)),
                        Sense::click_and_drag(),
                    );
                    let on_close = close.as_ref().is_some_and(|close| {
                        whole
                            .interact_pointer_pos()
                            .or_else(|| ui.input(|i| i.pointer.interact_pos()))
                            .is_some_and(|p| close.rect.contains(p))
                    });
                    whole.dnd_set_drag_payload(DraggedTab(tab.id));
                    if !on_close
                        && (whole.clicked() || whole.secondary_clicked() || whole.drag_started())
                    {
                        self.active = i;
                        self.focus_terminal = true;
                    }
                    // A pinned tab is not closed by a middle click.
                    if (whole.middle_clicked() && !on_close && !pinned)
                        || close.is_some_and(|c| c.clicked())
                        || (whole.clicked() && on_close)
                    {
                        actions.push(Action::CloseTab(tab.id));
                    }
                    let mut tip = format!("{}\n{}", labels[i], super::session_detail(&tab.session));
                    let tags = tab.session.tag_list();
                    if !tags.is_empty() {
                        tip.push_str(&format!("\n{}", tags.join(", ")));
                    }
                    let note = match (&tab.content, tab.news.kind) {
                        (Content::Asleep { .. }, _) => "This tab is not connected yet.",
                        (_, NewsKind::Output) => "New output",
                        (_, NewsKind::Bell) => "The bell rang",
                        _ => "",
                    };
                    if !note.is_empty() {
                        tip.push_str(&format!("\n{}", crate::lang::tr(note)));
                    }
                    let title = whole.on_hover_text(tip);
                    let dot = color.unwrap_or(tab.status_color());
                    title.context_menu(|ui| {
                        self.tab_menu(ui, actions, tab, &labels[i], dot, i, &ids);
                    });
                }
            };
            if vertical {
                ui.vertical(body);
            } else {
                ui.horizontal(body);
            }
        });
        let was = overflow;
        let overflow = !vertical && out.content_size.x > out.inner_rect.width() + 1.0;
        if overflow != was {
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| {
            d.insert_temp(
                layout_id,
                (overflow, out.state.clamped_offset().x, out.inner_rect),
            )
        });
        let plus = egui::Button::new("+").frame(false);
        let plus = if vertical {
            ui.add(plus.min_size(egui::vec2(ui.available_width(), 22.0)))
        } else {
            ui.add(plus)
        };
        if plus
            .on_hover_text(crate::lang::tr("Quick Connect"))
            .clicked()
        {
            actions.push(Action::QuickConnect);
        }

        // A tab being dragged: show where it would land, and put it there
        // when it is let go.
        let Some(tab) = dragging else {
            return;
        };
        let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let strip = out.inner_rect.expand(12.0);
        if !strip.contains(pointer) {
            return;
        }
        let along = |p: egui::Pos2| if vertical { p.y } else { p.x };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            ui.scope_id().with("tab drop"),
        ));
        let accent = ui.visuals().selection.bg_fill;
        let gap = slots
            .iter()
            .filter(|(_, r)| along(r.center()) < along(pointer))
            .count();
        let pinned_tabs = self.tabs.iter().filter(|t| t.pinned).count();
        let dragged_pinned = self.tabs.iter().any(|t| t.id == tab && t.pinned);
        let gap = super::clamp_to_zone(gap, dragged_pinned, pinned_tabs);
        let line_at = if gap == 0 {
            slots.first().map(|(_, r)| along(r.min) - 1.0)
        } else {
            slots.get(gap - 1).map(|(_, r)| along(r.max) + 1.0)
        };
        if let Some(at) = line_at {
            let cross = slots
                .get(gap.min(slots.len().saturating_sub(1)))
                .map(|(_, r)| *r)
                .unwrap_or(out.inner_rect);
            let line = if vertical {
                egui::Rect::from_min_max(
                    egui::pos2(cross.left() - 2.0, at - 1.5),
                    egui::pos2(cross.right() + 2.0, at + 1.5),
                )
            } else {
                egui::Rect::from_min_max(
                    egui::pos2(at - 1.5, cross.top() - 2.0),
                    egui::pos2(at + 1.5, cross.bottom() + 2.0),
                )
            };
            painter.rect_filled(line, 1.5, accent);
        }
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            let before = slots.get(gap).map(|(id, _)| *id);
            actions.push(Action::MoveTab(tab, before));
        }
    }
}
