//! The toolbox of a remote desktop (RDP) tab: a small bar at the top centre of
//! the picture, and the "Connection & Performance" box that opens from its
//! latency button. Nord colours, 1 px borders, 16 px line icons.
//!
//! The module only draws and reports what the user chose (`BarEvent`); the
//! RDP session itself (the picture, the keys, the clipboard) belongs to the
//! caller. The profile (`RdpProfile`) is kept in the session, so the next
//! connection to the same host starts with it.



use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Order, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};

// Nord palette.
const BAR: Color32 = Color32::from_rgb(0x2e, 0x34, 0x40);
const HOVER: Color32 = Color32::from_rgb(0x3b, 0x42, 0x52);
const BORDER: Color32 = Color32::from_rgb(0x43, 0x4c, 0x5e);
const TEXT: Color32 = Color32::from_rgb(0xec, 0xef, 0xf4);
const TEXT2: Color32 = Color32::from_rgb(0xd8, 0xde, 0xe9);
const MUTED: Color32 = Color32::from_rgb(0x81, 0xa1, 0xc1);
const ACCENT: Color32 = Color32::from_rgb(0x88, 0xc0, 0xd0);
const RED: Color32 = Color32::from_rgb(0xbf, 0x61, 0x6a);
const YELLOW: Color32 = Color32::from_rgb(0xeb, 0xcb, 0x8b);
const GREEN: Color32 = Color32::from_rgb(0xa3, 0xbe, 0x8c);

const ICON: f32 = 16.0;
const STROKE: f32 = 1.6;
const BAR_H: f32 = 32.0;
const HANDLE_H: f32 = 5.0;
/// Where the bar sits (below the top edge of the picture) when it is shown.
const TOP_GAP: f32 = 8.0;
const TOAST_FOR: Duration = Duration::from_millis(2600);

/// Speed and quality profile of the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    /// Nothing decorative.
    #[default]
    Low,
    Medium,
    Quality,
    /// The switches below, chosen by hand.
    Custom,
}

impl Speed {
    pub const ALL: [Speed; 4] = [Speed::Low, Speed::Medium, Speed::Quality, Speed::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Speed::Low => "Low",
            Speed::Medium => "Medium",
            Speed::Quality => "Quality",
            Speed::Custom => "Custom",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Speed::Low => "No themes, no effects",
            Speed::Medium => "With themes",
            Speed::Quality => "Smooth fonts and composition",
            Speed::Custom => "Choose each switch yourself",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Speed::Low => "low",
            Speed::Medium => "medium",
            Speed::Quality => "quality",
            Speed::Custom => "custom",
        }
    }

    fn parse(text: &str) -> Speed {
        match text {
            "medium" => Speed::Medium,
            "quality" => Speed::Quality,
            "custom" => Speed::Custom,
            _ => Speed::Low,
        }
    }
}

impl Serialize for Speed {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Speed {
    /// Unknown words (from older versions) become `Low`.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Speed::parse(&String::deserialize(d)?))
    }
}

/// What is saved for a host: the profile, the switches of `Custom`, and what
/// is shared with the remote side. Shown in the session's Advanced page and
/// in the bar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RdpProfile {
    pub speed: Speed,
    // Used when `speed` is `Custom`: what is switched on.
    pub wallpaper: bool,
    pub animations: bool,
    /// Shadows and other cursor and window effects.
    pub shadows: bool,
    /// Font smoothing and desktop composition.
    pub smoothing: bool,
    /// 32-bit colour (otherwise 16: the server then cannot use RemoteFX, which is much slower).
    pub depth32: bool,
    /// Copy and paste of text and files.
    pub clipboard: bool,
    /// Share a local folder with the remote side (file transfer).
    pub drive: bool,
    /// The folder; empty is the Downloads folder.
    pub drive_path: String,
    /// Redirect the local printers (Windows).
    pub printer: bool,
}

impl Default for RdpProfile {
    fn default() -> Self {
        Self {
            speed: Speed::Low,
            wallpaper: false,
            animations: false,
            shadows: false,
            smoothing: false,
            depth32: true,
            clipboard: true,
            drive: false,
            drive_path: String::new(),
            printer: false,
        }
    }
}

/// What the plugin is told: the speed byte (0 low, 1 medium, 2 quality,
/// 3 custom) and the switches that are on: 1 wallpaper, 2 animations,
/// 4 shadows and cursor effects, 8 font smoothing and composition,
/// 16 32-bit colour, 32 themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub speed: u8,
    pub bits: u8,
}

impl RdpProfile {
    pub fn spec(&self) -> Spec {
        match self.speed {
            Speed::Low => Spec { speed: 0, bits: 16 },
            Speed::Medium => Spec { speed: 1, bits: 16 | 32 },
            Speed::Quality => Spec { speed: 2, bits: 8 | 16 | 32 },
            Speed::Custom => Spec {
                speed: 3,
                bits: u8::from(self.wallpaper)
                    | u8::from(self.animations) << 1
                    | u8::from(self.shadows) << 2
                    | u8::from(self.smoothing) << 3
                    | u8::from(self.depth32) << 4
                    | 32,
            },
        }
    }

    /// The folder to share, if file transfer is on.
    pub fn shared_folder(&self) -> Option<String> {
        if !self.drive {
            return None;
        }
        let path = self.drive_path.trim();
        if !path.is_empty() {
            return Some(path.to_string());
        }
        directories::UserDirs::new()
            .and_then(|d| d.download_dir().map(|p| p.display().to_string()))
    }
}

/// The environment of a host, from its tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Env {
    Prod,
    Test,
    Dev,
}

impl Env {
    pub const ALL: [Env; 3] = [Env::Prod, Env::Test, Env::Dev];

    /// `PROD`, `TEST` or `DEV` (also `PRODUCTION`) among the tags.
    pub fn from_tags(tags: &[String]) -> Option<Env> {
        Self::ALL.into_iter().find(|e| {
            tags.iter().any(|t| {
                let t = t.trim().to_uppercase();
                t == e.label() || (*e == Env::Prod && t == "PRODUCTION")
            })
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Env::Prod => "PROD",
            Env::Test => "TEST",
            Env::Dev => "DEV",
        }
    }

    fn fill(self) -> Color32 {
        match self {
            Env::Prod => RED,
            Env::Test => YELLOW,
            Env::Dev => GREEN,
        }
    }

    fn ink(self) -> Color32 {
        match self {
            Env::Prod => TEXT,
            _ => BAR,
        }
    }

    fn info(self) -> &'static str {
        match self {
            Env::Prod => "Live system. Be careful.",
            Env::Test => "Testing and staging.",
            Env::Dev => "Development, safe to break.",
        }
    }
}

/// How the remote picture is fitted to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Fit,
    Percent100,
    Percent125,
    Percent150,
    FullScreen,
}

impl Scale {
    const ALL: [Scale; 5] = [
        Scale::Fit,
        Scale::Percent100,
        Scale::Percent125,
        Scale::Percent150,
        Scale::FullScreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scale::Fit => "Fit to Window",
            Scale::Percent100 => "100%",
            Scale::Percent125 => "125%",
            Scale::Percent150 => "150%",
            Scale::FullScreen => "Full Screen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialKey {
    CtrlAltDel,
    WinL,
    AltTab,
}

impl SpecialKey {
    const ALL: [SpecialKey; 3] = [SpecialKey::CtrlAltDel, SpecialKey::WinL, SpecialKey::AltTab];

    pub fn label(self) -> &'static str {
        match self {
            SpecialKey::CtrlAltDel => "Ctrl+Alt+Del",
            SpecialKey::WinL => "Win+L",
            SpecialKey::AltTab => "Alt+Tab",
        }
    }
}

/// What the user asked for; the caller acts on it.
#[derive(Clone, Debug, PartialEq)]
pub enum BarEvent {
    Scale(Scale),
    Keys(SpecialKey),
    Screenshot,
    Disconnect,
    /// "Apply": connect again with this profile.
    Apply(RdpProfile),
    /// "Save to Host Settings": keep the profile in the session.
    SaveProfile(RdpProfile),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    None,
    Env,
    Scale,
    Keys,
    Conn,
    Files,
}

/// The state of the bar of one RDP tab.
pub struct RdpBar {
    id: Id,
    host: String,
    env: Option<Env>,
    /// What the boxes edit.
    pub profile: RdpProfile,
    /// What the running connection uses.
    applied: RdpProfile,
    pub pinned: bool,
    pub scale: Scale,
    open: Open,
    toast: Option<(String, Instant)>,
    /// Where the bar and the box are, so that clicks there stay out of the
    /// remote picture.
    covered: Vec<Rect>,
}

impl RdpBar {
    /// `host` is shown as is, for example `win-srv-01 (10.10.4.7)`;
    /// `profile` is the one saved for the host (the connection started with it).
    pub fn new(id: Id, host: impl Into<String>, env: Option<Env>, profile: RdpProfile) -> Self {
        Self {
            id,
            host: host.into(),
            env,
            applied: profile.clone(),
            profile,
            pinned: true,
            scale: Scale::Fit,
            open: Open::None,
            toast: None,
            covered: Vec::new(),
        }
    }

    /// The rectangles of the bar and its open boxes.
    pub fn clone_covers(&self) -> Vec<Rect> {
        self.covered.clone()
    }

    /// A short message under the bar.
    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    fn short_host(&self) -> &str {
        self.host.split(" (").next().unwrap_or(&self.host)
    }

    /// Draws the bar over `view` (the rectangle of the remote picture).
    pub fn show(&mut self, ctx: &egui::Context, view: Rect) -> Vec<BarEvent> {
        let mut events = Vec::new();
        self.covered.clear();

        // Esc closes the open box first; only then it may reach the picture.
        if self.open != Open::None
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.open = Open::None;
        }

        // The width the bar had last frame (it sizes itself to its buttons).
        let width = ctx
            .data(|d| d.get_temp::<f32>(self.id.with("width")))
            .unwrap_or(420.0);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let shown_x = view.center().x - width / 2.0;
        let near = pointer.is_some_and(|p| {
            Rect::from_min_max(
                pos2(shown_x - 12.0, view.top()),
                pos2(shown_x + width + 12.0, view.top() + TOP_GAP + BAR_H + 6.0),
            )
            .contains(p)
        });
        // Unpinned, the bar goes up to the edge and leaves a handle.
        let up = !self.pinned && !near && self.open == Open::None;
        let t = ctx.animate_value_with_time(self.id.with("slide"), if up { 0.0 } else { 1.0 }, 0.16);
        let hidden_y = view.top() - BAR_H + HANDLE_H;
        let shown_y = view.top() + TOP_GAP;
        let y = hidden_y + (shown_y - hidden_y) * t;

        let area = egui::Area::new(self.id.with("bar"))
            .order(Order::Foreground)
            .fixed_pos(pos2(shown_x, y))
            .sense(Sense::click_and_drag())
            .show(ctx, |ui| {
                // Never draw outside the picture: unpinned, the bar slides up
                // and must not cover the tab strip above it.
                ui.set_clip_rect(ui.clip_rect().intersect(view));
                let framed = egui::Frame::new()
                    .fill(BAR)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                            self.contents(ui, &mut events);
                        });
                    });
                let rect = framed.response.rect;
                if t < 0.98 {
                    // The grab handle that stays at the edge.
                    let h = Rect::from_center_size(
                        pos2(rect.center().x, rect.bottom() - HANDLE_H / 2.0),
                        vec2(36.0, 3.0),
                    );
                    ui.painter().rect_filled(h, CornerRadius::same(2), MUTED);
                }
                rect
            });
        let bar_rect = area.inner;
        ctx.data_mut(|d| d.insert_temp(self.id.with("width"), bar_rect.width()));
        self.covered.push(bar_rect.expand(1.0));

        let anchor = self.anchor(ctx);
        if t > 0.9 {
            self.boxes(ctx, bar_rect, anchor, &mut events);
        } else if self.open != Open::None {
            self.open = Open::None;
        }
        self.show_toast(ctx, bar_rect);
        events
    }

    /// Where each button is, kept by the last frame (for the boxes).
    fn anchor(&self, ctx: &egui::Context) -> Anchors {
        ctx.data(|d| d.get_temp::<Anchors>(self.id.with("anchors")))
            .unwrap_or_default()
    }

    fn contents(&mut self, ui: &mut egui::Ui, events: &mut Vec<BarEvent>) {
        let mut anchors = Anchors::default();

        // 1. Pin.
        let pin = icon_button(ui, Icon::Pin, self.pinned, if self.pinned { "Unpin (auto-hide)" } else { "Pin the bar" });
        if pin.clicked() {
            self.pinned = !self.pinned;
        }
        separator(ui);

        // 2. Environment badge and host.
        let label = if let Some(env) = self.env {
            let r = badge_button(ui, env, &self.host);
            if r.clicked() {
                self.toggle(Open::Env);
            }
            anchors.env = r.rect;
            r
        } else {
            let r = ui.add(egui::Label::new(egui::RichText::new(&self.host).size(12.5).color(TEXT)).sense(Sense::hover()));
            anchors.env = r.rect;
            r
        };
        label.on_hover_text(crate::lang::tr("Environment of this host"));
        separator(ui);

        // 3. Connection profile.
        let r = profile_button(ui, self.applied.speed, self.open == Open::Conn);
        if r.clicked() {
            self.toggle(Open::Conn);
        }
        anchors.conn = r.rect;
        r.on_hover_text(crate::lang::tr("Connection settings"));
        separator(ui);

        // 4. Quick actions.
        let r = icon_button(ui, Icon::Display, self.open == Open::Scale, "Display / Scaling");
        if r.clicked() {
            self.toggle(Open::Scale);
        }
        anchors.scale = r.rect;

        // Copy and paste: shows whether the connection has it; the switch
        // is in the connection box (it needs a new connection).
        let tip = if self.applied.clipboard {
            "Clipboard: on (change in Connection settings)"
        } else {
            "Clipboard: off (change in Connection settings)"
        };
        if icon_button(ui, Icon::Clipboard, self.applied.clipboard, tip).clicked() {
            self.toggle(Open::Conn);
        }

        // File transfer: share a folder with the remote side.
        let tip = if self.applied.drive { "File transfer: on" } else { "File transfer" };
        let r = icon_button(ui, Icon::Folder, self.open == Open::Files || self.applied.drive, tip);
        if r.clicked() {
            self.toggle(Open::Files);
        }
        anchors.files = r.rect;

        let r = icon_button(ui, Icon::Keys, self.open == Open::Keys, "Special keys");
        if r.clicked() {
            self.toggle(Open::Keys);
        }
        anchors.keys = r.rect;

        separator(ui);
        if icon_button(ui, Icon::Camera, false, "Screenshot").clicked() {
            events.push(BarEvent::Screenshot);
        }
        if danger_button(ui, Icon::Power, "Disconnect").clicked() {
            events.push(BarEvent::Disconnect);
        }
        ui.ctx().data_mut(|d| d.insert_temp(self.id.with("anchors"), anchors));
    }

    fn toggle(&mut self, what: Open) {
        self.open = if self.open == what { Open::None } else { what };
    }

    fn boxes(&mut self, ctx: &egui::Context, bar: Rect, anchor: Anchors, events: &mut Vec<BarEvent>) {
        match self.open {
            Open::None => {}
            Open::Env => {
                let at = pos2(anchor.env.left(), bar.bottom() + 6.0);
                let env = self.env;
                let rect = popup(ctx, self.id.with("env"), at, 250.0, |ui| {
                    ui.label(egui::RichText::new(crate::lang::tr("Environment tags")).size(11.5).color(MUTED));
                    ui.add_space(4.0);
                    for e in Env::ALL {
                        ui.horizontal(|ui| {
                            badge(ui, e);
                            let mut text = egui::RichText::new(crate::lang::tr(e.info())).size(12.0).color(TEXT2);
                            if env == Some(e) {
                                text = text.strong().color(TEXT);
                            }
                            ui.label(text);
                        });
                        ui.add_space(2.0);
                    }
                });
                self.covered.push(rect);
            }
            Open::Scale => {
                let at = pos2(anchor.scale.left(), bar.bottom() + 6.0);
                let mut pick = None;
                let rect = popup(ctx, self.id.with("scale"), at, 170.0, |ui| {
                    for s in Scale::ALL {
                        if menu_row(ui, s.label(), self.scale == s).clicked() {
                            pick = Some(s);
                        }
                    }
                });
                self.covered.push(rect);
                if let Some(s) = pick {
                    self.scale = s;
                    self.open = Open::None;
                    events.push(BarEvent::Scale(s));
                }
            }
            Open::Keys => {
                let at = pos2(anchor.keys.left(), bar.bottom() + 6.0);
                let mut pick = None;
                let rect = popup(ctx, self.id.with("keys"), at, 170.0, |ui| {
                    for k in SpecialKey::ALL {
                        if menu_row(ui, k.label(), false).clicked() {
                            pick = Some(k);
                        }
                    }
                });
                self.covered.push(rect);
                if let Some(k) = pick {
                    self.open = Open::None;
                    events.push(BarEvent::Keys(k));
                }
            }
            Open::Files => {
                let at = pos2(anchor.files.left() - 20.0, bar.bottom() + 6.0);
                let rect = self.files_box(ctx, at, events);
                self.covered.push(rect);
            }
            Open::Conn => {
                let at = pos2(anchor.conn.left() - 20.0, bar.bottom() + 6.0);
                let rect = self.conn_box(ctx, at, events);
                self.covered.push(rect);
            }
        }
    }

    fn conn_box(&mut self, ctx: &egui::Context, at: Pos2, events: &mut Vec<BarEvent>) -> Rect {
        let mut save = false;
        let mut apply = false;
        let host = self.short_host().to_string();
        let dirty = self.profile != self.applied;
        let profile = &mut self.profile;
        let rect = popup(ctx, self.id.with("conn"), at, 330.0, |ui| {
            ui.label(egui::RichText::new(crate::lang::tr("Connection settings")).size(13.0).strong().color(TEXT));
            section(ui, "Speed & quality");
            for s in Speed::ALL {
                if radio_row(ui, s.label(), profile.speed == s).clicked() {
                    profile.speed = s;
                }
            }
            ui.label(egui::RichText::new(crate::lang::tr(profile.speed.hint())).size(11.0).color(MUTED));

            let custom = profile.speed == Speed::Custom;
            if custom {
                section(ui, "Custom");
                switch_row(ui, "Desktop wallpaper", &mut profile.wallpaper);
                switch_row(ui, "Menu & window animations", &mut profile.animations);
                switch_row(ui, "Shadows & cursor effects", &mut profile.shadows);
                switch_row(ui, "Font smoothing & composition", &mut profile.smoothing);
                switch_row(ui, "32-bit colour", &mut profile.depth32);
            }

            section(ui, "Sharing");
            switch_row(ui, "Clipboard (text and files)", &mut profile.clipboard);
            switch_row(ui, "File transfer (share a folder)", &mut profile.drive);
            if profile.drive {
                ui.add(
                    egui::TextEdit::singleline(&mut profile.drive_path)
                        .hint_text(crate::lang::tr("Folder (empty: Downloads)"))
                        .desired_width(f32::INFINITY),
                );
            }
            switch_row(ui, "Printers (redirect local printers)", &mut profile.printer);

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 6.0) / 2.0;
                let apply_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Apply")).size(12.5).color(if dirty { BAR } else { MUTED }).strong(),
                )
                .fill(if dirty { ACCENT } else { HOVER })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 28.0));
                if ui.add_enabled(dirty, apply_btn).on_hover_text(crate::lang::tr("Connects again with these settings")).clicked() {
                    apply = true;
                }
                let save_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Save to Host Settings")).size(12.5).color(TEXT).strong(),
                )
                .fill(HOVER)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 28.0));
                if ui.add(save_btn).clicked() {
                    save = true;
                }
            });
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} {host}",
                    crate::lang::tr("Apply these settings as the default for"),
                ))
                .size(11.0)
                .color(MUTED),
            );
        });
        if apply {
            self.applied = self.profile.clone();
            events.push(BarEvent::Apply(self.profile.clone()));
            self.open = Open::None;
        }
        if save {
            events.push(BarEvent::SaveProfile(self.profile.clone()));
            let text = format!("{} {}", crate::lang::tr("Saved as default for"), self.short_host());
            self.toast(text);
        }
        rect
    }

    /// The file transfer box: share a local folder with the remote side.
    fn files_box(&mut self, ctx: &egui::Context, at: Pos2, events: &mut Vec<BarEvent>) -> Rect {
        let mut apply = false;
        let dirty = self.profile != self.applied;
        let profile = &mut self.profile;
        let rect = popup(ctx, self.id.with("files"), at, 330.0, |ui| {
            ui.label(egui::RichText::new(crate::lang::tr("File transfer")).size(13.0).strong().color(TEXT));
            ui.add_space(4.0);
            switch_row(ui, "Share a folder with the remote side", &mut profile.drive);
            if profile.drive {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut profile.drive_path)
                            .hint_text(crate::lang::tr("Folder (empty: Downloads)"))
                            .desired_width(ui.available_width() - 74.0),
                    );
                    if ui.button(crate::lang::tr("Browse...")).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        profile.drive_path = dir.display().to_string();
                    }
                });
                ui.label(
                    egui::RichText::new(crate::lang::tr("It appears on the remote side as the drive \"xTemir\" (This PC)."))
                        .size(11.0)
                        .color(MUTED),
                );
            }
            ui.add_space(8.0);
            let btn = egui::Button::new(
                egui::RichText::new(crate::lang::tr("Apply")).size(12.5).color(if dirty { BAR } else { MUTED }).strong(),
            )
            .fill(if dirty { ACCENT } else { HOVER })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(ui.available_width(), 28.0));
            if ui.add_enabled(dirty, btn).on_hover_text(crate::lang::tr("Connects again with these settings")).clicked() {
                apply = true;
            }
        });
        if apply {
            self.applied = self.profile.clone();
            events.push(BarEvent::Apply(self.profile.clone()));
            self.open = Open::None;
        }
        rect
    }

    fn show_toast(&mut self, ctx: &egui::Context, bar: Rect) {
        let Some((text, since)) = &self.toast else { return };
        let age = since.elapsed();
        if age > TOAST_FOR {
            self.toast = None;
            return;
        }
        // Fades out during the last 400 ms.
        let left = TOAST_FOR - age;
        let alpha = (left.as_secs_f32() / 0.4).min(1.0);
        let text = text.clone();
        let at = pos2(bar.center().x, bar.bottom() + 44.0);
        egui::Area::new(self.id.with("toast"))
            .order(Order::Tooltip)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(BAR.gamma_multiply(alpha))
                    .stroke(Stroke::new(1.0, BORDER.gamma_multiply(alpha)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            let c = GREEN.gamma_multiply(alpha);
                            ui.painter().line_segment([r.left_center() + vec2(1.0, 1.0), r.center() + vec2(-1.0, 4.0)], Stroke::new(1.6, c));
                            ui.painter().line_segment([r.center() + vec2(-1.0, 4.0), r.right_top() + vec2(0.0, 2.0)], Stroke::new(1.6, c));
                            ui.label(egui::RichText::new(text).size(12.0).color(TEXT.gamma_multiply(alpha)));
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

#[derive(Clone, Copy)]
struct Anchors {
    env: Rect,
    conn: Rect,
    scale: Rect,
    keys: Rect,
    files: Rect,
}

impl Default for Anchors {
    fn default() -> Self {
        Self {
            env: Rect::ZERO,
            conn: Rect::ZERO,
            scale: Rect::ZERO,
            keys: Rect::ZERO,
            files: Rect::ZERO,
        }
    }
}

// ---- Widgets -------------------------------------------------------------

/// A box under the bar. Returns the rectangle it covers.
fn popup(ctx: &egui::Context, id: Id, at: Pos2, width: f32, add: impl FnOnce(&mut egui::Ui)) -> Rect {
    let area = egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(BAR)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12));
            let r = frame.show(ui, |ui| {
                ui.set_width(width - 24.0);
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                add(ui);
            });
            // Swallow clicks on the empty parts of the box.
            ui.interact(r.response.rect, id.with("swallow"), Sense::click_and_drag());
            r.response.rect
        });
    area.inner
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER);
    ui.add_space(6.0);
    ui.label(egui::RichText::new(crate::lang::tr(title)).size(11.5).color(MUTED));
    ui.add_space(2.0);
}

fn menu_row(ui: &mut egui::Ui, text: &str, current: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), HOVER);
    }
    let color = if current { ACCENT } else { TEXT };
    ui.painter().text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, crate::lang::tr(text), FontId::proportional(12.5), color);
    if current {
        let c = pos2(rect.right() - 12.0, rect.center().y);
        ui.painter().circle_filled(c, 3.0, ACCENT);
    }
    r
}

fn radio_row(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), HOVER);
    }
    let c = pos2(rect.left() + 12.0, rect.center().y);
    ui.painter().circle_stroke(c, 6.0, Stroke::new(1.5, if on { ACCENT } else { MUTED }));
    if on {
        ui.painter().circle_filled(c, 3.0, ACCENT);
    }
    ui.painter().text(pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, crate::lang::tr(text), FontId::proportional(12.5), if on { TEXT } else { TEXT2 });
    r
}

/// A row with a switch on the right. Returns true when it was clicked.
fn switch_row(ui: &mut egui::Ui, text: &str, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let enabled = ui.is_enabled();
    if enabled && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect, CornerRadius::same(5), HOVER);
    }
    let dim = if enabled { 1.0 } else { 0.5 };
    ui.painter().text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, crate::lang::tr(text), FontId::proportional(12.5), TEXT2.gamma_multiply(dim));
    let track = Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(30.0, 16.0));
    let fill = if *on { ACCENT } else { BORDER };
    ui.painter().rect_filled(track, CornerRadius::same(8), fill.gamma_multiply(dim));
    let knob_x = if *on { track.right() - 8.0 } else { track.left() + 8.0 };
    ui.painter().circle_filled(pos2(knob_x, track.center().y), 6.0, TEXT.gamma_multiply(dim));
    if r.clicked() {
        *on = !*on;
        return true;
    }
    false
}

fn separator(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, BORDER));
}

fn badge(ui: &mut egui::Ui, env: Env) -> egui::Response {
    let font = FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(env.label().into(), font, env.ink());
    let size = galley.size() + vec2(12.0, 4.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), env.fill());
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, env.ink());
    r
}

fn badge_button(ui: &mut egui::Ui, env: Env, host: &str) -> egui::Response {
    let font = FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(host.into(), font, TEXT);
    let tag = ui.painter().layout_no_wrap(env.label().into(), FontId::proportional(10.5), env.ink());
    let size = vec2(6.0 + tag.size().x + 12.0 + 8.0 + galley.size().x + 6.0, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), HOVER);
    }
    let badge_rect = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 9.0), vec2(tag.size().x + 12.0, 18.0));
    ui.painter().rect_filled(badge_rect, CornerRadius::same(4), env.fill());
    ui.painter().galley(badge_rect.center() - tag.size() / 2.0, tag, env.ink());
    ui.painter().galley(pos2(badge_rect.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    r
}

fn profile_button(ui: &mut egui::Ui, speed: Speed, open: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(crate::lang::tr(speed.label()).to_string(), FontId::proportional(12.5), TEXT);
    let size = vec2(6.0 + ICON + 6.0 + galley.size().x + 8.0, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    if open || r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), HOVER);
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 6.0 + ICON / 2.0, rect.center().y), Vec2::splat(ICON));
    // Three bars: as many lit as the quality asks for.
    let lit = match speed {
        Speed::Low => 1,
        Speed::Medium => 2,
        Speed::Quality | Speed::Custom => 3,
    };
    for i in 0..3 {
        let h = 5.0 + i as f32 * 4.0;
        let x = icon.left() + 1.5 + i as f32 * 5.0;
        let bar = Rect::from_min_max(pos2(x, icon.bottom() - 1.0 - h), pos2(x + 3.0, icon.bottom() - 1.0));
        let c = if i < lit { ACCENT } else { BORDER };
        ui.painter().rect_filled(bar, CornerRadius::same(1), c);
    }
    ui.painter().galley(pos2(icon.right() + 6.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    r
}

#[derive(Clone, Copy)]
enum Icon {
    Pin,
    Display,
    Clipboard,
    Keys,
    Folder,
    Camera,
    Power,
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), HOVER);
    }
    let color = if active { ACCENT } else { MUTED };
    paint_icon(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(ICON)), color);
    r.on_hover_text(crate::lang::tr(tip))
}

/// Like `icon_button`, red on hover.
fn danger_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.painter().rect_filled(rect, CornerRadius::same(6), RED);
    }
    paint_icon(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(ICON)), if hot { TEXT } else { MUTED });
    r.on_hover_text(crate::lang::tr(tip))
}

/// 16 px line icons, 1.6 px strokes.
fn paint_icon(p: &egui::Painter, icon: Icon, r: Rect, color: Color32) {
    let s = Stroke::new(STROKE, color);
    let at = |x: f32, y: f32| pos2(r.left() + x, r.top() + y);
    let line = |a: Pos2, b: Pos2| {
        p.line_segment([a, b], s);
    };
    match icon {
        Icon::Pin => {
            // A pin: head, body and needle.
            line(at(5.0, 2.0), at(11.0, 2.0));
            line(at(6.0, 2.0), at(6.0, 7.0));
            line(at(10.0, 2.0), at(10.0, 7.0));
            p.add(Shape::line(vec![at(6.0, 7.0), at(3.5, 10.0), at(12.5, 10.0), at(10.0, 7.0)], s));
            line(at(8.0, 10.0), at(8.0, 14.5));
        }
        Icon::Display => {
            p.rect_stroke(Rect::from_min_max(at(1.5, 2.5), at(14.5, 11.0)), CornerRadius::same(1), s, StrokeKind::Middle);
            line(at(5.5, 14.0), at(10.5, 14.0));
            line(at(8.0, 11.0), at(8.0, 14.0));
        }
        Icon::Clipboard => {
            p.rect_stroke(Rect::from_min_max(at(3.0, 3.0), at(13.0, 14.5)), CornerRadius::same(1), s, StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(5.5, 1.2), at(10.5, 4.2)), CornerRadius::same(1), s, StrokeKind::Middle);
            line(at(5.5, 8.0), at(10.5, 8.0));
            line(at(5.5, 11.0), at(9.0, 11.0));
        }
        Icon::Folder => {
            p.add(Shape::line(
                vec![at(1.5, 13.5), at(1.5, 3.5), at(6.0, 3.5), at(7.5, 5.5), at(14.5, 5.5), at(14.5, 13.5), at(1.5, 13.5)],
                s,
            ));
        }
        Icon::Keys => {
            p.rect_stroke(Rect::from_min_max(at(1.2, 4.0), at(14.8, 12.5)), CornerRadius::same(1), s, StrokeKind::Middle);
            for x in [4.0, 7.0, 10.0, 12.5] {
                p.circle_filled(at(x, 7.0), 0.7, color);
            }
            line(at(4.5, 10.0), at(11.5, 10.0));
        }
        Icon::Camera => {
            p.rect_stroke(Rect::from_min_max(at(1.5, 4.5), at(14.5, 13.5)), CornerRadius::same(2), s, StrokeKind::Middle);
            p.add(Shape::line(vec![at(5.0, 4.5), at(6.0, 2.5), at(10.0, 2.5), at(11.0, 4.5)], s));
            p.circle_stroke(at(8.0, 9.0), 2.5, s);
        }
        Icon::Power => {
            line(at(8.0, 1.5), at(8.0, 7.5));
            // An open ring below the stem.
            let c = at(8.0, 8.5);
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = (-60.0 + 300.0 * i as f32 / 20.0 - 90.0).to_radians();
                    c + vec2(a.cos(), a.sin()) * 5.5
                })
                .collect();
            p.add(Shape::line(pts, s));
        }
    }
}

/// The RDP settings of a host, for the Advanced page of the session
/// properties (and the same fields the bar's box edits).
pub fn advanced_ui(ui: &mut egui::Ui, p: &mut RdpProfile) {
    use crate::lang::tr;
    ui.label(egui::RichText::new(tr("Connection speed & quality")).strong());
    for s in Speed::ALL {
        ui.horizontal(|ui| {
            ui.radio_value(&mut p.speed, s, tr(s.label()));
            ui.weak(tr(s.hint()));
        });
    }
    if p.speed == Speed::Custom {
        ui.add_space(4.0);
        ui.indent("rdp custom", |ui| {
            crate::menu::check(ui, &mut p.wallpaper, &tr("Desktop wallpaper"));
            crate::menu::check(ui, &mut p.animations, &tr("Menu & window animations"));
            crate::menu::check(ui, &mut p.shadows, &tr("Shadows & cursor effects"));
            crate::menu::check(ui, &mut p.smoothing, &tr("Font smoothing & composition"));
            crate::menu::check(ui, &mut p.depth32, &tr("32-bit colour"));
        });
    }
    ui.add_space(8.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("Sharing")).strong());
    crate::menu::check(ui, &mut p.clipboard, &tr("Clipboard (copy and paste of text and files)"));
    crate::menu::check(ui, &mut p.drive, &tr("File transfer (share a local folder as a drive)"));
    if p.drive {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut p.drive_path)
                    .hint_text(tr("Folder (empty: Downloads)"))
                    .desired_width(240.0),
            );
            if ui.button(tr("Browse…")).clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                p.drive_path = dir.display().to_string();
            }
        });
    }
    ui.add_space(4.0);
    ui.weak(tr("Changes apply the next time the session connects."));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_give_their_switches() {
        let p = |speed| RdpProfile { speed, ..RdpProfile::default() };
        assert_eq!(p(Speed::Low).spec(), Spec { speed: 0, bits: 16 });
        assert_eq!(p(Speed::Medium).spec().speed, 1);
        let q = p(Speed::Quality).spec();
        assert!(q.bits & 16 != 0 && q.bits & 8 != 0 && q.bits & 1 == 0);
    }

    #[test]
    fn custom_uses_the_switches() {
        let p = RdpProfile { speed: Speed::Custom, wallpaper: true, depth32: true, ..RdpProfile::default() };
        let s = p.spec();
        assert_eq!(s.speed, 3);
        assert!(s.bits & 1 != 0 && s.bits & 16 != 0 && s.bits & 2 == 0);
    }

    #[test]
    fn profile_round_trips_in_toml() {
        let p = RdpProfile {
            speed: Speed::Custom,
            wallpaper: true,
            drive: true,
            drive_path: "C:\\Share".into(),
            ..RdpProfile::default()
        };
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("custom"));
        assert_eq!(toml::from_str::<RdpProfile>(&text).unwrap(), p);
        // Old files without the fields, or with an old speed word, still load.
        assert_eq!(toml::from_str::<RdpProfile>("").unwrap(), RdpProfile::default());
        assert_eq!(toml::from_str::<RdpProfile>("speed = \"auto\"").unwrap().speed, Speed::Low);
        assert!(toml::from_str::<RdpProfile>("").unwrap().clipboard);
    }

    #[test]
    fn shared_folder_needs_the_switch() {
        let mut p = RdpProfile::default();
        assert_eq!(p.shared_folder(), None);
        p.drive = true;
        p.drive_path = " /tmp/x ".into();
        assert_eq!(p.shared_folder().as_deref(), Some("/tmp/x"));
    }

    #[test]
    fn env_from_tags() {
        let tags = vec!["web".to_string(), "production".to_string()];
        assert_eq!(Env::from_tags(&tags), Some(Env::Prod));
        assert_eq!(Env::from_tags(&["dev".into()]), Some(Env::Dev));
        assert_eq!(Env::from_tags(&["x".into()]), None);
    }
}
