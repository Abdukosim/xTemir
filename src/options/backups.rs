//! Settings > General > Backup & Restore: back up now, the schedule, the list
//! of backups and the restore window.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use zeroize::Zeroizing;

use super::widgets::{card_begin, card_end, helper, primary, row, seg, seg_group, switch};
use super::{note, options_card};
use crate::app::App;
use crate::dialogs::{MIN_PASSWORD, secret};
use crate::lang::tr;
use crate::snapshot::{self, Content, Entry, Every, Kind, Parts};

/// What the page shows and what is being typed.
#[derive(Default)]
pub struct BackupsForm {
    /// The list and what it was read from: the folder and the number of
    /// backups made so far.
    listed: Option<(PathBuf, u64, Vec<Entry>)>,
    /// A separate password being set.
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    changing: bool,
    /// The backup whose Delete waits for a second click.
    deleting: Option<PathBuf>,
    pub restore: Option<RestoreForm>,
    message: String,
    failed: bool,
}

/// The restore window.
pub struct RestoreForm {
    entry: Entry,
    password: Zeroizing<String>,
    content: Option<Content>,
    parts: Parts,
    replace: bool,
    error: String,
}

impl BackupsForm {
    fn say(&mut self, result: anyhow::Result<String>) {
        self.failed = result.is_err();
        self.message = match result {
            Ok(text) => text,
            Err(e) => format!("{e:#}"),
        };
    }
}

/// The check boxes of the parts in two columns. `has` greys out what cannot be chosen.
fn parts_grid(ui: &mut egui::Ui, parts: &mut Parts, has: Parts, notes: [String; 4]) {
    let [hosts, database, plugins, keys] = notes;
    let rows: [(&mut bool, bool, &str, String); 8] = [
        (
            &mut parts.sessions,
            has.sessions,
            "Sessions and groups",
            hosts,
        ),
        (
            &mut parts.settings,
            has.settings,
            "Settings and snippets",
            String::new(),
        ),
        (
            &mut parts.passwords,
            has.passwords,
            "Passwords (KeePass database)",
            database,
        ),
        (
            &mut parts.servers,
            has.servers,
            "Proxies and gateways",
            String::new(),
        ),
        (&mut parts.plugins, has.plugins, "Plugins", plugins),
        (
            &mut parts.themes,
            has.themes,
            "Themes, icons and fonts",
            String::new(),
        ),
        (&mut parts.keys, has.keys, "SSH private key files", keys),
        (
            &mut parts.logs,
            has.logs,
            "Logs and transfer history",
            String::new(),
        ),
    ];
    let half = (ui.available_width() - 32.0) / 2.0;
    let mut rows = rows.into_iter();
    while let (Some(left), Some(right)) = (rows.next(), rows.next()) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (value, can, name, info)) in [left, right].into_iter().enumerate() {
                if i == 1 {
                    ui.add_space(32.0);
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(half, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(egui::vec2(half, 24.0));
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mut shown = *value && can;
                        if ui
                            .add_enabled(can, egui::Checkbox::new(&mut shown, tr(name)))
                            .changed()
                        {
                            *value = shown;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            weak(ui, &info);
                        });
                    },
                );
            }
        });
    }
}

fn weak(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(12.0)
                .color(ui.visuals().weak_text_color()),
        )
        .truncate(),
    );
}

fn dot(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 20.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// The type of a backup as a small coloured tag.
fn kind_tag(ui: &mut egui::Ui, kind: Kind) {
    let (name, color) = match kind {
        Kind::Auto => ("Auto", ui.visuals().weak_text_color()),
        Kind::Manual => ("Manual", ui.visuals().selection.bg_fill),
        Kind::BeforeRestore => ("Before restore", crate::theme::ok()),
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(tr(name)).size(12.0).color(color));
        });
}

/// One of the two ways to restore: a card that is chosen by a click anywhere.
fn choice(ui: &mut egui::Ui, on: bool, title: &str, text: &str) -> bool {
    let accent = ui.visuals().selection.bg_fill;
    let line = if on {
        accent
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };
    let inner = egui::Frame::new()
        .fill(if on {
            accent.gamma_multiply(0.12)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            let clicked = ui.radio(on, tr(title)).clicked();
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                helper(ui, tr(text));
            });
            clicked
        });
    let all = ui.interact(
        inner.response.rect,
        ui.make_persistent_id(("restore way", title)),
        egui::Sense::click(),
    );
    inner.inner || all.clicked()
}

impl App {
    pub(super) fn page_backups(&mut self, ui: &mut egui::Ui, form: &mut BackupsForm) {
        let folder = self.backup_folder();
        let fresh = form
            .listed
            .as_ref()
            .is_some_and(|(f, n, _)| *f == folder && *n == self.backups.made);
        if !fresh {
            form.listed = Some((folder.clone(), self.backups.made, snapshot::list(&folder)));
        }
        let entries = form
            .listed
            .as_ref()
            .map(|(_, _, list)| list.clone())
            .unwrap_or_default();

        self.backup_now_card(ui, form, &folder, entries.first());
        self.backup_schedule_card(ui, form);
        self.backup_list_card(ui, form, &entries);
        if form.restore.is_some() {
            self.restore_window(ui, form);
        }
    }

    fn backup_now_card(
        &mut self,
        ui: &mut egui::Ui,
        form: &mut BackupsForm,
        folder: &Path,
        last: Option<&Entry>,
    ) {
        let locked = self.backup_lock().is_ok_and(|l| l.is_some());
        options_card(ui, "Back up now", |ui| {
            let db = self.settings.keepass_database.trim().to_string();
            let keys = snapshot::key_files(&self.store).len();
            let has = Parts {
                passwords: !db.is_empty(),
                keys: locked && keys > 0,
                sessions: true,
                plugins: true,
                settings: true,
                servers: true,
                themes: true,
                logs: true,
            };
            let notes = [
                format!("{} {}", self.store.sessions.len(), tr("hosts")),
                Path::new(&db)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| tr("(none)")),
                self.plugins.len().to_string(),
                format!("{keys} {}", tr("files")),
            ];
            parts_grid(ui, &mut self.settings.backup.parts, has, notes);
            row(ui, &tr("Save to"), |ui| {
                let hint = folder.display().to_string();
                let w = (ui.available_width() - 210.0).max(140.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.backup.folder)
                        .font(egui::TextStyle::Monospace)
                        .hint_text(hint)
                        .desired_width(w),
                );
                if ui.button(tr("Browse…")).clicked()
                    && let Some(dir) = rfd::FileDialog::new()
                        .set_title(tr("Choose the backup folder"))
                        .pick_folder()
                {
                    self.settings.backup.folder = dir.display().to_string();
                }
                if ui
                    .add_enabled(folder.is_dir(), egui::Button::new(tr("Open")))
                    .clicked()
                {
                    let _ = crate::files::view::open_default(folder);
                }
            });
            helper(ui, tr("Automatic backups are saved to the same folder."));
            if !locked {
                helper(
                    ui,
                    tr(
                        "No password is set, so backups are not encrypted and SSH keys are left out. Set a master password to encrypt them.",
                    ),
                );
            }
            ui.horizontal(|ui| {
                let error = self.backups.state.error.clone();
                if self.backups.busy() {
                    ui.spinner();
                    weak(ui, &tr("Backing up…"));
                } else if !error.is_empty() {
                    dot(ui, crate::theme::error());
                    weak(
                        ui,
                        &format!(
                            "{} {}",
                            tr("The last backup failed:"),
                            crate::lang::msg(&error)
                        ),
                    );
                } else if let Some(last) = last {
                    dot(ui, crate::theme::ok());
                    weak(
                        ui,
                        &format!("{} {}", tr("Last backup:"), last.manifest.when()),
                    );
                } else {
                    dot(ui, ui.visuals().weak_text_color());
                    weak(ui, &tr("No backup yet"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.backups.busy(), |ui| {
                        if primary(ui, &tr("Back Up Now")).clicked() {
                            form.message.clear();
                            self.start_backup(Kind::Manual, ui.ctx());
                        }
                    });
                });
            });
        });
    }

    fn backup_schedule_card(&mut self, ui: &mut egui::Ui, form: &mut BackupsForm) {
        options_card(ui, "Automatic backup", |ui| {
            switch(ui, &mut self.settings.backup.auto, tr("Back up by itself"));
            let b = &mut self.settings.backup;
            row(ui, &tr("How often"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut b.every, Every::Start, tr("Every start"));
                    seg(ui, &mut b.every, Every::Daily, tr("Daily"));
                    seg(ui, &mut b.every, Every::Weekly, tr("Weekly"));
                });
                if b.every != Every::Start {
                    ui.label(tr("at"));
                    let good = snapshot::parse_at(&b.at).is_some();
                    let mut edit = egui::TextEdit::singleline(&mut b.at)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(64.0);
                    if !good {
                        edit = edit.text_color(crate::theme::error());
                    }
                    ui.add(edit);
                }
            });
            row(ui, &tr("Copies to keep"), |ui| {
                ui.add(egui::DragValue::new(&mut b.keep).range(1..=365));
            });
            row(ui, &tr("Encrypt with"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut b.separate, false, tr("Master password"));
                    seg(ui, &mut b.separate, true, tr("Separate password"));
                });
            });
            if b.separate {
                self.separate_password(ui, form);
            } else if self.vault.is_none() {
                helper(
                    ui,
                    tr("No master password is set: the backups are not encrypted."),
                );
            }
            helper(
                ui,
                tr(
                    "Runs while xTemir is open. If it was closed at that time, the backup is made at the next start. The oldest automatic copies are deleted; the others stay.",
                ),
            );
        });
    }

    fn separate_password(&mut self, ui: &mut egui::Ui, form: &mut BackupsForm) {
        if !self.store.backup_password.is_empty() && !form.changing {
            row(ui, "", |ui| {
                ui.label(tr("The password is set."));
                if ui.button(tr("Change…")).clicked() {
                    form.changing = true;
                }
            });
        } else {
            row(ui, "", |ui| {
                egui::Grid::new("backup password")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        secret(ui, &tr("Password"), &mut form.password);
                        secret(ui, &tr("Repeat"), &mut form.repeat);
                        ui.label("");
                        if ui.button(tr("Save")).clicked() {
                            if form.password.chars().count() < MIN_PASSWORD {
                                form.say(Err(anyhow::anyhow!(
                                    "Use at least {MIN_PASSWORD} characters."
                                )));
                            } else if *form.password != *form.repeat {
                                form.say(Err(anyhow::anyhow!("The passwords differ.")));
                            } else {
                                self.store.backup_password = form.password.to_string();
                                self.save();
                                form.password = Zeroizing::default();
                                form.repeat = Zeroizing::default();
                                form.changing = false;
                                form.message.clear();
                            }
                        }
                        ui.end_row();
                    });
            });
            note(ui, &form.message, form.failed);
        }
        helper(
            ui,
            if self.vault.is_some() {
                tr("Older backups keep the password they were made with.")
            } else {
                tr(
                    "Without a master password this one is not saved: it must be entered again after each start.",
                )
            },
        );
    }

    fn backup_list_card(&mut self, ui: &mut egui::Ui, form: &mut BackupsForm, entries: &[Entry]) {
        let mut card = card_begin(ui, "Backups");
        let outer = ui;
        let ui = &mut card.content_ui;
        if ui.button(tr("Restore from File…")).clicked()
            && let Some(file) = rfd::FileDialog::new()
                .set_title(tr("Choose a backup"))
                .add_filter(tr("xTemir backup"), &[snapshot::EXT])
                .pick_file()
        {
            match snapshot::inspect(&file) {
                Ok(entry) => self.open_restore(form, entry),
                Err(e) => form.say(Err(e)),
            }
        }
        note(ui, &form.message, form.failed);
        if entries.is_empty() {
            helper(ui, tr("There are no backups in this folder yet."));
        } else {
            let mut picked = None;
            let mut delete = None;
            egui::Grid::new("backup list")
                .num_columns(5)
                .spacing([22.0, 8.0])
                .striped(true)
                .show(ui, |ui| {
                    for name in ["Date", "Type", "Hosts", "Size"] {
                        ui.label(
                            RichText::new(tr(name))
                                .size(12.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.end_row();
                    for entry in entries {
                        let m = &entry.manifest;
                        ui.label(m.when()).on_hover_text(format!(
                            "{}\n{}",
                            entry.path.display(),
                            if m.encrypted {
                                tr("Encrypted")
                            } else {
                                tr("Not encrypted")
                            }
                        ));
                        kind_tag(ui, m.kind);
                        ui.label(if m.parts.sessions {
                            m.hosts.to_string()
                        } else {
                            "–".into()
                        });
                        ui.label(crate::relocate::human_size(entry.size));
                        ui.horizontal(|ui| {
                            if form.deleting.as_ref() == Some(&entry.path) {
                                if crate::ui::danger(ui, tr("Yes, delete")).clicked() {
                                    delete = Some(entry.path.clone());
                                }
                                if ui.button(tr("Cancel")).clicked() {
                                    form.deleting = None;
                                }
                            } else {
                                if ui.button(tr("Restore…")).clicked() {
                                    picked = Some(entry.clone());
                                }
                                if ui.button(tr("Delete")).clicked() {
                                    form.deleting = Some(entry.path.clone());
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            if let Some(path) = delete {
                form.deleting = None;
                form.listed = None;
                form.say(match std::fs::remove_file(&path) {
                    Ok(()) => Ok(String::new()),
                    Err(e) => Err(anyhow::anyhow!("Cannot delete {}: {e}", path.display())),
                });
            }
            if let Some(entry) = picked {
                self.open_restore(form, entry);
            }
        }
        card_end(card, outer);
    }

    fn open_restore(&mut self, form: &mut BackupsForm, entry: Entry) {
        form.message.clear();
        // Usually it is this computer's own backup: try the passwords known here.
        let known = [
            self.master.as_ref().map(|m| m.to_string()),
            Some(self.store.backup_password.clone()),
        ];
        let content = if entry.manifest.encrypted {
            known
                .into_iter()
                .flatten()
                .map(Zeroizing::new)
                .filter(|p| !p.is_empty())
                .find_map(|p| snapshot::open(&entry.path, &p).ok())
        } else {
            snapshot::open(&entry.path, "").ok()
        };
        form.restore = Some(RestoreForm {
            parts: entry.manifest.parts,
            entry,
            password: Zeroizing::default(),
            content,
            replace: false,
            error: String::new(),
        });
    }

    /// The restore window, above the settings (a modal like them: a plain
    /// window would be behind).
    fn restore_window(&mut self, ui: &egui::Ui, form: &mut BackupsForm) {
        let Some(mut r) = form.restore.take() else {
            return;
        };
        let ctx = ui.ctx();
        let (mut close, mut go) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("restore backup"))
            .frame(crate::ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                super::widgets::style_window(ui);
                ui.set_width(600.0_f32.min(ctx.content_rect().width() - 60.0));
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                let m = &r.entry.manifest;
                ui.label(
                    RichText::new(format!("{} {}", tr("Restore the backup of"), m.when()))
                        .size(15.0)
                        .strong(),
                );
                if m.encrypted {
                    ui.horizontal(|ui| {
                        ui.label(tr("Password"));
                        if r.content.is_some() {
                            ui.colored_label(crate::theme::ok(), tr("Unlocked"));
                        } else {
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut *r.password)
                                    .password(true)
                                    .desired_width(260.0),
                            );
                            let enter = edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.button(tr("Unlock")).clicked() || enter {
                                match snapshot::open(&r.entry.path, &r.password) {
                                    Ok(content) => {
                                        r.content = Some(content);
                                        r.error.clear();
                                    }
                                    Err(e) => r.error = format!("{e:#}"),
                                }
                            }
                        }
                    });
                }
                let has = r.entry.manifest.parts;
                let m = &r.entry.manifest;
                let notes = [
                    format!("{} {}", m.hosts, tr("hosts")),
                    String::new(),
                    m.plugins.to_string(),
                    String::new(),
                ];
                parts_grid(ui, &mut r.parts, has, notes);
                if choice(
                    ui,
                    !r.replace,
                    "Add what is missing",
                    "Current sessions stay as they are. Nothing is deleted.",
                ) {
                    r.replace = false;
                }
                if choice(
                    ui,
                    r.replace,
                    "Replace everything",
                    "The chosen parts become exactly as in the backup. Replaced files are kept in an xtemir-backup folder.",
                ) {
                    r.replace = true;
                }
                helper(
                    ui,
                    tr("The current profile is backed up first, so this can be undone. xTemir restarts after the restore, and open connections are closed."),
                );
                note(ui, &r.error, true);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = r.content.is_some() && r.parts.and(has).any();
                    ui.add_enabled_ui(ready && !self.backups.busy(), |ui| {
                        go = primary(ui, &tr("Restore")).clicked();
                    });
                    close = ui.button(tr("Cancel")).clicked();
                });
            });
        if go && let Some(content) = &r.content {
            match self.restore_backup(content, r.parts, r.replace, ctx) {
                Ok(()) => return,
                Err(e) => r.error = format!("{e:#}"),
            }
        }
        if !close && !modal.should_close() {
            form.restore = Some(r);
        }
    }
}
