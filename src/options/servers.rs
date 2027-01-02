//! Options > Servers: the saved servers as a list, like a KeePass database:
//! groups on the left, servers in the middle, the chosen server on the right.

use eframe::egui;

use super::page_title;
use super::widgets::{empty_note, group_row, helper, item_row, panel, primary};
use crate::app::App;
use crate::config::Session;
use crate::dialogs::Dialog;

#[derive(Default)]
pub struct ServersState {
    /// `None` = all servers.
    folder: Option<String>,
    search: String,
    selected: Option<usize>,
    /// The server being edited: its index, a copy and the port as typed.
    draft: Option<(usize, Session, String)>,
    error: String,
    saved: bool,
    /// Name typed for a new group.
    new_group: Option<String>,
}

fn matches(s: &Session, q: &str) -> bool {
    q.is_empty()
        || [&s.name, &s.host, &s.user, &s.tags, &s.folder]
            .iter()
            .any(|f| f.to_lowercase().contains(q))
}

fn in_folder(s: &Session, folder: &Option<String>) -> bool {
    match folder {
        None => true,
        Some(f) => s.folder == *f || s.folder.starts_with(&format!("{f}/")),
    }
}

/// `user@host:port`, and the protocol when it is not SSH.
fn sub_line(s: &Session) -> String {
    let user = if s.user.is_empty() {
        String::new()
    } else {
        format!("{}@", s.user)
    };
    let kind = match s.protocol.as_str() {
        "" => String::new(),
        p => format!("{} · ", p.to_uppercase()),
    };
    if s.is_local() || s.is_serial() {
        return kind.trim_end_matches(" · ").into();
    }
    format!("{kind}{user}{}:{}", s.host, s.port)
}

impl App {
    pub(super) fn page_servers(&mut self, ui: &mut egui::Ui, st: &mut ServersState) {
        page_title(ui, &crate::lang::tr("Servers"));
        let folders = self.store.all_folders();
        if let Some(f) = &st.folder
            && !folders.contains(f)
        {
            st.folder = None;
        }
        let q = st.search.trim().to_lowercase();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.search)
                    .hint_text(crate::lang::tr("Search: name, host, tag…"))
                    .margin(egui::Margin::symmetric(8, 5))
                    .desired_width(240.0),
            );
            if primary(ui, &crate::lang::tr("+ Server")).clicked() {
                let draft = Session {
                    folder: st.folder.clone().unwrap_or_default(),
                    ..Default::default()
                };
                self.dialog = Some(Dialog::edit(None, draft));
            }
            if ui.button(crate::lang::tr("+ Group")).clicked() {
                st.new_group = Some(String::new());
            }
        });
        if let Some(name) = &mut st.new_group {
            let mut done = false;
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(name).hint_text(crate::lang::tr("Group name")));
                if ui.button(crate::lang::tr("Create")).clicked() {
                    let n = crate::config::normalize_folder(name);
                    if !n.is_empty() && !self.store.folders.contains(&n) {
                        self.store.folders.push(n);
                        self.save();
                    }
                    done = true;
                }
                if ui.button(crate::lang::tr("Cancel")).clicked() {
                    done = true;
                }
            });
            if done {
                st.new_group = None;
            }
        }
        ui.add_space(4.0);
        // Three columns that scale with the window: groups, servers, editor.
        // Each column is laid out top-down; a plain `allocate_ui` inside a
        // horizontal row would inherit the horizontal layout and put every
        // label side by side.
        let height = (ui.available_height() - 40.0).max(200.0);
        let total = ui.available_width();
        let groups_w = (total * 0.22).clamp(110.0, 200.0);
        let list_w = (total * 0.33).clamp(150.0, 340.0);
        let col = egui::Layout::top_down(egui::Align::Min);
        ui.horizontal_top(|ui| {
            ui.set_max_height(height);
            // Groups.
            ui.allocate_ui_with_layout(egui::vec2(groups_w, height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("servers groups")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        ui.set_width(groups_w - 10.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let all = self.store.sessions.len();
                        let name = crate::lang::tr("All");
                        if group_row(ui, st.folder.is_none(), 0, &name, all).clicked() {
                            st.folder = None;
                        }
                        for f in &folders {
                            let depth = f.matches('/').count();
                            // With the hosts of the groups inside, like the list.
                            let n = self
                                .store
                                .sessions
                                .iter()
                                .filter(|s| in_folder(s, &Some(f.clone())))
                                .count();
                            let leaf = f.rsplit('/').next().unwrap_or(f);
                            let on = st.folder.as_deref() == Some(f.as_str());
                            if group_row(ui, on, depth, leaf, n).clicked() {
                                st.folder = Some(f.clone());
                            }
                        }
                    });
            });
            ui.separator();
            // Servers.
            ui.allocate_ui_with_layout(egui::vec2(list_w, height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("servers list")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        ui.set_width(list_w - 10.0);
                        let mut pick = None;
                        let icon_dir = crate::icons::dir_of(&self.path);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let mut shown: Vec<usize> = (0..self.store.sessions.len())
                            .filter(|&i| {
                                let s = &self.store.sessions[i];
                                in_folder(s, &st.folder) && matches(s, &q)
                            })
                            .collect();
                        shown.sort_by_key(|&i| self.store.sessions[i].name.to_lowercase());
                        if shown.is_empty() {
                            empty_note(ui, &crate::lang::tr("No sessions here."));
                        }
                        for i in shown {
                            let s = &self.store.sessions[i];
                            let own =
                                (!s.icon.is_empty()).then(|| crate::icons::Look::parse(&s.icon));
                            let r = item_row(
                                ui,
                                st.selected == Some(i),
                                crate::kindicon::kind_for_session(s),
                                own.as_ref().map(|l| (l, icon_dir.as_path())),
                                &s.name,
                                &sub_line(s),
                                &s.tag_list(),
                                s.favorite,
                            );
                            if r.clicked() {
                                pick = Some(i);
                            }
                        }
                        if let Some(i) = pick {
                            st.selected = Some(i);
                            st.error.clear();
                            st.saved = false;
                            let s = self.store.sessions[i].clone();
                            let port = s.port.to_string();
                            st.draft = Some((i, s, port));
                        }
                    });
            });
            ui.separator();
            // The chosen server.
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), col, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("servers editor")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| panel(ui, |ui| self.server_panel(ui, st)));
            });
        });
        ui.add_space(4.0);
        helper(
            ui,
            format!(
                "{} {}",
                self.store.sessions.len(),
                crate::lang::tr("servers. Passwords stay in the KeePass database.")
            ),
        );
    }

    fn server_panel(&mut self, ui: &mut egui::Ui, st: &mut ServersState) {
        let Some((index, draft, port)) = &mut st.draft else {
            empty_note(ui, &crate::lang::tr("Choose a server to edit it."));
            return;
        };
        let index = *index;
        if index >= self.store.sessions.len() {
            st.draft = None;
            return;
        }
        let protocols: Vec<(String, String)> = {
            let mut v = vec![
                (String::new(), "SSH".to_string()),
                ("ftp".into(), "FTP".into()),
            ];
            for p in self.plugins.iter().filter(|p| {
                self.settings.plugins_enabled.contains(&p.manifest.protocol) && p.adds_protocol()
            }) {
                v.push((p.manifest.protocol.clone(), p.label().to_string()));
            }
            v
        };
        let folders = self.store.all_folders();
        let wide = (ui.available_width() - 110.0).clamp(120.0, 320.0);
        egui::Grid::new("server form")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(wide));
                ui.end_row();
                ui.label(crate::lang::tr("Protocol"));
                let shown = protocols
                    .iter()
                    .find(|(k, _)| *k == draft.protocol)
                    .map_or(draft.protocol.to_uppercase(), |(_, l)| l.clone());
                egui::ComboBox::from_id_salt("server protocol")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (k, l) in &protocols {
                            ui.selectable_value(&mut draft.protocol, k.clone(), l);
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Host"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut draft.host).desired_width(wide - 72.0));
                    ui.add(egui::TextEdit::singleline(port).desired_width(56.0));
                });
                ui.end_row();
                ui.label(crate::lang::tr("User"));
                ui.add(egui::TextEdit::singleline(&mut draft.user).desired_width(wide));
                ui.end_row();
                ui.label(crate::lang::tr("Group"));
                egui::ComboBox::from_id_salt("server group")
                    .selected_text(if draft.folder.is_empty() {
                        "—".to_string()
                    } else {
                        draft.folder.clone()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut draft.folder, String::new(), "—");
                        for f in &folders {
                            ui.selectable_value(&mut draft.folder, f.clone(), f);
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Tags"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.tags)
                        .hint_text("PROD, TEST")
                        .desired_width(wide),
                );
                ui.end_row();
                ui.label(crate::lang::tr("KeePass entry"));
                ui.add(egui::TextEdit::singleline(&mut draft.keepass_entry).desired_width(wide));
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut draft.favorite, crate::lang::tr("Favorite"));
                ui.end_row();
            });
        if !st.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, crate::lang::msg(&st.error));
        } else if st.saved {
            helper(ui, crate::lang::tr("Saved"));
        }
        ui.add_space(6.0);
        let mut save = false;
        let mut delete = false;
        let mut full = false;
        ui.horizontal_wrapped(|ui| {
            save = primary(ui, &crate::lang::tr("Save")).clicked();
            full = ui.button(crate::lang::tr("All properties…")).clicked();
            delete = ui.button(crate::lang::tr("Delete")).clicked();
        });
        if save {
            let mut s = draft.clone();
            s.name = s.name.trim().to_string();
            s.host = s.host.trim().to_string();
            s.user = s.user.trim().to_string();
            s.folder = crate::config::normalize_folder(&s.folder);
            match port.trim().parse::<u16>() {
                _ if s.name.is_empty() => st.error = crate::lang::tr("Enter a name."),
                Ok(p) if p > 0 => {
                    s.port = p;
                    match s.check() {
                        Ok(()) => {
                            self.store.sessions[index] = s.clone();
                            self.save();
                            *draft = s;
                            st.error.clear();
                            st.saved = true;
                        }
                        Err(e) => st.error = format!("{e:#}"),
                    }
                }
                _ => st.error = crate::lang::tr("Port must be 1-65535"),
            }
        }
        if full {
            self.dialog = Some(Dialog::edit(
                Some(index),
                self.store.sessions[index].clone(),
            ));
        }
        if delete {
            self.dialog = Some(Dialog::DeleteSessions(vec![index]));
            st.draft = None;
            st.selected = None;
        }
    }
}
