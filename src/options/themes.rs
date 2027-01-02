//! Options > Themes: every theme, built-in and of the user, with export,
//! import, copy, rename and delete.

use eframe::egui::{self, RichText};

use super::widgets::{card_begin, card_end, helper};
use crate::app::App;
use crate::lang::{msg, tr};
use crate::theme::{self, Theme};

/// What the page remembers between frames.
#[derive(Clone, Default)]
struct State {
    /// The theme being renamed and the text of its new name.
    renaming: Option<(&'static str, String)>,
    /// The theme whose Delete was pressed once.
    deleting: Option<&'static str>,
    note: String,
}

enum Action {
    Apply(&'static Theme),
    Export(&'static Theme),
    Copy(&'static Theme),
    Rename(&'static Theme, String),
    Delete(&'static Theme),
    Import,
    Reload,
}

impl App {
    pub(super) fn page_themes(&mut self, ui: &mut egui::Ui) {
        let dir = theme::dir_of(&self.path);
        let id = ui.make_persistent_id("themes page");
        let mut state: State = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let mut action = None;

        let mut card = card_begin(ui, "Themes");
        let outer = ui;
        let ui = &mut card.content_ui;
        ui.horizontal(|ui| {
            if ui.button(tr("Import theme…")).clicked() {
                action = Some(Action::Import);
            }
            if ui.button(tr("Reload themes")).clicked() {
                action = Some(Action::Reload);
            }
            if ui.button(tr("Copy path")).clicked() {
                ui.ctx().copy_text(dir.display().to_string());
            }
        });
        helper(ui, dir.display().to_string());
        if !state.note.is_empty() {
            helper(ui, state.note.clone());
        }
        ui.add_space(4.0);
        egui::Grid::new("theme list")
            .num_columns(3)
            .striped(true)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                for item in theme::themes() {
                    let own = item.file.is_some();
                    let used = (item.palette.is_some() && self.settings.ui_theme == item.key)
                        || (item.palette.is_none() && self.settings.scheme == item.name);
                    match &mut state.renaming {
                        Some((key, text)) if own && *key == item.key => {
                            let field =
                                ui.add(egui::TextEdit::singleline(text).desired_width(180.0));
                            let enter =
                                field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter {
                                action = Some(Action::Rename(item, text.clone()));
                            }
                        }
                        _ => {
                            let name = RichText::new(item.name);
                            ui.label(if used {
                                name.strong().color(ui.visuals().hyperlink_color)
                            } else {
                                name
                            });
                        }
                    }
                    let kind = tr(match (&item.palette, &item.scheme) {
                        (Some(_), Some(_)) => "Interface and terminal",
                        (Some(_), None) => "Interface",
                        _ => "Terminal",
                    });
                    let whose = tr(if own { "yours" } else { "built-in" });
                    ui.label(RichText::new(format!("{kind}, {whose}")).weak());
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!used, egui::Button::new(tr("Apply")).small())
                            .clicked()
                        {
                            action = Some(Action::Apply(item));
                        }
                        if ui.small_button(tr("Export…")).clicked() {
                            action = Some(Action::Export(item));
                        }
                        if ui.small_button(tr("Duplicate")).clicked() {
                            action = Some(Action::Copy(item));
                        }
                        if !own {
                            return;
                        }
                        match &state.renaming {
                            Some((key, text)) if *key == item.key => {
                                if ui.small_button(tr("OK")).clicked() {
                                    action = Some(Action::Rename(item, text.clone()));
                                }
                                if ui.small_button(tr("Cancel")).clicked() {
                                    state.renaming = None;
                                }
                            }
                            _ => {
                                if ui.small_button(tr("Rename")).clicked() {
                                    state.renaming = Some((item.key, item.name.to_string()));
                                }
                            }
                        }
                        let sure = state.deleting == Some(item.key);
                        let text = tr(if sure { "Delete?" } else { "Delete" });
                        let text = RichText::new(text).color(theme::error());
                        if ui.small_button(text).clicked() {
                            if sure {
                                action = Some(Action::Delete(item));
                            } else {
                                state.deleting = Some(item.key);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        card_end(card, outer);

        if let Some(action) = action {
            self.theme_action(outer.ctx(), &dir, action, &mut state);
        }
        outer.data_mut(|d| d.insert_temp(id, state));
    }

    fn theme_action(
        &mut self,
        ctx: &egui::Context,
        dir: &std::path::Path,
        action: Action,
        state: &mut State,
    ) {
        let before = self.settings.clone();
        state.deleting = None;
        let done: Result<String, String> = match action {
            Action::Apply(item) => {
                if item.palette.is_some() {
                    self.settings.ui_theme = item.key.to_string();
                } else {
                    self.settings.scheme = item.name.to_string();
                }
                Ok(String::new())
            }
            Action::Export(item) => match rfd::FileDialog::new()
                .set_title(tr("Export theme"))
                .set_file_name(format!("{}.toml", item.name.replace([' ', '/'], "-")))
                .add_filter("TOML", &["toml"])
                .save_file()
            {
                Some(file) => std::fs::write(&file, &item.text)
                    .map(|()| format!("Saved {}", file.display()))
                    .map_err(|e| e.to_string()),
                None => Ok(String::new()),
            },
            Action::Import => {
                let files = rfd::FileDialog::new()
                    .set_title(tr("Import theme…"))
                    .add_filter("TOML", &["toml"])
                    .pick_files()
                    .unwrap_or_default();
                let mut notes = Vec::new();
                for file in files {
                    notes.push(match theme::import(dir, &file) {
                        Ok(name) => format!("{}: {name}", tr("Imported")),
                        Err(e) => format!("{}: {e}", file.display()),
                    });
                }
                Ok(notes.join("  "))
            }
            Action::Copy(item) => {
                theme::duplicate(dir, item).map(|name| format!("{}: {name}", tr("Added")))
            }
            Action::Rename(item, name) => theme::rename(dir, item, &name).map(|()| {
                let name = name.trim().to_string();
                if self.settings.ui_theme == item.key && item.palette.is_some() {
                    self.settings.ui_theme = name.clone();
                }
                if self.settings.scheme == item.name && item.scheme.is_some() {
                    self.settings.scheme = name;
                }
                state.renaming = None;
                String::new()
            }),
            Action::Delete(item) => theme::delete(item).map(|()| {
                if self.settings.scheme == item.name {
                    self.settings.scheme = "xTemir".into();
                }
                if self.settings.ui_theme == item.key {
                    let light = item.palette.is_some_and(|p| !p.dark);
                    self.settings.ui_theme = if light {
                        "github_light".into()
                    } else {
                        "refined_dark".into()
                    };
                }
                String::new()
            }),
            Action::Reload => Ok(String::new()),
        };
        let problems = theme::load_custom(dir);
        state.note = match done {
            Ok(note) if note.is_empty() => problems.join("  "),
            Ok(note) => msg(&note),
            Err(e) => msg(&e),
        };
        self.appearance_applied(ctx, &before);
        // The file of the theme in use may have changed too.
        self.apply_theme(ctx);
    }
}
