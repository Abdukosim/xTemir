//! The Snippets panel under the terminal (list on the left, preview and
//! actions on the right) and the code behind it.

use eframe::egui::{self, Align, Layout, RichText};

use crate::app::{Action, App};
use crate::config::Session;
use crate::dialogs::Dialog;
use crate::options::widgets::{accent, on_accent, seg, seg_group};
use crate::settings::{Snippet, SnippetScope};
use crate::snippets::{self, Origin, Resolved};
use crate::ui::{Kind, Pic};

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

/// Everything of one snippet fits: title, scope, one line of text, Send.
const MIN_H: f32 = 180.0;
const LIST_W: f32 = 290.0;
const ROW_H: f32 = 24.0;

/// The search field: a drawn magnifier and the text in one frame.
fn search_field(ui: &mut egui::Ui, text: &mut String) {
    let back = ui.painter().add(egui::Shape::Noop);
    let size = egui::vec2(ui.available_width(), crate::ui::BAR_H);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let at = egui::pos2(rect.left() + 14.0, rect.center().y);
    let weak = ui.visuals().weak_text_color();
    crate::ui::pic_sized(ui.painter(), at, Pic::Search, weak, 0.85);
    let inner = egui::Rect::from_min_max(
        rect.min + egui::vec2(26.0, 2.0),
        rect.max - egui::vec2(8.0, 2.0),
    );
    let edit = egui::TextEdit::singleline(text)
        .align(egui::Align2::LEFT_CENTER)
        .frame(egui::Frame::NONE)
        .hint_text(crate::lang::tr("Search…"))
        .desired_width(inner.width());
    let field = ui.put(inner, edit);
    crate::ui::field_frame(ui, back, rect, field.has_focus());
}

/// A line of the list over the whole width: the name (on the accent colour
/// when it is picked) and where the snippet comes from.
fn list_row(ui: &mut egui::Ui, name: &str, origin: Origin, selected: bool, indent: f32) -> egui::Response {
    let size = egui::vec2(ui.available_width(), ROW_H);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::ListBoxOption, ui.is_enabled(), selected, name)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let v = ui.visuals();
    let p = ui.painter();
    if selected || response.hovered() {
        p.rect_filled(rect, 4.0, v.text_color().gamma_multiply(0.08));
    }
    let y = rect.center().y;
    let tag_color = if origin == Origin::Host { accent(ui) } else { v.weak_text_color() };
    let tag = p.text(
        egui::pos2(rect.right() - 8.0, y),
        egui::Align2::RIGHT_CENTER,
        crate::lang::tr(origin.label()),
        egui::FontId::proportional(11.0),
        tag_color,
    );
    let left = rect.left() + 8.0 + indent;
    let color = if selected { on_accent(ui) } else { v.text_color() };
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_string(),
        egui::FontId::proportional(13.0),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((tag.left() - left - 10.0).max(20.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(left, y - galley.size().y / 2.0);
    if selected {
        let chip = egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(5.0, 2.0));
        p.rect_filled(chip, 4.0, accent(ui));
    }
    p.galley(at, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The text of a snippet: the command word of every line stands out.
fn command_text(ui: &egui::Ui, text: &str) -> egui::text::LayoutJob {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let plain = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
    let word = egui::TextFormat::simple(font.clone(), accent(ui));
    let note = egui::TextFormat::simple(font, ui.visuals().weak_text_color());
    let mut job = egui::text::LayoutJob::default();
    let mut continued = false;
    for line in text.split_inclusive('\n') {
        let start = line.len() - line.trim_start().len();
        if line[start..].starts_with('#') {
            job.append(line, 0.0, note.clone());
        } else if continued {
            job.append(line, 0.0, plain.clone());
        } else {
            let end = line[start..]
                .find(char::is_whitespace)
                .map_or(line.len(), |i| start + i);
            job.append(&line[..end], 0.0, word.clone());
            job.append(&line[end..], 0.0, plain.clone());
        }
        continued = line.trim_end().ends_with('\\');
    }
    job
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
                .size_range(MIN_H..=620.0)
        } else {
            egui::Panel::bottom("snippets bar")
                .resizable(false)
                .exact_size(30.0)
        };
        let r = panel.show(ui, |ui| {
            ui.horizontal(|ui| {
                if open {
                    // As high as the filter, so that the title is level with it.
                    ui.set_min_height(28.0);
                }
                let dir = if open { crate::ui::Tri::Down } else { crate::ui::Tri::Right };
                let title = RichText::new(crate::lang::tr("SNIPPETS")).strong();
                let color = ui.visuals().text_color();
                if crate::ui::triangle_text(ui, dir, title, color).clicked() {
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
                        ui.add(egui::Label::new(RichText::new(t).small()).truncate());
                    }
                });
            });
            if !open {
                return;
            }
            ui.add(egui::Separator::default().spacing(4.0));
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
            let can_send = self.snippets_panel_wanted();
            // Fixed places, so that the contents never stretch the panel.
            let area = ui.available_rect_before_wrap();
            let list_w = LIST_W.min(area.width() * 0.4);
            let split = area.left() + list_w + 8.0;
            let line = ui.visuals().widgets.noninteractive.bg_stroke;
            ui.painter().vline(split, area.y_range(), line);
            let left = egui::Rect::from_min_max(area.min, egui::pos2(split - 8.0, area.bottom()));
            let right = egui::Rect::from_min_max(egui::pos2(split + 10.0, area.top()), area.max);
            crate::ui::in_rect(ui, left, |ui| self.snippet_list(ui, &list, can_send, actions));
            crate::ui::in_rect(ui, right, |ui| {
                match resolved.iter().find(|r| r.snippet.name == self.snip.selected) {
                    Some(r) => self.snippet_view(ui, r, &known, can_send, actions),
                    None => {
                        ui.weak(crate::lang::tr("Add a snippet to edit it here."));
                    }
                }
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

    /// Left: search, the list, "New snippet" at the bottom.
    fn snippet_list(
        &mut self,
        ui: &mut egui::Ui,
        list: &[&Resolved],
        can_send: bool,
        actions: &mut Vec<Action>,
    ) {
        search_field(ui, &mut self.snip.search);
        let rows = (ui.available_height() - crate::ui::BUTTON_H - 2.0 * ui.spacing().item_spacing.y)
            .max(ROW_H);
        egui::ScrollArea::vertical()
            .id_salt("snippet list")
            .auto_shrink([false, false])
            .max_height(rows)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if list.is_empty() {
                    ui.weak(crate::lang::tr("No snippets yet."));
                }
                let mut row = |ui: &mut egui::Ui, r: &Resolved, label: &str, indent: f32| {
                    let sel = self.snip.selected == r.snippet.name;
                    let resp = list_row(ui, label, r.origin, sel, indent);
                    if resp.clicked() {
                        self.snip.selected = r.snippet.name.clone();
                    }
                    if resp.double_clicked() && can_send {
                        actions.push(Action::SendSnippet(r.snippet.clone()));
                    }
                };
                let group_of = |r: &Resolved| {
                    r.snippet
                        .name
                        .split_once('/')
                        .filter(|(g, _)| !g.is_empty())
                        .map(|(g, n)| (g.to_string(), n.trim().to_string()))
                };
                let mut groups: Vec<String> = Vec::new();
                for (g, _) in list.iter().filter_map(|r| group_of(r)) {
                    if !groups.contains(&g) {
                        groups.push(g);
                    }
                }
                for g in groups {
                    ui.label(RichText::new(&g).strong().color(accent(ui)));
                    for r in list {
                        if let Some((_, n)) = group_of(r).filter(|(gg, _)| *gg == g) {
                            row(ui, r, &n, 12.0);
                        }
                    }
                }
                for r in list.iter().filter(|r| group_of(r).is_none()) {
                    if r.snippet.name.trim().is_empty() {
                        row(ui, r, &crate::lang::tr("(no name)"), 0.0);
                    } else {
                        row(ui, r, &r.snippet.name, 0.0);
                    }
                }
            });
        if crate::ui::pic_button(ui, Pic::Plus, &crate::lang::tr("New snippet"), Kind::Secondary)
            .clicked()
        {
            actions.push(Action::EditSnippet(None));
        }
    }

    /// Right: the name with its buttons, the scope, the text, Send.
    fn snippet_view(
        &self,
        ui: &mut egui::Ui,
        r: &Resolved,
        known: &std::collections::BTreeMap<String, String>,
        can_send: bool,
        actions: &mut Vec<Action>,
    ) {
        let s = &r.snippet;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), crate::ui::BUTTON_H),
            Layout::right_to_left(Align::Center),
            |ui| {
                // From the right end: ⋮, Delete, Copy, Edit; the name has the rest.
                let (edit, copy, delete) = (
                    crate::lang::tr("Edit"),
                    crate::lang::tr("Copy"),
                    crate::lang::tr("Delete"),
                );
                let width: f32 = [&edit, &copy, &delete]
                    .iter()
                    .map(|t| crate::ui::pic_button_width(ui, t) + ui.spacing().item_spacing.x)
                    .sum();
                // Too narrow for the words: only the pictures.
                let words = ui.available_width() > width + 190.0;
                let button = |ui: &mut egui::Ui, pic: Pic, text: &str, kind: Kind| {
                    if words {
                        crate::ui::pic_button(ui, pic, text, kind).clicked()
                    } else {
                        crate::ui::pic_button(ui, pic, "", kind).on_hover_text(text).clicked()
                    }
                };
                let more = crate::ui::BarButton::new(Pic::Dots, "")
                    .show(ui)
                    .on_hover_text(crate::lang::tr("More"));
                egui::Popup::menu(&more).show(|ui| {
                    if ui.button(crate::lang::tr("New snippet")).clicked() {
                        actions.push(Action::EditSnippet(None));
                    }
                    let host = r.origin == Origin::Host;
                    let move_up = egui::Button::new(crate::lang::tr("Move to Global"));
                    if ui.add_enabled(host, move_up).clicked() {
                        actions.push(Action::SnippetToGlobal(r.index));
                    }
                });
                if button(ui, Pic::Trash, &delete, Kind::Danger) {
                    actions.push(Action::DeleteSnippet(r.origin, r.index));
                }
                if button(ui, Pic::Copy, &copy, Kind::Secondary) {
                    ui.ctx().copy_text(s.text.clone());
                }
                if button(ui, Pic::Pencil, &edit, Kind::Secondary) {
                    actions.push(Action::EditSnippet(Some((r.origin, r.index))));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let name = s.name.rsplit('/').next().unwrap_or(&s.name).trim();
                    let room = (ui.available_width() - 70.0).max(30.0);
                    ui.scope(|ui| {
                        ui.set_max_width(room);
                        ui.add(egui::Label::new(RichText::new(name).size(16.0).strong()).truncate());
                    });
                    badge(ui, r.origin);
                });
            },
        );
        let scope = match (r.origin, &s.scope) {
            (Origin::Host, _) => "This host".to_string(),
            (_, SnippetScope::Group(g)) => format!("Group {g}"),
            (_, SnippetScope::Tag(t)) => format!("Tag {t}"),
            _ => "Global (all hosts)".to_string(),
        };
        let scope = crate::lang::msg(&scope);
        ui.label(
            RichText::new(format!("{}: {scope}", crate::lang::tr("Scope")))
                .small()
                .weak(),
        );
        let (preview, missing) = snippets::expand(&s.text, known);
        let asks = if missing.is_empty() { 0.0 } else { 20.0 };
        // What the Send row, the frame and the gaps leave for the text.
        let room = ui.available_height() - crate::ui::BUTTON_H - asks - 28.0;
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(5)
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("snippet preview")
                    .auto_shrink([false, true])
                    .max_height(room.max(18.0))
                    .min_scrolled_height(18.0)
                    .show(ui, |ui| {
                        ui.label(command_text(ui, &preview));
                    });
                if !missing.is_empty() {
                    let names: Vec<String> = missing.iter().map(|m| format!("{{{m}}}")).collect();
                    let text = format!("{} {}", crate::lang::tr("Asks for:"), names.join(" "));
                    ui.add(egui::Label::new(RichText::new(text).small().weak()).truncate());
                }
            });
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let send = ui.add_enabled_ui(can_send, |ui| {
                crate::ui::pic_button(ui, Pic::Play, &crate::lang::tr("Send"), Kind::Primary)
            });
            if send.inner.clicked() {
                actions.push(Action::SendSnippet(s.clone()));
            }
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
            let hint = RichText::new(crate::lang::tr(hint)).small().weak();
            ui.add(egui::Label::new(hint).truncate());
        });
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
