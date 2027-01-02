//! The tab bar: the strip of tabs, the right-click menu of a tab, pinning,
//! dragging and reopening. The looks and colours are in `style`.

use eframe::egui::{self, Color32, Sense};

use crate::app::{Action, App, ColorTarget, Content, PaneCmd, Tab, menu_detail, outline_icon};
use crate::config::Session;
use crate::settings::Side;
use crate::theme;

pub mod style;

/// What is carried while a tab is dragged: its id.
struct DraggedTab(u64);

/// What a tab is connected to, for its tooltip.
fn session_detail(s: &Session) -> String {
    if s.is_local() {
        crate::lang::tr("Local terminal")
    } else if s.is_serial() {
        format!("{} {} baud", s.serial_port, s.baud)
    } else if s.user.is_empty() {
        format!("{}:{}", s.host, s.port)
    } else {
        format!("{}@{}:{}", s.user, s.host, s.port)
    }
}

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

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(max - 1).collect();
        cut.push('…');
        cut
    }
}

impl App {
    /// The names of the tabs. Tabs of one session get 1, 2, 3, ... after the name.
    pub(crate) fn tab_labels(&self) -> Vec<String> {
        self.tabs
            .iter()
            .map(|t| {
                let title = t.title();
                let same = self.tabs.iter().filter(|o| o.title() == title).count();
                if same > 1 {
                    format!("{title} {}", t.number)
                } else {
                    title
                }
            })
            .collect()
    }

    /// Moves a dragged tab before another one, or to the end; the tab in use
    /// stays in use.
    pub(crate) fn move_tab(&mut self, tab: u64, before: Option<u64>) {
        if before == Some(tab) {
            return;
        }
        let Some(from) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        let active = self.tabs.get(self.active).map(|t| t.id);
        let moved = self.tabs.remove(from);
        let at = before
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(self.tabs.len());
        self.tabs.insert(at, moved);
        if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = i;
        }
    }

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
                if this.tabs.is_empty() {
                    ui.weak(crate::lang::tr("No tabs"));
                } else {
                    ui.separator();
                    if crate::iconset::button(ui, "Close All Tabs", "Close All Tabs", true)
                        .clicked()
                    {
                        actions.push(Action::CloseTabs(this.tabs.iter().map(|t| t.id).collect()));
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
        let seen_id = ui.make_persistent_id("tabs seen");
        let seen = (self.active, self.tabs.len());
        let changed = ui.data_mut(|d| d.get_temp::<(usize, usize)>(seen_id)) != Some(seen);
        ui.data_mut(|d| d.insert_temp(seen_id, seen));

        // Arrow buttons appear when the tabs do not fit.
        let layout_id = ui.make_persistent_id("tabs layout");
        let (overflow, offset) = ui
            .data_mut(|d| d.get_temp::<(bool, f32)>(layout_id))
            .unwrap_or((false, 0.0));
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
        let on = tb.enabled;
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
                crate::tabs::style::proto_label(&t.session, label.as_deref())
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
                    .filter(|a| a.banner)
                    .map(|a| crate::config::def_color(&a))
            })
            .collect();
        let dragging = egui::DragAndDrop::payload::<DraggedTab>(ui.ctx()).map(|d| d.0);
        // Where each tab was drawn, for dropping a dragged tab.
        let mut slots: Vec<(u64, egui::Rect)> = Vec::new();

        let mut area = if vertical {
            egui::ScrollArea::vertical().auto_shrink([false, false])
        } else {
            egui::ScrollArea::horizontal()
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
            let body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = if vertical {
                    egui::vec2(4.0, 2.0)
                } else {
                    egui::vec2(2.0, 2.0)
                };
                // Tab size: the text and the room around it grow together.
                for id in [egui::TextStyle::Body, egui::TextStyle::Button] {
                    if let Some(f) = ui.style_mut().text_styles.get_mut(&id) {
                        f.size *= size;
                    }
                }
                let pad_f = if on { tb.pad_factor() } else { 1.0 };
                let pad_y = (4.0 * size * pad_f).round() as i8;
                let pad_x = (9.0 * size).round() as i8;
                let visuals = ui.visuals().clone();
                let r = tt.radius.round().clamp(0.0, 20.0) as u8;
                let radius = if on {
                    use crate::tabs::style::Look;
                    let top_only = |n: u8| match side {
                        Side::Top => egui::CornerRadius {
                            nw: n,
                            ne: n,
                            sw: 0,
                            se: 0,
                        },
                        Side::Bottom => egui::CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: n,
                            se: n,
                        },
                        _ => egui::CornerRadius::same(n),
                    };
                    match tb.look {
                        Look::Pill => {
                            egui::CornerRadius::same((12.0 * size).round().min(40.0) as u8)
                        }
                        Look::Underline => egui::CornerRadius::ZERO,
                        Look::Chrome => top_only(9),
                        Look::Compact => egui::CornerRadius::same(r.min(5)),
                        Look::Boxed => egui::CornerRadius::same(r),
                    }
                } else {
                    match side {
                        Side::Top => egui::CornerRadius {
                            nw: 9,
                            ne: 9,
                            sw: 0,
                            se: 0,
                        },
                        Side::Bottom => egui::CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: 9,
                            se: 9,
                        },
                        Side::Left | Side::Right => egui::CornerRadius::same(8),
                    }
                };
                let full = ui.available_width();
                let fixed_w = on && tb.width == crate::tabs::style::Width::Fixed;
                let ranged = on && tb.width == crate::tabs::style::Width::Range;
                for (i, tab) in self.tabs.iter().enumerate() {
                    let current = i == self.active;
                    let color = colors[i];
                    // A coloured tab is outlined in its colour; the ones in the
                    // background are paler.
                    let rest_fill: Option<Color32> = None;
                    // How far a file transfer of an SFTP tab has come.
                    let transfer = match &tab.content {
                        Content::Files(view) => view.progress(),
                        _ => None,
                    };
                    // Painted under the tab once its size and hover are known.
                    let back = ui.painter().add(egui::Shape::Noop);
                    let frame = egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if vertical {
                                    ui.set_width(ui.available_width());
                                } else if fixed_w {
                                    ui.set_width(
                                        (tb.fixed_width - 2.0 * f32::from(pad_x)).max(60.0),
                                    );
                                } else if ranged {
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
                                let hide_close = on
                                    && tb.close == crate::tabs::style::Close::Hover
                                    && !(current || over);
                                let close_left = on && tb.close == crate::tabs::style::Close::Left;
                                let close_fn = |ui: &mut egui::Ui| -> egui::Response {
                                    if hide_close {
                                        return ui
                                            .allocate_exact_size(
                                                egui::vec2(12.0 * size, 16.0 * size),
                                                Sense::click(),
                                            )
                                            .1;
                                    }
                                    ui.add(
                                        egui::Button::new(
                                            egui::RichText::new("×").size(14.0 * size),
                                        )
                                        .frame(false)
                                        .small(),
                                    )
                                };
                                let mut left_close = None;
                                if close_left {
                                    left_close = Some(close_fn(ui));
                                }
                                let proto_dot = on && tb.proto == crate::tabs::style::Proto::Dot;
                                let (dot, _) = ui.allocate_exact_size(
                                    egui::vec2(
                                        if on && !tb.host_dot && !proto_dot && transfer.is_none() {
                                            0.0
                                        } else {
                                            8.0
                                        },
                                        16.0 * size,
                                    ),
                                    Sense::hover(),
                                );
                                if let Some(done) = transfer {
                                    transfer_ring(ui, dot.center(), done);
                                } else if proto_dot && !protos[i].is_empty() {
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.5,
                                        tt.proto_color(&protos[i]),
                                    );
                                } else if !on || tb.host_dot {
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.5,
                                        tab.phase().dot_color(),
                                    );
                                }
                                // On a coloured tab the dot gets a ring, so
                                // that a green one shows on green.
                                if let Some(fill) = rest_fill
                                    && transfer.is_none()
                                {
                                    ui.painter().circle_stroke(
                                        dot.center(),
                                        4.0,
                                        egui::Stroke::new(
                                            1.0,
                                            crate::tabcolor::text_on(fill).gamma_multiply(0.8),
                                        ),
                                    );
                                }
                                if self.settings.tab_icons {
                                    let tip = if matches!(tab.content, Content::Files(_)) {
                                        "Open SFTP"
                                    } else {
                                        "New Local Terminal"
                                    };
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(16.0 * size, 16.0 * size),
                                        Sense::hover(),
                                    );
                                    let icons = crate::iconset::current(ui);
                                    let picked = (!crate::iconset::is_plain(&icons.style))
                                        .then(|| crate::iconset::icon(ui, &icons, tip, true))
                                        .flatten();
                                    if let Some(image) = picked {
                                        image.paint_at(ui, r);
                                    } else {
                                        outline_icon(
                                            ui.painter(),
                                            r.center(),
                                            tip,
                                            visuals.weak_text_color(),
                                        );
                                    }
                                }
                                let max = if vertical {
                                    (((full - 60.0) / 7.5) as usize).max(6)
                                } else if ranged {
                                    (((tb.max_width - 60.0) / 7.5) as usize).max(6)
                                } else if fixed_w {
                                    (((tb.fixed_width - 70.0) / 7.5) as usize).max(6)
                                } else {
                                    24
                                };
                                let mut text = egui::RichText::new(shorten(&labels[i], max));
                                if let Some(fill) = rest_fill {
                                    text = text.color(crate::tabcolor::text_on(fill));
                                    if current {
                                        text = text.strong();
                                    }
                                } else if on {
                                    text =
                                        text.color(if current || over { tt.text } else { tt.dim });
                                    if current {
                                        text = text.strong();
                                    }
                                } else if current {
                                    text = text.strong();
                                } else {
                                    text = text.color(visuals.weak_text_color());
                                }
                                // The tags come before the name: a thin outline.
                                if self.settings.tag_cfg.tab_show {
                                    for tag in tab.session.tag_list() {
                                        if !crate::config::tag_def(&tag).is_none_or(|d| d.on_tab) {
                                            continue;
                                        }
                                        // With the tab bar module on, the alert tag
                                        // (PROD) is drawn once, by its own setting.
                                        if on
                                            && alerts[i].is_some()
                                            && tab
                                                .session
                                                .alert_tag()
                                                .is_some_and(|a| a.name.eq_ignore_ascii_case(&tag))
                                        {
                                            continue;
                                        }
                                        let look = crate::config::tag_look(&tag, true);
                                        let c = look.border.gamma_multiply(look.opacity);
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
                                let title = ui.add(
                                    egui::Label::new(text)
                                        .selectable(false)
                                        .sense(Sense::click_and_drag()),
                                );
                                if self.settings.tab_icons {
                                    let same = labels.iter().filter(|l| **l == labels[i]).count();
                                    if same > 1 {
                                        let n = labels[..=i]
                                            .iter()
                                            .filter(|l| **l == labels[i])
                                            .count();
                                        egui::Frame::new()
                                            .fill(visuals.faint_bg_color)
                                            .corner_radius(8.0)
                                            .inner_margin(egui::Margin::symmetric(5, 0))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(n.to_string())
                                                        .small()
                                                        .color(visuals.weak_text_color()),
                                                );
                                            });
                                    }
                                }
                                if let Some(done) = transfer {
                                    ui.label(
                                        egui::RichText::new(format!("{:.0}%", done * 100.0))
                                            .small()
                                            .strong()
                                            .color(crate::menu::accent()),
                                    );
                                }
                                if on {
                                    let chip =
                                        |ui: &mut egui::Ui, text: &str, c: Color32, solid: bool| {
                                            let fill =
                                                if solid { c } else { c.gamma_multiply(0.22) };
                                            let ink = if solid { theme::on(c) } else { c };
                                            egui::Frame::new()
                                                .fill(fill)
                                                .corner_radius(4.0)
                                                .inner_margin(egui::Margin::symmetric(5, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(text)
                                                            .size(8.5 * size.max(0.9))
                                                            .strong()
                                                            .color(ink),
                                                    );
                                                });
                                        };
                                    if alerts[i].is_some() {
                                        match tb.prod {
                                            crate::tabs::style::Prod::Chip => {
                                                let name = tab.session.alert_tag().map_or_else(
                                                    || "PROD".to_string(),
                                                    |t| t.name.to_uppercase(),
                                                );
                                                chip(ui, &name, tt.prod, true);
                                            }
                                            crate::tabs::style::Prod::Dot => {
                                                let (r, _) = ui.allocate_exact_size(
                                                    egui::vec2(8.0, 16.0 * size),
                                                    Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    r.center(),
                                                    3.5,
                                                    tt.prod,
                                                );
                                            }
                                            crate::tabs::style::Prod::Off => {}
                                        }
                                    }
                                    if !protos[i].is_empty() {
                                        let c = tt.proto_color(&protos[i]);
                                        match tb.proto {
                                            crate::tabs::style::Proto::Text => {
                                                ui.label(
                                                    egui::RichText::new(format!("• {}", protos[i]))
                                                        .size(11.0 * size)
                                                        .color(tt.dim),
                                                );
                                            }
                                            crate::tabs::style::Proto::Badge => {
                                                chip(ui, &protos[i].to_uppercase(), c, false);
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                let close = if let Some(left) = left_close {
                                    left
                                } else if vertical || fixed_w {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| close_fn(ui),
                                    )
                                    .inner
                                } else {
                                    close_fn(ui)
                                };
                                (title, close)
                            })
                            .inner
                        });
                    let (_, close) = frame.inner;
                    let rect = frame.response.rect;
                    let hovered = ui
                        .input(|i| i.pointer.hover_pos())
                        .is_some_and(|p| rect.contains(p));
                    let fill = if let Some(c) = alerts[i] {
                        visuals
                            .panel_fill
                            .lerp_to_gamma(c, if current { 0.45 } else { 0.22 })
                    } else if let Some(c) = color {
                        let alpha = if current {
                            60
                        } else if hovered {
                            40
                        } else {
                            20
                        };
                        let base = visuals.panel_fill;
                        let mix = alpha as f32 / 255.0;
                        base.lerp_to_gamma(c, mix)
                    } else if on {
                        use crate::tabs::style::Look;
                        if current {
                            tt.active
                        } else if hovered {
                            tt.hover
                        } else if tb.look == Look::Boxed {
                            tt.tab
                        } else {
                            Color32::TRANSPARENT
                        }
                    } else if current {
                        visuals.panel_fill
                    } else if hovered {
                        visuals.widgets.hovered.weak_bg_fill
                    } else {
                        visuals.faint_bg_color
                    };
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique(("tab rect", tab.id)), rect));
                    ui.painter()
                        .set(back, egui::Shape::rect_filled(rect, radius, fill));
                    if (current || hovered) && !on {
                        theme::sheen(ui, rect, 9.0);
                    }
                    if let Some(c) = color {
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
                    // The tab in use is marked on the edge away from the terminal.
                    let edge = |width: f32| match side {
                        Side::Top => egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(rect.width(), width),
                        ),
                        Side::Bottom => egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - width),
                            rect.right_bottom(),
                        ),
                        Side::Left => egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(width, rect.height()),
                        ),
                        Side::Right => egui::Rect::from_min_max(
                            egui::pos2(rect.right() - width, rect.top()),
                            rect.right_bottom(),
                        ),
                    };
                    if on && alerts[i].is_none() {
                        use crate::tabs::style::Look;
                        let vline = |inset: f32, w: f32| {
                            egui::Rect::from_min_max(
                                egui::pos2(rect.left() + inset, rect.bottom() - w),
                                egui::pos2(rect.right() - inset, rect.bottom()),
                            )
                        };
                        match tb.look {
                            Look::Pill if current => {
                                ui.painter().rect_filled(vline(14.0, 2.0), 1.0, accent);
                            }
                            Look::Underline if current => {
                                ui.painter().rect_filled(vline(0.0, 3.0), 0.0, accent);
                            }
                            Look::Underline if hovered => {
                                ui.painter().rect_filled(vline(0.0, 2.0), 0.0, tt.border);
                            }
                            Look::Boxed => {
                                ui.painter().rect_stroke(
                                    rect.shrink(0.5),
                                    radius,
                                    egui::Stroke::new(
                                        if current { 1.5 } else { 1.0 },
                                        if current { accent } else { tt.border },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            _ => {}
                        }
                    } else if on {
                        // PROD tab: its red line is kept.
                        if let Some(c) = alerts[i] {
                            let line = egui::Rect::from_min_max(
                                egui::pos2(rect.left(), rect.bottom() - 2.0),
                                rect.right_bottom(),
                            );
                            ui.painter().rect_filled(line, 0.0, c);
                        }
                    } else if let Some(c) = alerts[i] {
                        // A red line under the tab, down the strip.
                        let line = egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - 2.0),
                            rect.right_bottom(),
                        );
                        ui.painter().rect_filled(line, 0.0, c);
                    } else if current {
                        ui.painter()
                            .rect_filled(edge(2.0), radius, visuals.selection.bg_fill);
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
                    let on_close = whole
                        .interact_pointer_pos()
                        .or_else(|| ui.input(|i| i.pointer.interact_pos()))
                        .is_some_and(|p| close.rect.contains(p));
                    whole.dnd_set_drag_payload(DraggedTab(tab.id));
                    if !on_close
                        && (whole.clicked() || whole.secondary_clicked() || whole.drag_started())
                    {
                        self.active = i;
                        self.focus_terminal = true;
                    }
                    if (whole.middle_clicked() && !on_close)
                        || close.clicked()
                        || (whole.clicked() && on_close)
                    {
                        actions.push(Action::CloseTab(tab.id));
                    }
                    let title = whole.on_hover_text(format!(
                        "{}\n{}",
                        labels[i],
                        session_detail(&tab.session)
                    ));
                    let dot = color.unwrap_or(tab.status_color());
                    title.context_menu(|ui| {
                        self.tab_menu(ui, actions, tab, &labels[i], dot, i, &ids);
                    });
                }
                let plus = egui::Button::new("+").frame(false);
                let plus = if vertical {
                    ui.add(plus.min_size(egui::vec2(full, 22.0)))
                } else {
                    ui.add(plus)
                };
                if plus
                    .on_hover_text(crate::lang::tr("Quick Connect"))
                    .clicked()
                {
                    actions.push(Action::QuickConnect);
                }
            };
            if vertical {
                ui.vertical(body);
            } else {
                ui.horizontal(body);
            }
        });
        let overflow = !vertical && out.content_size.x > out.inner_rect.width() + 1.0;
        ui.data_mut(|d| d.insert_temp(layout_id, (overflow, out.state.clamped_offset().x)));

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

    /// The right-click menu of a tab.
    #[allow(clippy::too_many_arguments)]
    fn tab_menu(
        &self,
        ui: &mut egui::Ui,
        actions: &mut Vec<Action>,
        tab: &Tab,
        label: &str,
        dot: Color32,
        i: usize,
        ids: &[u64],
    ) {
        // Long: scrolls when the window is not tall enough.
        let height = (ui.ctx().content_rect().height() - 60.0).max(240.0);
        ui.set_max_height(height);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([true, true])
            .show(ui, |ui| {
                self.tab_menu_items(ui, actions, tab, label, dot, i, ids)
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn tab_menu_items(
        &self,
        ui: &mut egui::Ui,
        actions: &mut Vec<Action>,
        tab: &Tab,
        label: &str,
        dot: Color32,
        i: usize,
        ids: &[u64],
    ) {
        crate::menu::header_sub(
            ui,
            crate::menu::Mark::Dot(dot),
            label,
            &menu_detail(&tab.session),
            &crate::lang::tr("Tab & Session Actions"),
        );
        let saved = self
            .store
            .sessions
            .iter()
            .position(|s| s.name == tab.session.name && s.host == tab.session.host);
        let btn = |ui: &mut egui::Ui, icon: &str, label: &str, on: bool| {
            crate::iconset::button(ui, icon, label, on).clicked()
        };
        let files_ok = tab.session.is_ssh() || tab.session.is_ftp();

        // The things used most come first; the rest sits in submenus.
        if btn(ui, "Reconnect", "Reconnect", true) {
            actions.push(Action::Reconnect);
            ui.close();
        }
        if btn(ui, "Disconnect", "Disconnect", tab.is_running()) {
            actions.push(Action::DisconnectTab(tab.id));
            ui.close();
        }
        if btn(ui, "Rename Tab", "Rename Tab…", true) {
            actions.push(Action::Rename(tab.id));
            ui.close();
        }
        let favorite = saved.is_some_and(|i| self.store.sessions[i].favorite);
        if crate::menu::Item::new("Favorite", crate::lang::tr("Favorite"))
            .radio(favorite)
            .enabled(saved.is_some())
            .show(ui)
            .clicked()
            && let Some(index) = saved
        {
            actions.push(Action::Favorite(index));
            ui.close();
        }
        match crate::menu::submenu(ui, "Set Color", &crate::lang::tr("Set Color"), |ui| {
            crate::menu::color_menu(ui)
        })
        .flatten()
        {
            Some(crate::menu::ColorChoice::Preset(c)) => {
                actions.push(Action::QuickColor(tab.id, Some(c)))
            }
            Some(crate::menu::ColorChoice::None) => actions.push(Action::QuickColor(tab.id, None)),
            Some(crate::menu::ColorChoice::Custom) => {
                actions.push(Action::SetColor(ColorTarget::Tab(tab.id)))
            }
            None => {}
        }
        crate::menu::separator(ui);
        crate::iconset::submenu(ui, "Properties", "Session", |ui| {
            if btn(ui, "Connect selected session", "Connect (new tab)", true) {
                actions.push(Action::Connect(vec![tab.session.clone()]));
                ui.close();
            }
            if btn(ui, "Open SFTP", "Open SFTP", files_ok) {
                actions.push(Action::Files(tab.session.clone()));
                ui.close();
            }
            if btn(ui, "Properties", "Host settings…", saved.is_some())
                && let Some(index) = saved
            {
                actions.push(Action::Edit(index));
                ui.close();
            }
            if btn(ui, "Session Settings", "Session Settings…", true) {
                actions.push(Action::SessionSettings(tab.id));
                ui.close();
            }
            if btn(
                ui,
                "Lock xTemir",
                "Install SSH key on server…",
                saved.is_some() && tab.session.is_ssh(),
            ) && let Some(index) = saved
            {
                actions.push(Action::InstallKey(index));
                ui.close();
            }
            if btn(ui, "Duplicate", "Duplicate…", saved.is_some())
                && let Some(index) = saved
            {
                actions.push(Action::Duplicate(index));
                ui.close();
            }
            if btn(ui, "Add Tag", "Add tag…", saved.is_some())
                && let Some(index) = saved
            {
                actions.push(Action::AddTag(index));
                ui.close();
            }
        });
        crate::iconset::submenu(ui, "Connection Log", "Logs", |ui| {
            if btn(ui, "Connection Log", "Connection Log…", true) {
                actions.push(Action::ShowLog(tab.id));
                ui.close();
            }
            if crate::iconset::button(ui, "Copy", "Copy Session Log", true)
                .on_hover_text(crate::lang::tr(
                    "Copies the connection log to the clipboard",
                ))
                .clicked()
            {
                actions.push(Action::CopyLog(tab.id));
                ui.close();
            }
        });
        crate::iconset::submenu(ui, "Tab Bar Position", "Panes & View", |ui| {
            if crate::menu::Item::new("Session Manager", crate::lang::tr("Session Manager"))
                .switch(self.show_manager)
                .show(ui)
                .clicked()
            {
                actions.push(Action::ToggleManager);
            }
            if crate::menu::Item::new(
                "Pin Session Manager",
                crate::lang::tr("Pin Session Manager"),
            )
            .switch(self.settings.sidebar_pinned)
            .show(ui)
            .clicked()
            {
                actions.push(Action::PinManager);
            }
            self.tab_bar_menu(ui, actions);
            for (text, cmd) in [
                ("Split Horizontally", PaneCmd::Split(false)),
                ("Split Vertically", PaneCmd::Split(true)),
                ("Next Pane", PaneCmd::Next),
                ("Zoom Pane", PaneCmd::Zoom),
            ] {
                if btn(ui, text, text, true) {
                    actions.push(Action::Pane(cmd));
                    ui.close();
                }
            }
            if crate::iconset::danger(ui, "Close Pane", "Close Pane", true).clicked() {
                actions.push(Action::Pane(PaneCmd::Close));
                ui.close();
            }
        });
        crate::menu::separator(ui);
        if crate::menu::Item::new("Close Tab", crate::lang::tr("Close Tab"))
            .keys(&self.shortcut_text("close_tab"))
            .show(ui)
            .clicked()
        {
            actions.push(Action::CloseTab(tab.id));
            ui.close();
        }
        crate::iconset::submenu(ui, "Close Other Tabs", "More ways to close", |ui| {
            if btn(ui, "Close Other Tabs", "Close Other Tabs", ids.len() > 1) {
                actions.push(Action::CloseTabs(
                    ids.iter().copied().filter(|id| *id != tab.id).collect(),
                ));
                ui.close();
            }
            if btn(
                ui,
                "Close Tabs to the Right",
                "Close Tabs to the Right",
                i + 1 < ids.len(),
            ) {
                actions.push(Action::CloseTabs(ids[i + 1..].to_vec()));
                ui.close();
            }
            if crate::iconset::danger(ui, "Close All Tabs", "Close All Tabs", true).clicked() {
                actions.push(Action::CloseTabs(ids.to_vec()));
                ui.close();
            }
        });
        if saved.is_some() {
            crate::menu::separator(ui);
            if crate::iconset::danger(ui, "Delete", "Delete session…", true).clicked()
                && let Some(index) = saved
            {
                actions.push(Action::Delete(vec![index]));
                ui.close();
            }
        }
    }
}
