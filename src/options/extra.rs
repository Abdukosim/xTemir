//! Options pages for SSH algorithm lists, tags and the Sessions panel.

use eframe::egui;

use super::widgets::{accent, helper, row, seg, seg_group, slider, switch};
use super::{options_card, page_title};
use crate::app::App;
use crate::settings::{AlgoPref, TagDef, TagRule};

/// A reorderable list of algorithms. Returns true when something changed.
fn algo_editor(
    ui: &mut egui::Ui,
    id: &str,
    pref: &mut AlgoPref,
    known: &[String],
    use_text: &str,
    note: &str,
) -> bool {
    let mut changed = ui
        .checkbox(&mut pref.custom, crate::lang::tr(use_text))
        .changed();
    helper(ui, crate::lang::tr(note));
    if known.is_empty() {
        helper(
            ui,
            crate::lang::tr("The list could not be read from the local ssh."),
        );
        return changed;
    }
    if !pref.custom {
        return changed;
    }
    let mut order = pref.merged(known);
    let mut swap = None;
    let last = order.len().saturating_sub(1);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(300.0)
        .show(ui, |ui| {
            for (n, name) in order.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut on = !pref.off.contains(name);
                    if switch(ui, &mut on, name).changed() {
                        pref.off.retain(|k| k != name);
                        if !on {
                            pref.off.push(name.clone());
                        }
                        changed = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(n < last, egui::Button::new("▼")).clicked() {
                            swap = Some((n, n + 1));
                        }
                        if ui.add_enabled(n > 0, egui::Button::new("▲")).clicked() {
                            swap = Some((n, n - 1));
                        }
                    });
                });
            }
        });
    if let Some((a, b)) = swap {
        order.swap(a, b);
        changed = true;
    }
    if ui
        .button(crate::lang::tr("Reset to the default order"))
        .clicked()
    {
        pref.order.clear();
        pref.off.clear();
        changed = true;
    } else {
        pref.order = order;
    }
    changed
}

fn hex_button(ui: &mut egui::Ui, text: &mut String) -> bool {
    let mut c = crate::config::parse_hex(text).unwrap_or(egui::Color32::GRAY);
    if ui.color_edit_button_srgba(&mut c).changed() {
        *text = crate::tabcolor::hex(c);
        return true;
    }
    false
}

/// A color that may be unset: the button shows `empty` until a color is picked.
fn optional_color(ui: &mut egui::Ui, text: &mut String, empty: &str) {
    if text.is_empty() {
        if ui.button(crate::lang::tr(empty)).clicked() {
            *text = "#6b8cd6".into();
        }
    } else {
        hex_button(ui, text);
        if ui.small_button("×").clicked() {
            text.clear();
        }
    }
}

impl App {
    pub(super) fn page_kex(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Key exchange"));
        let before = self.settings.clone();
        options_card(ui, "Key exchange algorithms", |ui| {
            algo_editor(
                ui,
                "kex list",
                &mut self.settings.kex,
                &crate::ssh::kex_names(),
                "Use my own order (all sessions)",
                "The first one that the server supports is used. Names that the local ssh \
                 does not know are not listed. A session's own SSH options win over this list.",
            );
        });
        options_card(ui, "Renegotiating keys", |ui| {
            switch(
                ui,
                &mut self.settings.rekey_custom,
                crate::lang::tr("Change the keys of long connections (all sessions)"),
            );
            ui.add_enabled_ui(self.settings.rekey_custom, |ui| {
                egui::Grid::new("rekey").num_columns(2).show(ui, |ui| {
                    ui.label(crate::lang::tr(
                        "After this many minutes (0: never by time)",
                    ));
                    ui.add(egui::DragValue::new(&mut self.settings.rekey_minutes).range(0..=1440));
                    ui.end_row();
                    ui.label(crate::lang::tr(
                        "After this much data, MB (0: OpenSSH decides)",
                    ));
                    ui.add(egui::DragValue::new(&mut self.settings.rekey_mb).range(0..=102_400));
                    ui.end_row();
                });
            });
        });
        if self.settings != before {
            self.save_settings();
        }
    }

    pub(super) fn page_host_keys(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Host keys"));
        let before = self.settings.clone();
        options_card(ui, "Host key algorithms", |ui| {
            algo_editor(
                ui,
                "hostkey list",
                &mut self.settings.hostkeys,
                &crate::ssh::host_key_names(),
                "Use my own order (all sessions)",
                "Which kinds of server keys are preferred when the server offers several. \
                 A session's own SSH options win over this list.",
            );
        });
        if self.settings != before {
            self.save_settings();
        }
    }

    pub(super) fn page_tags(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Tags"));
        let before = self.settings.clone();
        let cfg = &mut self.settings.tag_cfg;
        options_card(ui, "Configure tags", |ui| {
            let mut delete = None;
            egui::Grid::new("tag table")
                .num_columns(8)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    for h in [
                        "Tag",
                        "Name",
                        "Font Size",
                        "Border Color",
                        "Background",
                        "Opacity",
                        "Tab Tag",
                        "",
                    ] {
                        helper(ui, crate::lang::tr(h));
                    }
                    ui.end_row();
                    for (n, d) in cfg.defs.iter_mut().enumerate() {
                        let c = crate::config::def_color(d);
                        let o = d.opacity.clamp(10, 100) as f32 / 100.0;
                        let fill = crate::config::parse_hex(&d.bg);
                        let col = c.gamma_multiply(o);
                        egui::Frame::new()
                            .stroke(egui::Stroke::new(1.0, col))
                            .fill(fill.map_or(egui::Color32::TRANSPARENT, |f| f.gamma_multiply(o)))
                            .corner_radius(4.0)
                            .inner_margin(egui::Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(&d.name).size(11.0).strong().color(col),
                                );
                            });
                        if ui
                            .add(egui::TextEdit::singleline(&mut d.name).desired_width(80.0))
                            .changed()
                        {
                            d.name = d.name.to_uppercase();
                        }
                        ui.add(
                            egui::DragValue::new(&mut d.font_size)
                                .range(7..=24)
                                .suffix(" pt"),
                        );
                        hex_button(ui, &mut d.color);
                        ui.horizontal(|ui| {
                            let clear = d.bg.is_empty();
                            if clear {
                                if ui.button(crate::lang::tr("transparent")).clicked() {
                                    d.bg = d.color.clone();
                                }
                            } else {
                                hex_button(ui, &mut d.bg);
                                if ui.small_button("×").clicked() {
                                    d.bg.clear();
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let mut v = d.opacity as u32;
                            slider(ui, egui::Slider::new(&mut v, 10..=100).show_value(false));
                            ui.label(format!("{v}%"));
                            d.opacity = v as u8;
                        });
                        switch(ui, &mut d.on_tab, "");
                        if ui
                            .small_button("×")
                            .on_hover_text(crate::lang::tr("Delete"))
                            .clicked()
                        {
                            delete = Some(n);
                        }
                        ui.end_row();
                    }
                });
            if let Some(n) = delete {
                cfg.defs.remove(n);
            }
            if ui
                .button(format!("+ {}", crate::lang::tr("Add New Tag")))
                .clicked()
            {
                cfg.defs.push(TagDef {
                    name: "NEW".into(),
                    ..TagDef::default()
                });
            }
        });
        options_card(ui, "Alert tags", |ui| {
            helper(
                ui,
                crate::lang::tr(
                    "A tag with a banner or border marks its hosts as production: the warning bar \
                 and frame are shown in the terminal.",
                ),
            );
            egui::Grid::new("tag alerts")
                .num_columns(4)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    for h in ["Tag", "Warning banner", "Alert border", "Banner text"] {
                        helper(ui, crate::lang::tr(h));
                    }
                    ui.end_row();
                    for d in cfg.defs.iter_mut() {
                        ui.label(&d.name);
                        switch(ui, &mut d.banner, "");
                        switch(ui, &mut d.border, "");
                        ui.add(
                            egui::TextEdit::singleline(&mut d.banner_text)
                                .hint_text(crate::lang::tr("general text"))
                                .desired_width(240.0),
                        );
                        ui.end_row();
                    }
                });
        });
        options_card(ui, "Automatic tags", |ui| {
            helper(
                ui,
                crate::lang::tr(
                    "A host whose name or address matches the pattern gets the tag by itself (* and ? work).",
                ),
            );
            let mut delete = None;
            egui::Grid::new("tag rules")
                .num_columns(3)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    for (n, r) in cfg.rules.iter_mut().enumerate() {
                        ui.add(
                            egui::TextEdit::singleline(&mut r.pattern)
                                .hint_text("*prod*")
                                .desired_width(180.0),
                        );
                        if ui
                            .add(egui::TextEdit::singleline(&mut r.tag).desired_width(90.0))
                            .changed()
                        {
                            r.tag = r.tag.to_uppercase();
                        }
                        if ui.button(crate::lang::tr("Delete")).clicked() {
                            delete = Some(n);
                        }
                        ui.end_row();
                    }
                });
            if let Some(n) = delete {
                cfg.rules.remove(n);
            }
            if ui.button(crate::lang::tr("Add rule")).clicked() {
                cfg.rules.push(TagRule {
                    pattern: "*prod*".into(),
                    tag: "PROD".into(),
                });
            }
        });
        options_card(ui, "Production hosts", |ui| {
            switch(
                ui,
                &mut cfg.border_on_alert,
                crate::lang::tr("Change the terminal border color for hosts with an alert tag"),
            );
            switch(
                ui,
                &mut cfg.confirm_typing,
                crate::lang::tr("Ask for confirmation before typing (one click on Unlock)"),
            );
            switch(
                ui,
                &mut cfg.alert_paste,
                crate::lang::tr("Ask before every paste"),
            );
        });
        options_card(ui, "Warning banner", |ui| {
            switch(
                ui,
                &mut cfg.banner_on,
                crate::lang::tr("Show the warning bar above the terminal"),
            );
            ui.add_enabled_ui(cfg.banner_on, |ui| {
                row(ui, &crate::lang::tr("General text"), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut cfg.banner_text).desired_width(280.0));
                });
                switch(
                    ui,
                    &mut cfg.banner_show_host,
                    crate::lang::tr("Show user@host and the tab name on the bar"),
                );
            });
        });
        options_card(ui, "Tags on tabs and in the list", |ui| {
            switch(
                ui,
                &mut cfg.badge_in_tree,
                crate::lang::tr("Show tag badge in Session tree list"),
            );
            switch(
                ui,
                &mut cfg.tab_show,
                crate::lang::tr("Show tag on tab (Tab Tag)"),
            );
            ui.add_enabled_ui(cfg.tab_show, |ui| {
                ui.indent("tab tag look", |ui| {
                    row(ui, &crate::lang::tr("Tab Tag Font Size:"), |ui| {
                        ui.add(
                            egui::DragValue::new(&mut cfg.tab_font_size)
                                .range(6..=20)
                                .suffix(" pt"),
                        );
                        ui.add_space(12.0);
                        ui.label(crate::lang::tr("Opacity:"));
                        let mut v = cfg.tab_opacity as u32;
                        slider(ui, egui::Slider::new(&mut v, 10..=100).show_value(false));
                        ui.label(format!("{v}%"));
                        cfg.tab_opacity = v as u8;
                    });
                    ui.horizontal(|ui| {
                        switch(ui, &mut cfg.tab_border, crate::lang::tr("Border"));
                        ui.label(crate::lang::tr("Border Color:"));
                        optional_color(ui, &mut cfg.tab_border_color, "tag color");
                        ui.add_space(12.0);
                        ui.label(crate::lang::tr("Background:"));
                        optional_color(ui, &mut cfg.tab_bg, "transparent");
                    });
                });
            });
        });
        if self.settings != before {
            self.save_settings();
        }
    }

    pub(super) fn page_sessions_panel(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Sessions panel"));
        let before = self.settings.clone();
        let tr = crate::lang::tr;
        let icon_dir = crate::icons::dir_of(&self.path);
        options_card(ui, "View", |ui| {
            let look = &mut self.settings.sessions_look;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                for (n, name) in crate::sessions::VIEWS.into_iter().enumerate() {
                    view_tile(ui, &mut look.view, n as u8, &tr(name));
                }
            });
            ui.add_space(6.0);
            ui.label(tr("Style"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                for (n, name) in crate::sessions::STYLES.into_iter().enumerate() {
                    style_tile(ui, &mut look.style, n as u8, &tr(name));
                }
            });
            helper(
                ui,
                tr("Also in the right-click menu of the empty space of the panel."),
            );
            switch(
                ui,
                &mut look.show_top,
                tr("Title, search and buttons at the top"),
            );
            ui.add_enabled_ui(look.show_top, |ui| {
                switch(
                    ui,
                    &mut look.show_total,
                    tr("Number of hosts next to the title"),
                );
                switch(ui, &mut look.show_search, tr("Search bar"));
                switch(
                    ui,
                    &mut look.show_quick,
                    tr("+ Session and + Group buttons"),
                );
            });
        });
        options_card(ui, "Layout", |ui| {
            let look = &mut self.settings.sessions_look;
            row(ui, &tr("Panel position"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut self.settings.manager_right, false, tr("Left"));
                    seg(ui, &mut self.settings.manager_right, true, tr("Right"));
                });
            });
            row(ui, &tr("When the program starts"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut look.start_folded, false, tr("Expanded"));
                    seg(ui, &mut look.start_folded, true, tr("Collapsed"));
                });
            });
            row(ui, &tr("Panel width"), |ui| {
                let r = ui.add(
                    egui::DragValue::new(&mut look.width)
                        .range(200.0..=450.0)
                        .suffix(" px"),
                );
                let r = r.union(slider(
                    ui,
                    egui::Slider::new(&mut look.width, 200.0..=450.0).show_value(false),
                ));
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    look.width_rev += 1;
                }
            });
            row(ui, &tr("Size of buttons and bottom icons"), |ui| {
                seg_group(ui, |ui| {
                    for (n, name) in ["Small", "Medium", "Large"].into_iter().enumerate() {
                        seg(ui, &mut look.controls_size, n as u8, tr(name));
                    }
                });
            });
            row(ui, &tr("Row density"), |ui| {
                seg_group(ui, |ui| {
                    for (n, name) in ["Compact", "Normal", "Comfortable"].into_iter().enumerate() {
                        seg(ui, &mut look.density, n as u8, tr(name));
                    }
                });
            });
        });
        options_card(ui, "Rows", |ui| {
            let look = &mut self.settings.sessions_look;
            switch(
                ui,
                &mut self.settings.host_status,
                tr("Connection dot of each host"),
            );
            ui.add_enabled_ui(self.settings.host_status, |ui| {
                switch(ui, &mut look.dot_right, tr("Dot at the right edge"));
            });
            switch(
                ui,
                &mut look.show_os_icon,
                tr("Protocol / system icon in front of the name"),
            );
            switch(ui, &mut look.show_address, tr("Host at the right of a row"));
            row(ui, &tr("Host shown as"), |ui| {
                seg_group(ui, |ui| {
                    for (n, name) in ["host", "user@host", "user@host:port"]
                        .into_iter()
                        .enumerate()
                    {
                        seg(ui, &mut look.ip_format, n as u8, name);
                    }
                });
            });
            ui.add_enabled_ui(look.show_address, |ui| {
                switch(
                    ui,
                    &mut look.show_cipher,
                    tr("Cipher of a connected host next to it"),
                );
            });
            // The other styles have rows of one height.
            let classic = look.style == crate::sessions::CLASSIC;
            ui.add_enabled_ui(classic, |ui| {
                row(ui, &tr("Long names"), |ui| {
                    seg_group(ui, |ui| {
                        seg(ui, &mut look.wrap_names, false, tr("Cut with …"));
                        seg(ui, &mut look.wrap_names, true, tr("Wrap to more lines"));
                    });
                });
            });
            row(ui, &tr("Font size"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut self.settings.list_font_size, 9.0..=22.0),
                );
            });
            row(ui, &tr("Host font size"), |ui| {
                slider(ui, egui::Slider::new(&mut look.host_font, 9.0..=14.0));
            });
            switch(
                ui,
                &mut look.hover_buttons,
                tr("Connect / SFTP / Properties buttons on hover"),
            );
            switch(
                ui,
                &mut look.color_stripe,
                tr("Colour stripe of a host's own colour"),
            );
        });
        options_card(ui, "Tags", |ui| {
            let look = &mut self.settings.sessions_look;
            switch(
                ui,
                &mut look.tag_row,
                tr("Row of tag filters above the list"),
            );
            switch(
                ui,
                &mut self.settings.tag_cfg.badge_in_tree,
                tr("Show tags in rows"),
            );
            ui.add_enabled_ui(self.settings.tag_cfg.badge_in_tree, |ui| {
                switch(ui, &mut look.tag_after, tr("Tags after the name"));
            });
            switch(
                ui,
                &mut look.prod_highlight,
                tr("Red glow and frame on PROD hosts"),
            );
            helper(ui, tr("Colour of each tag: Options > Window > Tags."));
        });
        options_card(ui, "Row look", |ui| {
            let look = &mut self.settings.sessions_look;
            switch(
                ui,
                &mut look.tags_right,
                tr("Tags at the right edge, in one column"),
            );
            row(ui, &tr("Padding"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.row_pad, 0.0..=12.0).suffix(" px"),
                );
            });
            row(ui, &tr("Margin"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.row_margin, 0.0..=16.0).suffix(" px"),
                );
            });
            row(ui, &tr("Space between rows"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.row_gap, 0.0..=10.0).suffix(" px"),
                );
            });
            row(ui, &tr("Corner radius"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.row_radius, 0.0..=16.0).suffix(" px"),
                );
            });
            row(ui, &tr("Icon size"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.icon_delta, -4.0..=10.0).suffix(" px"),
                );
            });
            ui.horizontal(|ui| {
                switch(ui, &mut look.row_bg_on, tr("Row background"));
                let [r, g, b, a] = look.row_bg;
                let mut c = egui::Color32::from_rgba_unmultiplied(r, g, b, a);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    look.row_bg = c.to_srgba_unmultiplied();
                }
            });
            ui.horizontal(|ui| {
                switch(ui, &mut look.prod_color_on, tr("Own colour for PROD rows"));
                let mut c = egui::Color32::from_rgb(
                    look.prod_color[0],
                    look.prod_color[1],
                    look.prod_color[2],
                );
                if ui.color_edit_button_srgba(&mut c).changed() {
                    look.prod_color = [c.r(), c.g(), c.b()];
                    look.prod_color_on = true;
                }
            });
        });
        options_card(ui, "Group headers", |ui| {
            let look = &mut self.settings.sessions_look;
            // The other styles of the panel bring their own headers.
            let classic = look.style == crate::sessions::CLASSIC;
            ui.add_enabled_ui(classic, |ui| {
                row(ui, &tr("Style"), |ui| {
                    seg_group(ui, |ui| {
                        for (n, name) in ["Cards", "Flat", "Compact"].into_iter().enumerate() {
                            seg(ui, &mut look.group_style, n as u8, tr(name));
                        }
                    });
                });
                switch(
                    ui,
                    &mut look.group_bg,
                    tr("Background behind group headers"),
                );
            });
            row(ui, &tr("Corner radius"), |ui| {
                slider(
                    ui,
                    egui::Slider::new(&mut look.group_radius, 0.0..=16.0).suffix(" px"),
                );
            });
            row(ui, &tr("Colour strength"), |ui| {
                slider(ui, egui::Slider::new(&mut look.group_tint, 0.0..=0.6));
            });
            let open_id = ui.make_persistent_id("new group icon picker");
            let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
            row(ui, &tr("Icon of a new group"), |ui| {
                if look.new_group_icon.is_empty() {
                    ui.weak(tr("Automatic (by name)"));
                } else {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    let icon = crate::icons::Look::parse(&look.new_group_icon);
                    crate::kindicon::paint_look(ui, rect, &icon, &icon_dir);
                }
                if crate::ui::secondary(ui, tr("Choose…")).clicked() {
                    open = !open;
                }
                if !look.new_group_icon.is_empty()
                    && crate::ui::secondary(ui, tr("Automatic")).clicked()
                {
                    look.new_group_icon.clear();
                }
            });
            if open {
                let mut icon = crate::icons::Look::parse(&look.new_group_icon);
                if crate::iconpick::show(ui, "new group icon", &mut icon, &icon_dir) {
                    look.new_group_icon = icon.to_text();
                }
            }
            ui.data_mut(|d| d.insert_temp(open_id, open));
            helper(ui, tr("Right-click a group: Group look settings…"));
        });
        options_card(ui, "Groups", |ui| {
            let look = &mut self.settings.sessions_look;
            switch(
                ui,
                &mut look.guide_lines,
                tr("Vertical guide lines inside groups"),
            );
            switch(
                ui,
                &mut look.show_counts,
                tr("Number of hosts in a group header"),
            );
            switch(ui, &mut look.group_icons, tr("Group icons"));
            row(ui, &tr("Icon set"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut look.icon_set, 0, tr("Default"));
                    seg(ui, &mut look.icon_set, 1, tr("Tabler (recommended)"));
                });
            });
            switch(
                ui,
                &mut look.auto_collapse,
                tr("Opening a group closes the others"),
            );
            switch(
                ui,
                &mut look.remember_open,
                tr("Remember which groups are open"),
            );
            switch(
                ui,
                &mut look.show_favorites,
                tr("Favorites list above the groups"),
            );
            switch(ui, &mut look.show_history, tr("History group"));
            ui.add_enabled_ui(look.show_history, |ui| {
                row(ui, &tr("Most hosts shown in History"), |ui| {
                    slider(ui, egui::Slider::new(&mut look.history_max, 3..=100));
                });
            });
        });
        options_card(ui, "Order and clicks", |ui| {
            let look = &mut self.settings.sessions_look;
            row(ui, &tr("Sort groups"), |ui| {
                seg_group(ui, |ui| {
                    for (n, name) in ["As created", "A-Z", "Number of hosts"]
                        .into_iter()
                        .enumerate()
                    {
                        seg(ui, &mut look.group_sort, n as u8, tr(name));
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Sort hosts"));
                for (n, name) in [
                    "Name A-Z",
                    "Name Z-A",
                    "Address",
                    "Last connected",
                    "PROD first",
                    "As saved",
                    "Group",
                    "Type",
                ]
                .into_iter()
                .enumerate()
                {
                    seg(ui, &mut look.sort, n as u8, tr(name));
                }
            });
            row(ui, &tr("Single click"), |ui| {
                seg_group(ui, |ui| {
                    seg(ui, &mut look.single_click, 0, tr("Only select"));
                    seg(ui, &mut look.single_click, 1, tr("Open in the active tab"));
                });
            });
            ui.add_enabled_ui(look.single_click == 0, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Double click"));
                    for (n, name) in [
                        "Open in a new tab",
                        "Open SFTP",
                        "Properties",
                        "Open in the active tab",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        seg(ui, &mut look.dblclick, n as u8, tr(name));
                    }
                });
            });
            switch(
                ui,
                &mut look.confirm_prod,
                tr("Ask before connecting to a PROD host"),
            );
            switch(
                ui,
                &mut look.drag_drop,
                tr("Move hosts between groups by dragging"),
            );
        });
        let mut reset = false;
        let mut export = false;
        let mut import = false;
        options_card(ui, "Data", |ui| {
            helper(ui, tr("Changes are saved at once."));
            ui.horizontal(|ui| {
                reset = ui.button(tr("Reset this page to defaults")).clicked();
                export = ui.button(tr("Export sessions (JSON)…")).clicked();
                import = ui.button(tr("Import sessions (JSON)…")).clicked();
            });
        });
        if reset {
            let d = crate::settings::Settings::default();
            self.settings.sessions_look = d.sessions_look;
            self.settings.list_font_size = d.list_font_size;
            self.settings.host_status = d.host_status;
            self.settings.tag_cfg.badge_in_tree = d.tag_cfg.badge_in_tree;
            self.settings.closed_groups.clear();
            self.settings.sessions_look.width_rev = before.sessions_look.width_rev + 1;
        }
        if export {
            self.export_sessions_json();
        }
        if import {
            self.import_sessions_json();
        }
        if self.settings != before {
            self.save_settings();
        }
    }

    fn export_sessions_json(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(crate::lang::tr("Export sessions"))
            .set_file_name("xtemir-sessions.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let bundle = SessionBundle {
            folders: self.store.all_folders(),
            sessions: self.store.sessions.clone(),
            icons: self.store.icons.clone(),
            group_styles: self.store.group_styles.clone(),
        };
        let result = serde_json::to_string_pretty(&bundle)
            .map_err(anyhow::Error::from)
            .and_then(|text| std::fs::write(&path, text).map_err(anyhow::Error::from));
        self.dialog = Some(crate::dialogs::Dialog::Message(match result {
            Ok(()) => format!("Exported {} sessions.", bundle.sessions.len()),
            Err(e) => format!("Cannot export: {e:#}"),
        }));
    }

    fn import_sessions_json(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(crate::lang::tr("Import sessions"))
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let loaded = std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|t| serde_json::from_str::<SessionBundle>(&t).map_err(anyhow::Error::from));
        let message = match loaded {
            Err(e) => format!("Cannot import: {e:#}"),
            Ok(bundle) => {
                let mut added = 0;
                for s in bundle.sessions {
                    let known = self
                        .store
                        .sessions
                        .iter()
                        .any(|x| x.name == s.name && x.folder == s.folder);
                    if !known {
                        self.store.sessions.push(s);
                        added += 1;
                    }
                }
                for f in bundle.folders {
                    if !self.store.folders.contains(&f) {
                        self.store.folders.push(f);
                    }
                }
                for (k, v) in bundle.icons {
                    self.store.icons.entry(k).or_insert(v);
                }
                for (k, v) in bundle.group_styles {
                    self.store.group_styles.entry(k).or_insert(v);
                }
                self.save();
                format!("Imported {added} new sessions.")
            }
        };
        self.dialog = Some(crate::dialogs::Dialog::Message(message));
    }
}

/// One view of the Sessions panel as a small picture with its name.
fn view_tile(ui: &mut egui::Ui, current: &mut u8, value: u8, name: &str) {
    use egui::{Stroke, pos2, vec2};
    picture_tile(ui, current, value, name, |p, rect, acc, weak| {
        let bar = |x: f32, y: f32, w: f32, color: egui::Color32| {
            let min = rect.min + vec2(x, y);
            p.rect_filled(egui::Rect::from_min_size(min, vec2(w, 4.0)), 2.0, color);
        };
        let dot = |x: f32, y: f32| {
            p.circle_filled(rect.min + vec2(x, y + 2.0), 2.0, weak);
        };
        let soft = weak.gamma_multiply(0.5);
        match value {
            0 => {
                // Two groups with their hosts below.
                for (y, hosts) in [(12.0, 2), (48.0, 1)] {
                    bar(12.0, y, 56.0, acc);
                    for h in 0..hosts {
                        let y = y + 12.0 * (h as f32 + 1.0);
                        dot(26.0, y);
                        bar(33.0, y, 64.0, weak);
                    }
                }
            }
            1 => {
                for (n, w) in [60.0, 78.0, 52.0, 70.0, 62.0, 46.0].into_iter().enumerate() {
                    let y = 12.0 + n as f32 * 10.0;
                    dot(14.0, y);
                    bar(21.0, y, w, weak);
                }
            }
            _ => {
                for (x, w) in [(12.0, 40.0), (66.0, 32.0), (110.0, 24.0)] {
                    bar(x, 12.0, w, acc);
                }
                let y = rect.top() + 21.0;
                p.line_segment(
                    [pos2(rect.left() + 10.0, y), pos2(rect.right() - 10.0, y)],
                    Stroke::new(1.0, soft),
                );
                for n in 0..4 {
                    let y = 27.0 + n as f32 * 11.0;
                    bar(12.0, y, 44.0, weak);
                    bar(66.0, y, 36.0, soft);
                    bar(110.0, y, 24.0, soft);
                }
            }
        }
    });
}

/// The same for the looks of the panel (`sessions::STYLES`).
fn style_tile(ui: &mut egui::Ui, current: &mut u8, value: u8, name: &str) {
    use crate::sessions::{CARDS, CLASSIC, EXPLORER};
    use egui::{Rect, vec2};
    let palette = crate::theme::current();
    picture_tile(ui, current, value, name, |p, rect, acc, weak| {
        let soft = weak.gamma_multiply(0.5);
        let faint = weak.gamma_multiply(0.18);
        let block = |x: f32, y: f32, w: f32, h: f32, round: f32, color: egui::Color32| {
            let min = rect.min + vec2(x, y);
            p.rect_filled(Rect::from_min_size(min, vec2(w, h)), round, color);
        };
        match value {
            CLASSIC => {
                for (y, hosts) in [(10.0, 2), (48.0, 1)] {
                    block(12.0, y, 124.0, 10.0, 3.0, faint);
                    block(18.0, y + 3.0, 44.0, 4.0, 2.0, acc);
                    for h in 0..hosts {
                        let y = y + 14.0 + 11.0 * h as f32;
                        block(22.0, y, 4.0, 4.0, 2.0, weak);
                        block(30.0, y, 50.0, 4.0, 2.0, weak);
                        block(104.0, y, 28.0, 4.0, 2.0, soft);
                    }
                }
            }
            CARDS => {
                for n in 0..3 {
                    let y = 10.0 + 23.0 * n as f32;
                    block(12.0, y, 124.0, 19.0, 4.0, faint);
                    block(16.0, y + 4.0, 11.0, 11.0, 3.0, acc);
                    block(33.0, y + 4.0, 52.0, 4.0, 2.0, weak);
                    block(33.0, y + 11.0, 34.0, 4.0, 2.0, soft);
                }
            }
            EXPLORER => {
                for (y, hosts) in [(8.0, 2), (46.0, 2)] {
                    block(1.0, y, 146.0, 9.0, 0.0, faint);
                    block(12.0, y + 3.0, 36.0, 3.0, 1.5, weak);
                    for h in 0..hosts {
                        let y = y + 13.0 + 10.0 * h as f32;
                        block(16.0, y - 3.0, 1.0, 10.0, 0.0, soft);
                        block(23.0, y, 5.0, 4.0, 1.0, palette.ok);
                        block(32.0, y, 42.0, 4.0, 2.0, weak);
                        block(78.0, y, 28.0, 4.0, 2.0, soft);
                    }
                }
            }
            _ => {
                for (y, color) in [(10.0, palette.info), (45.0, palette.ok)] {
                    block(12.0, y, 124.0, 30.0, 3.0, faint);
                    block(12.0, y, 124.0, 10.0, 3.0, color.gamma_multiply(0.35));
                    block(12.0, y, 3.0, 30.0, 1.0, color);
                    block(20.0, y + 3.0, 40.0, 4.0, 2.0, weak);
                    for h in 0..2 {
                        let y = y + 14.0 + 8.0 * h as f32;
                        block(20.0, y, 44.0, 4.0, 2.0, weak);
                        block(76.0, y, 32.0, 4.0, 2.0, soft);
                    }
                }
            }
        }
    });
}

/// A card with a small picture (painter, card, accent, weak colour) and a name.
fn picture_tile(
    ui: &mut egui::Ui,
    current: &mut u8,
    value: u8,
    name: &str,
    draw: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32, egui::Color32),
) {
    use egui::{Align2, FontId, Stroke, StrokeKind, pos2, vec2};
    let on = *current == value;
    let (rect, r) = ui.allocate_exact_size(vec2(148.0, 104.0), egui::Sense::click());
    let v = ui.visuals();
    let acc = accent(ui);
    let weak = v.weak_text_color();
    let edge = if on || r.hovered() {
        acc
    } else {
        v.widgets.noninteractive.bg_stroke.color
    };
    let p = ui.painter();
    p.rect(
        rect,
        8.0,
        v.extreme_bg_color,
        Stroke::new(if on { 2.0 } else { 1.0 }, edge),
        StrokeKind::Inside,
    );
    draw(p, rect, acc, weak);
    p.text(
        pos2(rect.center().x, rect.bottom() - 14.0),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(12.5),
        if on { acc } else { v.text_color() },
    );
    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *current = value;
    }
}

/// Sessions as exported to and imported from a JSON file (no passwords).
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct SessionBundle {
    folders: Vec<String>,
    sessions: Vec<crate::config::Session>,
    icons: std::collections::BTreeMap<String, String>,
    group_styles: std::collections::BTreeMap<String, crate::config::TabStyle>,
}
