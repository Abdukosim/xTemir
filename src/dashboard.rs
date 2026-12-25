//! The Dashboard tab: Quick Connect, recent and favorite hosts, shortcuts and
//! a port check. It shows only what is saved; nothing here is made up.

use egui::{RichText, Stroke};

use crate::app::{Action, App};
use crate::config::Session;
use crate::lang::tr;

/// What is typed on the Dashboard.
pub struct DashState {
    /// Protocol id of the Quick Connect box: `ssh`, `sftp` or a plugin's.
    pub proto: String,
    pub host: String,
    pub user: String,
    pub port: String,
    pub error: String,
}

impl Default for DashState {
    fn default() -> Self {
        Self {
            proto: "ssh".into(),
            host: String::new(),
            user: String::new(),
            port: "22".into(),
            error: String::new(),
        }
    }
}

fn card<R>(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let fill = ui.visuals().faint_bg_color;
    let edge = ui.visuals().widgets.noninteractive.bg_stroke.color;
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(15.0).strong());
            ui.add_space(6.0);
            body(ui)
        })
        .inner
}

/// "10m ago", "2h ago", "3d ago".
pub fn ago(secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let d = now.saturating_sub(secs);
    match d {
        0..=59 => tr("just now"),
        60..=3599 => format!("{}m ago", d / 60),
        3600..=86399 => format!("{}h ago", d / 3600),
        _ => format!("{}d ago", d / 86400),
    }
}

impl App {
    /// Protocols of the Quick Connect box: id, label, default port.
    fn dash_protocols(&self) -> Vec<(String, String, u16)> {
        let mut out = vec![
            ("ssh".to_string(), "SSH".to_string(), 22),
            ("sftp".to_string(), "SFTP".to_string(), 22),
        ];
        for p in &self.plugins {
            if p.adds_protocol() && self.settings.plugins_enabled.contains(&p.manifest.protocol) {
                let m = &p.manifest;
                let label = if m.label.is_empty() {
                    m.protocol.to_uppercase()
                } else {
                    m.label.clone()
                };
                out.push((m.protocol.clone(), label, m.default_port));
            }
        }
        out
    }

    fn dash_connect(&mut self, actions: &mut Vec<Action>) {
        let d = &mut self.dash;
        let host = d.host.trim().to_string();
        if host.is_empty() {
            d.error = tr("Enter a host first.");
            return;
        }
        let Ok(port) = d.port.trim().parse::<u16>() else {
            d.error = tr("The port is not a number.");
            return;
        };
        let mut s = Session {
            name: host.clone(),
            host: host.clone(),
            user: d.user.trim().to_string(),
            port,
            ..Default::default()
        };
        match d.proto.as_str() {
            "ssh" => {}
            "sftp" => s.sftp_only = true,
            other => s.protocol = other.to_string(),
        }
        if let Err(e) = s.check() {
            d.error = format!("{e:#}");
            return;
        }
        d.error.clear();
        let target = if s.user.is_empty() {
            format!("{}:{}", s.host, s.port)
        } else {
            format!("{}@{}:{}", s.user, s.host, s.port)
        };
        self.quick_used(&target, &s);
        actions.push(Action::Connect(vec![s]));
    }

    /// The Dashboard, in a tab (or in place of the tabs when there are none).
    pub fn dashboard(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let protocols = self.dash_protocols();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        self.dash_quick(ui, &protocols, actions);
                    });
            });
    }

    fn dash_quick(
        &mut self,
        ui: &mut egui::Ui,
        protocols: &[(String, String, u16)],
        actions: &mut Vec<Action>,
    ) {
        card(ui, &tr("Quick Connect"), |ui| {
            let mut go = false;
            // The protocol chips, all of one size.
            ui.horizontal(|ui| {
                for (id, label, port) in protocols {
                    let on = *id == self.dash.proto;
                    let b = egui::Button::new(RichText::new(label).strong())
                        .selected(on)
                        .min_size(egui::vec2(64.0, 26.0))
                        .corner_radius(6.0);
                    if ui.add(b).clicked() {
                        self.dash.proto = id.clone();
                        self.dash.port = port.to_string();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr("Host:"));
                let w = (ui.available_width() - 380.0).max(120.0);
                let host = ui.add(
                    egui::TextEdit::singleline(&mut self.dash.host)
                        .hint_text(tr("Enter IP or hostname…"))
                        .desired_width(w),
                );
                go |= host.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.label(tr("User:"));
                ui.add(egui::TextEdit::singleline(&mut self.dash.user).desired_width(110.0));
                ui.label(tr("Port:"));
                ui.add(egui::TextEdit::singleline(&mut self.dash.port).desired_width(50.0));
                if ui
                    .add(egui::Button::new(tr("Connect")).fill(crate::menu::ACCENT))
                    .clicked()
                {
                    go = true;
                }
            });
            if !self.dash.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.dash.error);
            }
            if go {
                self.dash_connect(actions);
            }
        });
    }

    /// Saved sessions, newest first, with the time of their last connection.
    pub fn recent_sessions(&self, max: usize) -> Vec<(usize, u64)> {
        let mut list: Vec<(usize, u64)> = self
            .store
            .sessions
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                self.settings
                    .last_connected
                    .get(&s.name)
                    .map(|&t| (i, t))
            })
            .collect();
        list.sort_by_key(|&(_, t)| std::cmp::Reverse(t));
        list.truncate(max);
        list
    }
}
