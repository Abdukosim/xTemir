//! The tabs of the last time: kept in `open-tabs.json`, back at the next start.
//!
//! The file has only the names of saved sessions, never hosts or users: the
//! sessions file may be encrypted, and this one is not. A tab comes back
//! unconnected and connects when it is opened.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::{Deserialize, Serialize};

use super::{Landing, Place, open_action};
use crate::app::{Action, App, Content, Tab};
use crate::config::Session;

pub const FILE: &str = "open-tabs.json";
/// Held by the xTemir that owns the file, so that a second window neither
/// opens the same tabs again nor writes over them.
const LOCK: &str = "open-tabs.lock";

/// How long a tab is shown before it connects: going past it with Ctrl+Tab
/// does not connect it.
const SETTLE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Shell,
    Files,
    Local,
    Dashboard,
    Hub,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct SavedTab {
    kind: Kind,
    /// Name of the saved session.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    /// Which one, when several sessions have that name.
    #[serde(default)]
    nth: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom: Option<String>,
    #[serde(default)]
    pinned: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
struct SavedTabs {
    tabs: Vec<SavedTab>,
    /// Place of the tab in use, among `tabs`.
    #[serde(default)]
    active: usize,
}

#[derive(Default)]
pub struct Restore {
    started: bool,
    /// The lock on `LOCK`; without it nothing is written.
    owner: Option<std::fs::File>,
    /// What the file has now.
    written: Option<SavedTabs>,
    /// The unconnected tab on the screen, since when, and whether it was
    /// already told to connect.
    shown: Option<(u64, Instant, bool)>,
}

/// Takes the lock of the folder; `None` when another xTemir has it.
fn own(path: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// The name of a saved session and its place among those of the same name.
fn reference(sessions: &[Session], s: &Session) -> Option<(String, usize)> {
    let named = || sessions.iter().filter(|o| o.name == s.name);
    let nth = named()
        .position(|o| o.host == s.host && o.folder == s.folder)
        .or_else(|| named().position(|o| o.host == s.host))?;
    Some((s.name.clone(), nth))
}

fn saved_tab(sessions: &[Session], tab: &Tab) -> Option<SavedTab> {
    let mut saved = SavedTab {
        kind: Kind::Shell,
        name: String::new(),
        nth: 0,
        custom: tab.custom.clone(),
        pinned: tab.pinned,
    };
    saved.kind = match &tab.content {
        Content::Dashboard => Kind::Dashboard,
        Content::Hub => Kind::Hub,
        content => {
            let files = matches!(content, Content::Files(_) | Content::Asleep { files: true });
            match reference(sessions, &tab.session) {
                Some((name, nth)) => {
                    (saved.name, saved.nth) = (name, nth);
                    if files { Kind::Files } else { Kind::Shell }
                }
                None if tab.session.is_local() => Kind::Local,
                // Quick Connect: its address is not written down here.
                None => return None,
            }
        }
    };
    Some(saved)
}

impl App {
    fn open_tabs_path(&self) -> PathBuf {
        self.path.with_file_name(FILE)
    }

    /// Every frame: brings the tabs back once, connects the one on the
    /// screen, and writes the list down when it changed.
    pub(crate) fn keep_tabs(&mut self, ctx: &egui::Context) {
        if !self.restore.started {
            self.restore.started = true;
            self.restore.owner = own(&self.path.with_file_name(LOCK));
            if self.restore.owner.is_some() && self.settings.restore_tabs && self.can_save() {
                self.restore_tabs();
                ctx.request_repaint();
            }
        }
        self.save_tabs();

        let asleep = self
            .tabs
            .get(self.active)
            .filter(|t| matches!(t.content, Content::Asleep { .. }))
            .map(|t| t.id);
        let Some(id) = asleep else {
            self.restore.shown = None;
            return;
        };
        let (since, told) = match self.restore.shown {
            Some((shown, since, told)) if shown == id => (since, told),
            _ => (Instant::now(), false),
        };
        self.restore.shown = Some((id, since, told));
        if told || self.dialog.is_some() {
            return;
        }
        let left = SETTLE.saturating_sub(since.elapsed());
        if left.is_zero() {
            self.restore.shown = Some((id, since, true));
            self.wake_tab(id, ctx);
            // The frame is over: show the connection, or the question, in the next.
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(left);
        }
    }

    /// Connects a tab of the last time, in its place. A question that is
    /// given up (PROD, password) leaves it as it is.
    pub(crate) fn wake_tab(&mut self, id: u64, ctx: &egui::Context) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return;
        };
        let Content::Asleep { files } = tab.content else {
            return;
        };
        self.landing = Some(Landing {
            name: tab.session.name.clone(),
            host: tab.session.host.clone(),
            custom: tab.custom.clone(),
            pinned: tab.pinned,
            place: Place::Instead(id),
        });
        let action = open_action(tab.session.clone(), files);
        self.run(action, ctx);
    }

    fn restore_tabs(&mut self) {
        let Some(saved) = std::fs::read_to_string(self.open_tabs_path())
            .ok()
            .and_then(|text| serde_json::from_str::<SavedTabs>(&text).ok())
        else {
            return;
        };
        let mut active = None;
        for (i, s) in saved.tabs.into_iter().enumerate() {
            let before = self.tabs.len();
            match s.kind {
                Kind::Dashboard => self.open_dashboard(),
                Kind::Hub if self.settings.hub.enabled => self.open_hub(),
                Kind::Hub => {}
                Kind::Local => self.add_tab(
                    crate::app::local_session(),
                    Content::Asleep { files: false },
                ),
                Kind::Shell | Kind::Files => {
                    let found = self
                        .store
                        .sessions
                        .iter()
                        .filter(|o| o.name == s.name)
                        .nth(s.nth)
                        .cloned();
                    // A session that was deleted since is left out.
                    if let Some(session) = found {
                        let files = s.kind == Kind::Files;
                        self.add_tab(session, Content::Asleep { files });
                    }
                }
            }
            if self.tabs.len() > before
                && let Some(tab) = self.tabs.get_mut(self.active)
            {
                tab.custom = s.custom;
                tab.pinned = s.pinned;
                if i == saved.active {
                    active = Some(tab.id);
                }
            }
        }
        // Pinned tabs are in front, whatever the file says.
        self.tabs.sort_by_key(|t| !t.pinned);
        self.active = active
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
    }

    /// Writes the list of tabs when it is not what the file has.
    pub(crate) fn save_tabs(&mut self) {
        // Behind the unlock screen the tabs are not back yet.
        if !self.restore.started || self.restore.owner.is_none() || !self.can_save() {
            return;
        }
        let mut now = SavedTabs::default();
        if self.settings.restore_tabs {
            for (i, tab) in self.tabs.iter().enumerate() {
                if let Some(saved) = saved_tab(&self.store.sessions, tab) {
                    if i == self.active {
                        now.active = now.tabs.len();
                    }
                    now.tabs.push(saved);
                }
            }
        }
        if self.restore.written.as_ref() == Some(&now) {
            return;
        }
        let path = self.open_tabs_path();
        if self.settings.restore_tabs {
            if let Ok(text) = serde_json::to_string_pretty(&now) {
                let _ = crate::config::write_atomic(&path, &text);
            }
        } else {
            let _ = std::fs::remove_file(&path);
        }
        self.restore.written = Some(now);
    }
}

/// What is shown in a tab that is not connected yet.
pub fn asleep_page(ui: &mut egui::Ui, id: u64, title: &str, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).max(20.0));
        ui.heading(title);
        ui.add_space(4.0);
        ui.weak(crate::lang::tr("This tab is not connected yet."));
        ui.add_space(10.0);
        if crate::ui::primary(ui, crate::lang::tr("Connect")).clicked() {
            actions.push(Action::WakeTab(id));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(name: &str, host: &str) -> Session {
        Session {
            name: name.into(),
            host: host.into(),
            user: "someone".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_saved_session_is_found_among_its_namesakes() {
        let all = [
            session("web", "10.0.0.1"),
            session("db", "10.0.0.2"),
            session("web", "10.0.0.3"),
        ];
        assert_eq!(reference(&all, &all[2]), Some(("web".into(), 1)));
        assert_eq!(reference(&all, &session("web", "10.0.0.9")), None);
    }

    #[test]
    fn the_file_has_no_addresses() {
        let all = [session("web", "10.0.0.1")];
        let tab = |s: Session| Tab {
            id: 1,
            session: s,
            content: Content::Asleep { files: true },
            number: 1,
            custom: Some("front".into()),
            retries: 0,
            retry_at: None,
            held: false,
            typing_ok: false,
            pinned: true,
            news: Default::default(),
        };
        let saved = saved_tab(&all, &tab(all[0].clone())).unwrap();
        assert!(saved.kind == Kind::Files && saved.pinned);
        let text = serde_json::to_string(&saved).unwrap();
        assert!(!text.contains("10.0.0.1") && !text.contains("someone"));
        assert_eq!(serde_json::from_str::<SavedTab>(&text).unwrap(), saved);
        // Not a saved session: left out.
        assert!(saved_tab(&all, &tab(session("quick", "10.1.1.1"))).is_none());
    }

    #[test]
    fn only_one_window_owns_the_list() {
        let path = std::env::temp_dir().join(format!("xtemir-tabs-{}.lock", std::process::id()));
        let first = own(&path);
        assert!(first.is_some() && own(&path).is_none());
        drop(first);
        assert!(own(&path).is_some());
        let _ = std::fs::remove_file(&path);
    }
}
