//! The Snippets panel under the terminal (list on the left, preview and
//! actions on the right) and the code behind it.

use eframe::egui::{self, Align, Layout, RichText};

use crate::app::{Action, App};
use crate::config::Session;
use crate::dialogs::Dialog;
use crate::options::widgets::{accent, seg, seg_group};
use crate::settings::{Snippet, SnippetScope};
use crate::snippets::{self, Origin, Resolved};

#[derive(Default)]
pub struct PanelState {
    /// 0 all, 1 global, 2 this host.
    pub filter: u8,
    pub search: String,
    /// Name of the snippet picked in the list.
    pub selected: String,
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{t:x}-{:x}", N.fetch_add(1, Ordering::Relaxed))
}

fn badge(ui: &mut egui::Ui, origin: Origin) {
    let c = if origin == Origin::Host {
        accent(ui)
    } else {
        ui.visuals().weak_text_color()
    };
    ui.label(RichText::new(crate::lang::tr(origin.label())).small().strong().color(c));
}

/// `key=value` lines of a host's variables.
pub fn vars_to_text(s: &Session) -> String {
    s.vars
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn text_to_vars(text: &str) -> std::collections::BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().trim_matches(['{', '}']).to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

impl App {
    fn active_session(&self) -> Option<Session> {
        self.tabs.get(self.active).map(|t| t.session.clone())
    }

    /// The panel belongs to terminal tabs.
    pub fn snippets_panel_wanted(&self) -> bool {
        self.tabs
            .get(self.active)
            .is_some_and(|t| t.content.terminal().is_some())
    }

    pub fn snippets_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let open = self.settings.snippets_open;
        let session = self.active_session();
        let resolved = snippets::resolve(&self.settings.snippets, session.as_ref());
        let known = session.as_ref().map(snippets::known_vars).unwrap_or_default();
        let mut toggle = false;
        let panel = if open {
            egui::Panel::bottom("snippets")
                .resizable(true)
                .default_size(self.settings.snippets_height)
                .size_range(110.0..=620.0)
        } else {
            egui::Panel::bottom("snippets bar")
                .resizable(false)
                .exact_size(30.0)
        };
        let r = panel.show(ui, |ui| {
            ui.horizontal(|ui| {
                let dir = if open { crate::ui::Tri::Down } else { crate::ui::Tri::Right };
                let title = RichText::new(crate::lang::tr("SNIPPETS")).strong();
                if crate::ui::triangle_text(ui, dir, title, accent(ui)).clicked() {
                    toggle = true;
                }
                if open {
                    ui.add_space(8.0);
                    seg_group(ui, |ui| {
                        seg(ui, &mut self.snip.filter, 0, crate::lang::tr("All"));
                        seg(ui, &mut self.snip.filter, 1, crate::lang::tr("Global"));
                        seg(ui, &mut self.snip.filter, 2, crate::lang::tr("This host"));
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (text, dir) = if open {
                        ("collapse", crate::ui::Tri::Down)
                    } else {
                        ("expand", crate::ui::Tri::Up)
                    };
                    let weak = ui.visuals().weak_text_color();
                    if crate::ui::triangle_text(ui, dir, RichText::new(crate::lang::tr(text)), weak)
                        .clicked()
                    {
                        toggle = true;
                    }
                    if let Some(s) = &session {
                        let mut t = s.name.clone();
                        let tags = s.tag_list();
                        if !tags.is_empty() {
                            t.push_str(&format!(" · {} {}", crate::lang::tr("tag"), tags.join(", ")));
                        }
                        ui.label(RichText::new(t).weak().small());
                    }
                });
            });
            if !open {
                return;
            }
            ui.separator();
            let list: Vec<&Resolved> = resolved
                .iter()
                .filter(|r| match self.snip.filter {
                    1 => r.origin == Origin::Global,
                    2 => r.origin == Origin::Host,
                    _ => true,
                })
                .filter(|r| {
                    let q = self.snip.search.trim().to_lowercase();
                    q.is_empty()
                        || r.snippet.name.to_lowercase().contains(&q)
                        || r.snippet.text.to_lowercase().contains(&q)
                })
                .collect();
            if !list.iter().any(|r| r.snippet.name == self.snip.selected) {
                self.snip.selected = list
                    .first()
                    .map(|r| r.snippet.name.clone())
                    .unwrap_or_default();
            }
            let height = ui.available_height();
            let can_send = self.snippets_panel_wanted();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(300.0, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.snip.search)
                                .hint_text(crate::lang::tr("Search…"))
                                .desired_width(f32::INFINITY),
                        );
                        egui::ScrollArea::vertical()
                            .id_salt("snippet list")
                            .auto_shrink([false, false])
                            .max_height((height - 62.0).max(40.0))
                            .show(ui, |ui| {
                                if list.is_empty() {
                                    ui.weak(crate::lang::tr("No snippets yet."));
                                }
                                let mut groups: Vec<&str> = Vec::new();
                                for r in &list {
                                    if let Some((g, _)) = r.snippet.name.split_once('/')
                                        && !g.is_empty()
                                        && !groups.contains(&g)
                                    {
                                        groups.push(g);
                                    }
                                }
                                let mut row = |ui: &mut egui::Ui, r: &Resolved, label: &str| {
                                    ui.horizontal(|ui| {
                                        ui.add_space(if label == r.snippet.name { 0.0 } else { 12.0 });
                                        let sel = self.snip.selected == r.snippet.name;
                                        let resp = ui.selectable_label(sel, label);
                                        if resp.clicked() {
                                            self.snip.selected = r.snippet.name.clone();
                                        }
                                        if resp.double_clicked() && can_send {
                                            actions.push(Action::SendSnippet(r.snippet.clone()));
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| badge(ui, r.origin),
                                        );
                                    });
                                };
                                for g in groups {
                                    ui.label(RichText::new(format!("> {g}")).strong().color(accent(ui)));
                                    for r in &list {
                                        if let Some((gg, n)) = r.snippet.name.split_once('/')
                                            && gg == g
                                        {
                                            row(ui, r, n.trim());
                                        }
                                    }
                                }
                                for r in &list {
                                    let grouped = r
                                        .snippet
                                        .name
                                        .split_once('/')
                                        .is_some_and(|(g, _)| !g.is_empty());
                                    if !grouped {
                                        let l = if r.snippet.name.trim().is_empty() {
                                            &*crate::lang::tr("(no name)")
                                        } else {
                                            r.snippet.name.as_str()
                                        };
                                        row(ui, r, l);
                                    }
                                }
                            });
                        if crate::ui::secondary(ui, format!("+ {}", crate::lang::tr("New snippet")))
                            .clicked()
                        {
                            actions.push(Action::EditSnippet(None));
                        }
                    },
                );
                ui.separator();
                ui.vertical(|ui| {
                    let Some(r) = resolved.iter().find(|r| r.snippet.name == self.snip.selected)
                    else {
                        ui.weak(crate::lang::tr("Add a snippet to edit it here."));
                        return;
                    };
                    let s = &r.snippet;
                    ui.horizontal(|ui| {
                        ui.heading(s.name.rsplit('/').next().unwrap_or(&s.name).trim());
                        badge(ui, r.origin);
                    });
                    let scope = match (r.origin, &s.scope) {
                        (Origin::Host, _) => "This host".to_string(),
                        (_, SnippetScope::Group(g)) => format!("Group {g}"),
                        (_, SnippetScope::Tag(t)) => format!("Tag {t}"),
                        _ => "Global (all hosts)".to_string(),
                    };
                    ui.label(
                        RichText::new(format!("{}: {scope}", crate::lang::tr("Scope"))).weak(),
                    );
                    let (preview, missing) = snippets::expand(&s.text, &known);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt("snippet preview")
                            .max_height((height - 120.0).max(30.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(preview).monospace());
                            });
                        if !missing.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    crate::lang::tr("Asks for:"),
                                    missing
                                        .iter()
                                        .map(|m| format!("{{{m}}}"))
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                ))
                                .small()
                                .weak(),
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                can_send,
                                egui::Button::new(
                                    RichText::new(format!("▶ {}", crate::lang::tr("Send")))
                                        .strong()
                                        .color(crate::options::widgets::on_accent(ui)),
                                )
                                .fill(accent(ui)),
                            )
                            .clicked()
                        {
                            actions.push(Action::SendSnippet(s.clone()));
                        }
                        if crate::ui::secondary(ui, crate::lang::tr("Edit")).clicked() {
                            actions.push(Action::EditSnippet(Some((r.origin, r.index))));
                        }
                        if crate::ui::secondary(ui, crate::lang::tr("Copy")).clicked() {
                            ui.ctx().copy_text(s.text.clone());
                        }
                        if r.origin == Origin::Host
                            && crate::ui::secondary(ui, crate::lang::tr("Move to Global")).clicked()
                        {
                            actions.push(Action::SnippetToGlobal(r.index));
                        }
                        if crate::ui::secondary(ui, crate::lang::tr("Delete")).clicked() {
                            actions.push(Action::DeleteSnippet(r.origin, r.index));
                        }
                    });
                    let hint = if r.origin == Origin::Host
                        && self.settings.snippets.iter().any(|g| g.name == s.name)
                    {
                        "The host list overrides a global snippet with the same name."
                    } else if s.confirm {
                        "Asks before sending."
                    } else if s.enter {
                        "Runs after typing (Enter)."
                    } else {
                        "Types the text; you press Enter."
                    };
                    ui.label(RichText::new(crate::lang::tr(hint)).small().weak());
                });
            });
        });
        if toggle {
            self.settings.snippets_open = !open;
            self.save_settings();
        } else if open {
            let h = r.response.rect.height();
            if (h - self.settings.snippets_height).abs() > 1.0 && h > 100.0 {
                self.settings.snippets_height = h;
            }
        }
    }

    /// Types a snippet into the active terminal, asking first for what is
    /// missing (a value of a `{variable}`, or a confirmation).
    pub fn send_snippet(&mut self, s: &Snippet) {
        let known = self
            .active_session()
            .as_ref()
            .map(snippets::known_vars)
            .unwrap_or_default();
        let (text, missing) = snippets::expand(&s.text, &known);
        if missing.is_empty() && !s.confirm {
            self.type_snippet(&text, s.enter);
        } else {
            self.dialog = Some(Dialog::SnippetAsk {
                name: s.name.clone(),
                text: s.text.clone(),
                enter: s.enter,
                known,
                missing: missing.into_iter().map(|m| (m, String::new())).collect(),
            });
        }
    }

    pub fn type_snippet(&mut self, text: &str, enter: bool) {
        if let Some(t) = self
            .tabs
            .get(self.active)
            .and_then(|t| t.content.terminal())
        {
            t.send(snippets::to_input(text, enter).into_bytes());
        }
    }

    fn with_host(&mut self, name: &str, host: &str, f: impl Fn(&mut Session)) {
        if let Some(s) = self
            .store
            .sessions
            .iter_mut()
            .find(|s| s.name == name && s.host == host)
        {
            f(s);
        }
        for t in &mut self.tabs {
            if t.session.name == name && t.session.host == host {
                f(&mut t.session);
            }
        }
    }

    pub fn open_snippet_edit(&mut self, origin: Option<(Origin, usize)>) {
        let session = self.active_session();
        let host = session.as_ref().map(|s| (s.name.clone(), s.host.clone()));
        let mut kind = if self.snip.filter == 2 && host.is_some() { 1 } else { 0 };
        let mut value = String::new();
        let mut draft = Snippet::default();
        if let Some((o, i)) = origin {
            let found = if o == Origin::Host {
                session.as_ref().and_then(|s| s.snippets.get(i))
            } else {
                self.settings.snippets.get(i)
            };
            if let Some(s) = found {
                draft = s.clone();
                (kind, value) = match (o, &s.scope) {
                    (Origin::Host, _) => (1, String::new()),
                    (_, SnippetScope::Group(g)) => (2, g.clone()),
                    (_, SnippetScope::Tag(t)) => (3, t.clone()),
                    _ => (0, String::new()),
                };
            }
        }
        if value.is_empty()
            && let Some(s) = &session
        {
            value = match kind {
                2 => s.folder.clone(),
                3 => s.tag_list().first().cloned().unwrap_or_default(),
                _ => String::new(),
            };
        }
        self.dialog = Some(Dialog::SnippetEdit {
            origin,
            draft,
            kind,
            value,
            host,
            vars: session.as_ref().map(vars_to_text).unwrap_or_default(),
            error: String::new(),
        });
    }

    /// Stores an edited snippet where its scope says, moving it out of the
    /// place it came from. `kind`: 0 global, 1 this host, 2 group, 3 tag.
    pub fn save_snippet(
        &mut self,
        origin: Option<(Origin, usize)>,
        mut draft: Snippet,
        kind: u8,
        value: &str,
        host: Option<(String, String)>,
        vars: &str,
    ) -> Result<(), String> {
        draft.name = draft.name.trim().to_string();
        if draft.name.is_empty() {
            return Err("The name is empty.".into());
        }
        let value = value.trim().to_string();
        draft.scope = match kind {
            2 | 3 if value.is_empty() => return Err("Choose a group or write a tag.".into()),
            2 => SnippetScope::Group(value),
            3 => SnippetScope::Tag(value.to_uppercase()),
            _ => SnippetScope::Global,
        };
        let host_key = match (kind == 1 || matches!(origin, Some((Origin::Host, _))), host) {
            (true, Some((n, h))) => {
                if !self.store.sessions.iter().any(|s| s.name == n && s.host == h) {
                    return Err("Save the host in the sessions list first.".into());
                }
                Some((n, h))
            }
            (true, None) => return Err("Open a host tab to use the host scope.".into()),
            _ => None,
        };
        if draft.id.is_empty() {
            draft.id = new_id();
        }
        // Take it out of the old place, remembering the position.
        let mut pos = None;
        match origin {
            Some((Origin::Host, i)) => {
                if let Some((n, h)) = &host_key {
                    self.with_host(n, h, |s| {
                        if i < s.snippets.len() {
                            s.snippets.remove(i);
                        }
                    });
                    pos = Some((true, i));
                }
            }
            Some((_, i)) if i < self.settings.snippets.len() => {
                self.settings.snippets.remove(i);
                pos = Some((false, i));
            }
            _ => {}
        }
        if kind == 1 {
            let (n, h) = host_key.clone().unwrap_or_default();
            let at = pos.filter(|p| p.0).map(|p| p.1);
            let vars = text_to_vars(vars);
            self.with_host(&n, &h, |s| {
                let i = at.unwrap_or(s.snippets.len()).min(s.snippets.len());
                s.snippets.insert(i, draft.clone());
                s.vars = vars.clone();
            });
        } else {
            let at = pos.filter(|p| !p.0).map(|p| p.1);
            let i = at.unwrap_or(self.settings.snippets.len()).min(self.settings.snippets.len());
            self.settings.snippets.insert(i, draft);
        }
        self.snip.selected = String::new();
        self.save();
        self.save_settings();
        Ok(())
    }

    pub fn delete_snippet(&mut self, origin: Origin, index: usize) {
        if origin == Origin::Host {
            if let Some(s) = self.active_session() {
                self.with_host(&s.name, &s.host, |s| {
                    if index < s.snippets.len() {
                        s.snippets.remove(index);
                    }
                });
                self.save();
            }
        } else if index < self.settings.snippets.len() {
            self.settings.snippets.remove(index);
            self.save_settings();
        }
    }

    pub fn snippet_to_global(&mut self, index: usize) {
        let Some(s) = self.active_session() else {
            return;
        };
        let Some(mut snippet) = s.snippets.get(index).cloned() else {
            return;
        };
        snippet.scope = SnippetScope::Global;
        self.delete_snippet(Origin::Host, index);
        self.settings.snippets.push(snippet);
        self.save_settings();
    }
}
