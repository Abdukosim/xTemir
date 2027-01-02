//! The right-click menu of a tab.

use eframe::egui::{self, Color32};

use crate::app::{Action, App, ColorTarget, Content, PaneCmd, Tab, menu_detail};

impl App {
    /// The right-click menu of a tab.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tab_menu(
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
        let session_tab = !matches!(tab.content, Content::Dashboard | Content::Hub);
        if btn(ui, "Duplicate", "Duplicate Tab", session_tab) {
            actions.push(Action::DuplicateTab(tab.id));
            ui.close();
        }
        let pin = if tab.pinned { "Unpin Tab" } else { "Pin Tab" };
        if btn(ui, "Pin Session Manager", pin, true) {
            actions.push(Action::TogglePin(tab.id));
            ui.close();
        }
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
        if !self.closed_tabs.is_empty()
            && crate::menu::Item::new("Reconnect", crate::lang::tr("Reopen Closed Tab"))
                .keys(&self.shortcut_text("reopen_tab"))
                .show(ui)
                .clicked()
        {
            actions.push(Action::ReopenTab);
            ui.close();
        }
        crate::iconset::submenu(ui, "Close Other Tabs", "More ways to close", |ui| {
            // Pinned tabs are left open by all of these.
            let mut others = super::unpinned(&self.tabs);
            others.retain(|id| *id != tab.id);
            if btn(
                ui,
                "Close Other Tabs",
                "Close Other Tabs",
                !others.is_empty(),
            ) {
                actions.push(Action::CloseTabs(others));
                ui.close();
            }
            let right = super::unpinned(self.tabs.iter().filter(|t| ids[i + 1..].contains(&t.id)));
            if btn(
                ui,
                "Close Tabs to the Right",
                "Close Tabs to the Right",
                !right.is_empty(),
            ) {
                actions.push(Action::CloseTabs(right));
                ui.close();
            }
            if crate::iconset::danger(ui, "Close All Tabs", "Close All Tabs", true).clicked() {
                actions.push(Action::CloseTabs(super::unpinned(&self.tabs)));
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
