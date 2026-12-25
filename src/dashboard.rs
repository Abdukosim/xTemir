//! The Dashboard tab: Quick Connect, recent and favorite hosts, shortcuts and
//! a port check. It shows only what is saved; nothing here is made up.

use egui::{Color32, RichText, Sense, Stroke};

use crate::app::{Action, App};
use crate::config::Session;
use crate::lang::tr;
use crate::options::Page;

/// What is typed on the Dashboard.
pub struct DashState {
    /// Protocol id of the Quick Connect box: `ssh`, `sftp` or a plugin's.
    pub proto: String,
    pub host: String,
    pub user: String,
    pub port: String,
    pub error: String,
    /// The "host:port" of the port check.
    pub check: String,
    pub check_note: String,
    check_rx: Option<std::sync::mpsc::Receiver<String>>,
}

impl Default for DashState {
    fn default() -> Self {
        Self {
            proto: "ssh".into(),
            host: String::new(),
            user: String::new(),
            port: "22".into(),
            error: String::new(),
            check: String::new(),
            check_note: String::new(),
            check_rx: None,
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

/// Opens a TCP connection to `target` (`host` or `host:port`, port 22 when
/// missing) and tells how long it took.
fn check_port(target: &str) -> String {
    use std::net::ToSocketAddrs;
    let target = target.trim();
    let with_port = if target.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
        target.to_string()
    } else {
        format!("{target}:22")
    };
    let Some(addr) = with_port.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
        return format!("{with_port}: name not found");
    };
    let start = std::time::Instant::now();
    match std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(4)) {
        Ok(_) => format!("{with_port}: open ({} ms)", start.elapsed().as_millis()),
        Err(e) => format!("{with_port}: closed ({e})"),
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
        if let Some(rx) = &self.dash.check_rx {
            match rx.try_recv() {
                Ok(note) => {
                    self.dash.check_note = note;
                    self.dash.check_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                }
                Err(_) => self.dash.check_rx = None,
            }
        }
        let protocols = self.dash_protocols();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        self.dash_quick(ui, &protocols, actions);
                        self.dash_recent(ui, actions);
                        self.dash_actions(ui, actions);
                        self.dash_favorites(ui, actions);
                        self.dash_tools(ui);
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
            ui.horizontal(|ui| {
                ui.label(tr("Protocol:"));
                let current = protocols
                    .iter()
                    .find(|(id, _, _)| *id == self.dash.proto)
                    .map_or("SSH".to_string(), |(_, l, _)| l.clone());
                egui::ComboBox::from_id_salt("dash proto")
                    .selected_text(current)
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for (id, label, port) in protocols {
                            if ui
                                .selectable_value(&mut self.dash.proto, id.clone(), label)
                                .clicked()
                            {
                                self.dash.port = port.to_string();
                            }
                        }
                    });
                ui.label(tr("Host:"));
                let w = (ui.available_width() - 330.0).max(120.0);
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
            ui.horizontal(|ui| {
                for (id, label, port) in protocols {
                    let on = *id == self.dash.proto;
                    if ui.selectable_label(on, label).clicked() {
                        self.dash.proto = id.clone();
                        self.dash.port = port.to_string();
                    }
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

    fn dash_recent(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        card(ui, &tr("Recent Sessions"), |ui| {
            let recent = self.recent_sessions(4);
            if recent.is_empty() {
                ui.weak(tr("Hosts you connect to appear here."));
                return;
            }
            ui.columns(4, |cols| {
                for (n, col) in cols.iter_mut().enumerate() {
                    let Some(&(i, t)) = recent.get(n) else {
                        continue;
                    };
                    let s = self.store.sessions[i].clone();
                    let edge = col.visuals().widgets.noninteractive.bg_stroke.color;
                    let resp = egui::Frame::new()
                        .fill(col.visuals().extreme_bg_color)
                        .stroke(Stroke::new(1.0, edge))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(10))
                        .show(col, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(format!("{} ({})", s.name, self.proto_label(&s)))
                                    .strong(),
                            );
                            ui.weak(format!("{} • {}", s.host, ago(t)));
                            ui.horizontal_wrapped(|ui| {
                                for tag in s.tag_list() {
                                    let c = crate::config::tag_color(&tag);
                                    ui.label(RichText::new(tag).small().strong().color(c));
                                }
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(tr("Click to connect"));
                    if resp.clicked() {
                        actions.push(Action::Connect(vec![s]));
                    }
                }
            });
        });
    }

    fn dash_actions(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        card(ui, &tr("Quick Actions"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(format!("＋ {}", tr("New Session"))).clicked() {
                    actions.push(Action::New(String::new()));
                }
                ui.menu_button(format!("📂 {}", tr("Import Connections")), |ui| {
                    if ui.button(tr("Import PuTTY Sessions")).clicked() {
                        actions.push(Action::Import);
                        ui.close();
                    }
                    if ui.button(tr("Import from ~/.ssh/config")).clicked() {
                        actions.push(Action::ImportSshConfig);
                        ui.close();
                    }
                    if ui.button(tr("Export / Import Settings…")).clicked() {
                        actions.push(Action::Options(Page::Backup));
                        ui.close();
                    }
                });
                if ui.button(format!("🛡 {}", tr("Credentials Manager"))).clicked() {
                    actions.push(Action::Options(Page::Credentials));
                }
                if ui.button(format!("⚙ {}", tr("Settings"))).clicked() {
                    actions.push(Action::Options(Page::General));
                }
                if ui.button(format!("🛠 {}", tr("Network Tools"))).clicked() {
                    actions.push(Action::Options(Page::Tools));
                }
            });
        });
    }

    fn dash_favorites(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        card(ui, &tr("Favorites & Pinned"), |ui| {
            let favs: Vec<usize> = self
                .store
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, s)| s.favorite)
                .map(|(i, _)| i)
                .collect();
            if favs.is_empty() {
                ui.weak(tr("Mark a host as Favorite in its menu and it shows up here."));
                return;
            }
            for i in favs {
                let s = self.store.sessions[i].clone();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("★").color(Color32::from_rgb(0xf2, 0xb7, 0x2c)));
                    let r = ui
                        .add(
                            egui::Label::new(format!("{} ({})", s.name, s.host))
                                .sense(Sense::click()),
                        )
                        .on_hover_text(tr("Click to connect"));
                    if r.clicked() {
                        actions.push(Action::Connect(vec![s.clone()]));
                    }
                    for tag in s.tag_list() {
                        let c = crate::config::tag_color(&tag);
                        ui.label(RichText::new(format!("— {tag}")).color(c));
                    }
                });
            }
        });
    }

    fn dash_tools(&mut self, ui: &mut egui::Ui) {
        card(ui, &tr("Utilities / Tools Panel"), |ui| {
            ui.horizontal(|ui| {
                let busy = self.dash.check_rx.is_some();
                let w = (ui.available_width() - 110.0).max(100.0);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.dash.check)
                        .hint_text(tr("Port check: host or host:port (default 22)"))
                        .desired_width(w),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(!busy, egui::Button::new(tr("Check"))).clicked() || enter)
                    && !busy
                    && !self.dash.check.trim().is_empty()
                {
                    let target = self.dash.check.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(check_port(&target));
                        ctx.request_repaint();
                    });
                    self.dash.check_rx = Some(rx);
                    self.dash.check_note = tr("Checking…");
                }
            });
            if !self.dash.check_note.is_empty() {
                ui.label(&self.dash.check_note);
            }
            ui.weak(tr(
                "Double-click a session from the sidebar to open it, or use Quick Connect above.",
            ));
        });
    }
}
