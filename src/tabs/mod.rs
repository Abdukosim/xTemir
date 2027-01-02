//! The tab bar: the strip of tabs (`strip`), the right-click menu of a tab
//! (`menu`), looks and colours (`style`), and here what is done with tabs:
//! moving, pinning, duplicating and reopening them.

use eframe::egui::{self, Key, Modifiers};

use crate::app::{Action, App, Content, Tab};
use crate::config::Session;

mod menu;
mod strip;
pub mod style;

/// How many closed tabs can be opened again.
const CLOSED_KEPT: usize = 20;

/// A tab that was closed: enough to open it again.
pub struct Closed {
    session: Session,
    files: bool,
}

/// The action that opens a session again as a shell or as a file window.
fn open_action(session: Session, files: bool) -> Action {
    if files {
        Action::Files(session)
    } else {
        Action::Connect(vec![session])
    }
}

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

/// The ids of the tabs that a "close many" command closes: pinned ones stay.
pub(crate) fn unpinned<'a>(tabs: impl IntoIterator<Item = &'a Tab>) -> Vec<u64> {
    tabs.into_iter()
        .filter(|t| !t.pinned)
        .map(|t| t.id)
        .collect()
}

/// Where a moved tab may land: pinned tabs stay before the others.
fn clamp_to_zone(at: usize, pinned: bool, pinned_tabs: usize) -> usize {
    if pinned {
        at.min(pinned_tabs)
    } else {
        at.max(pinned_tabs)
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
        let pinned_tabs = self.tabs.iter().filter(|t| t.pinned).count();
        self.tabs
            .insert(clamp_to_zone(at, moved.pinned, pinned_tabs), moved);
        if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = i;
        }
    }

    /// Ctrl+1…9 shows the tab at that place.
    pub(crate) fn tab_number_keys(&mut self, ctx: &egui::Context) {
        const NUMBERS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        // Not with Shift, nor with AltGr (Ctrl+Alt) that types characters.
        let m = ctx.input(|i| i.modifiers);
        if !m.ctrl || m.shift || m.alt {
            return;
        }
        for (i, key) in NUMBERS.into_iter().enumerate().take(self.tabs.len()) {
            if ctx.input_mut(|input| input.consume_key(Modifiers::CTRL, key)) {
                self.active = i;
                self.focus_terminal = true;
            }
        }
    }

    /// Pins a tab after the other pinned ones, or unpins it to the front of
    /// the rest.
    pub(crate) fn toggle_pin(&mut self, id: u64) {
        let active = self.tabs.get(self.active).map(|t| t.id);
        let Some(from) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let mut tab = self.tabs.remove(from);
        tab.pinned = !tab.pinned;
        let at = self.tabs.iter().filter(|t| t.pinned).count();
        self.tabs.insert(at, tab);
        if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = i;
        }
    }

    /// Another tab of the same session.
    pub(crate) fn duplicate_tab(&self, id: u64) -> Option<Action> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        match tab.content {
            Content::Dashboard | Content::Hub => None,
            Content::Files(_) => Some(open_action(tab.session.clone(), true)),
            _ => Some(open_action(tab.session.clone(), false)),
        }
    }

    /// Notes a tab that is being closed, so that it can be opened again.
    pub(crate) fn remember_closed(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if matches!(tab.content, Content::Dashboard | Content::Hub) {
            return;
        }
        self.closed_tabs.push(Closed {
            session: tab.session.clone(),
            files: matches!(tab.content, Content::Files(_)),
        });
        if self.closed_tabs.len() > CLOSED_KEPT {
            self.closed_tabs.remove(0);
        }
    }

    /// The last closed tab, to be opened again.
    pub(crate) fn reopen_action(&mut self) -> Option<Action> {
        self.closed_tabs
            .pop()
            .map(|c| open_action(c.session, c.files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_tabs_stay_in_front() {
        // Two pinned tabs: a pinned one cannot go past them, others not before.
        assert_eq!(clamp_to_zone(5, true, 1), 1);
        assert_eq!(clamp_to_zone(0, false, 2), 2);
        assert_eq!(clamp_to_zone(3, false, 2), 3);
    }
}
