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
const BAR_H: f32 = 34.0;
const HANDLE_H: f32 = 5.0;
/// Where the bar sits (below the top edge of the picture) when it is shown.
const TOP_GAP: f32 = 8.0;
const TOAST_FOR: Duration = Duration::from_millis(2600);

/// Speed and quality profile of the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    /// Chosen from the measured speed and latency.
    #[default]
    Auto,
    Lan,
    Broadband,
    LowWan,
    Manual,
}

impl Speed {
    pub const ALL: [Speed; 5] = [
        Speed::Auto,
        Speed::Lan,
        Speed::Broadband,
        Speed::LowWan,
        Speed::Manual,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Speed::Auto => "Auto-detect",
            Speed::Lan => "LAN (10 Mbps+)",
            Speed::Broadband => "Broadband (2–10 Mbps)",
            Speed::LowWan => "Low-speed WAN (< 2 Mbps)",
            Speed::Manual => "Manual",
        }
    }
}

/// What is saved for a host: the profile and the manual switches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RdpProfile {
    pub speed: Speed,
    /// Used when `speed` is `Manual`.
    pub disable_wallpaper: bool,
    pub disable_audio: bool,
    pub disable_effects: bool,
}

/// What the connection has to switch off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effective {
    pub wallpaper_off: bool,
    pub audio_off: bool,
    /// Menu and window animations, font smoothing, composition.
    pub effects_off: bool,
}

impl RdpProfile {
    /// The switches this profile gives. `Auto` looks at the measured speed
    /// (`mbps`) and delay (`rtt_ms`); with no measurement yet it takes the
    /// quiet default. A running connection is only changed by the user, never
    /// by a new measurement (changing it means connecting again).
    pub fn effective(&self, mbps: Option<f32>, rtt_ms: Option<u32>) -> Effective {
        match self.speed {
            Speed::Lan => Effective::default(),
            Speed::Broadband => Effective {
                wallpaper_off: true,
                effects_off: true,
                ..Effective::default()
            },
            Speed::LowWan => Effective {
                wallpaper_off: true,
                audio_off: true,
                effects_off: true,
            },
            Speed::Manual => Effective {
                wallpaper_off: self.disable_wallpaper,
                audio_off: self.disable_audio,
                effects_off: self.disable_effects,
            },
            Speed::Auto => {
                // Without a measurement: the quiet default (no wallpaper, no
                // animations or effects; audio stays on).
                let base = Effective {
                    wallpaper_off: true,
                    effects_off: true,
                    ..Effective::default()
                };
                let slow = mbps.is_some_and(|m| m < 2.0) || rtt_ms.is_some_and(|r| r > 250);
                let fast = mbps.is_some_and(|m| m >= 10.0) && rtt_ms.is_none_or(|r| r <= 100);
                if slow {
                    RdpProfile {
                        speed: Speed::LowWan,
                        ..Self::default()
                    }
                    .effective(None, None)
                } else if fast {
                    Effective::default()
                } else {
                    base
                }
            }
        }
    }
}

/// Live numbers of the connection, given by the caller each frame.
#[derive(Clone, Debug, Default)]
pub struct Telemetry {
    pub rtt_ms: Option<u32>,
    pub mbps: Option<f32>,
    pub fps: Option<f32>,
    /// For example `RDP 10 / H.264`.
    pub codec: String,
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
    Clipboard(bool),
    /// `true` = muted.
    Mute(bool),
    Keys(SpecialKey),
    Screenshot,
    Disconnect,
    /// The profile changed: apply it to the running connection.
    Profile(RdpProfile),
    /// "Save to Host Settings": keep the profile in the session.
    SaveProfile(RdpProfile),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    None,
    Env,
    Scale,
    Keys,
    Perf,
}

/// The state of the bar of one RDP tab.
pub struct RdpBar {
    id: Id,
    host: String,
    env: Option<Env>,
    pub profile: RdpProfile,
    pub pinned: bool,
    pub scale: Scale,
    pub clipboard: bool,
    pub muted: bool,
    open: Open,
    toast: Option<(String, Instant)>,
    /// Where the bar and the box are, so that clicks there stay out of the
    /// remote picture.
    covered: Vec<Rect>,
}

impl RdpBar {
    /// `host` is shown as is, for example `win-srv-01 (10.10.4.7)`;
    /// `profile` is the one saved for the host.
    pub fn new(id: Id, host: impl Into<String>, env: Option<Env>, profile: RdpProfile) -> Self {
        Self {
            id,
            host: host.into(),
            env,
            profile,
            pinned: true,
            scale: Scale::Fit,
            clipboard: true,
            muted: false,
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
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        view: Rect,
        telemetry: &Telemetry,
    ) -> Vec<BarEvent> {
        let mut events = Vec::new();
        self.covered.clear();

        // Esc closes the open box first; only then it may reach the picture.
        if self.open != Open::None && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.open = Open::None;
        }

        // Slide: unpinned, the bar goes up to the edge and leaves a handle.
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let width = self.bar_width(ctx);
        let shown_rect = Rect::from_min_size(
            pos2(view.center().x - width / 2.0, view.top() + TOP_GAP),
            vec2(width, BAR_H),
        );
        let near = pointer.is_some_and(|p| {
            let zone = Rect::from_min_max(
                pos2(shown_rect.left() - 12.0, view.top()),
                pos2(shown_rect.right() + 12.0, shown_rect.bottom() + 6.0),
            );
            zone.contains(p)
        });
        let up = !self.pinned && !near && self.open == Open::None;
        let t = ctx.animate_value_with_time(self.id.with("slide"), if up { 0.0 } else { 1.0 }, 0.16);
        let hidden_y = view.top() - BAR_H + HANDLE_H;
        let y = hidden_y + (shown_rect.top() - hidden_y) * t;
        let bar_rect = Rect::from_min_size(pos2(shown_rect.left(), y), vec2(width, BAR_H));
        self.covered.push(bar_rect.expand(1.0));

        egui::Area::new(self.id.with("bar"))
            .order(Order::Foreground)
            .fixed_pos(bar_rect.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(bar_rect.size(), Sense::click_and_drag());
                // The bar swallows clicks, also between its buttons.
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::same(10), BAR);
                p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, BORDER), StrokeKind::Inside);
                if t < 0.98 {
                    // The grab handle that stays at the edge.
                    let h = Rect::from_center_size(
                        pos2(rect.center().x, rect.bottom() - HANDLE_H / 2.0),
                        vec2(36.0, 3.0),
                    );
                    p.rect_filled(h, CornerRadius::same(2), MUTED);
                }
                let mut ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(6.0, 3.0)))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                self.contents(&mut ui, telemetry, &mut events);
            });

        let anchor = self.anchor(ctx);
        if t > 0.9 {
            self.boxes(ctx, bar_rect, anchor, telemetry, &mut events);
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

    fn bar_width(&self, ctx: &egui::Context) -> f32 {
        let font = FontId::proportional(12.5);
        let host = ctx.fonts_mut(|f| {
            f.layout_no_wrap(self.host.clone(), font.clone(), TEXT).size().x
        });
        let latency = 62.0;
        let env = if self.env.is_some() { 52.0 } else { 0.0 };
        // pin + host + latency + 5 icons + separators.
        (host.min(260.0) + env + latency + 28.0 + 5.0 * 30.0 + 40.0).max(420.0)
    }

    fn contents(&mut self, ui: &mut egui::Ui, telemetry: &Telemetry, events: &mut Vec<BarEvent>) {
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

        // 3. Signal / latency.
        let r = latency_button(ui, telemetry.rtt_ms, self.open == Open::Perf);
        if r.clicked() {
            self.toggle(Open::Perf);
        }
        anchors.perf = r.rect;
        r.on_hover_text(crate::lang::tr("Connection & Performance"));
        separator(ui);

        // 4. Quick actions.
        let r = icon_button(ui, Icon::Display, self.open == Open::Scale, "Display / Scaling");
        if r.clicked() {
            self.toggle(Open::Scale);
        }
        anchors.scale = r.rect;

        let r = icon_button(ui, Icon::Clipboard, self.clipboard, if self.clipboard { "Clipboard sync: on" } else { "Clipboard sync: off" });
        if r.clicked() {
            self.clipboard = !self.clipboard;
            events.push(BarEvent::Clipboard(self.clipboard));
        }

        let r = icon_button(
            ui,
            if self.muted { Icon::Muted } else { Icon::Audio },
            self.muted,
            if self.muted { "Unmute remote audio" } else { "Mute remote audio" },
        );
        if r.clicked() {
            self.muted = !self.muted;
            events.push(BarEvent::Mute(self.muted));
        }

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

    fn boxes(
        &mut self,
        ctx: &egui::Context,
        bar: Rect,
        anchor: Anchors,
        telemetry: &Telemetry,
        events: &mut Vec<BarEvent>,
    ) {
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
            Open::Perf => {
                let at = pos2(anchor.perf.center().x - 170.0, bar.bottom() + 6.0);
                let rect = self.perf_box(ctx, at, telemetry, events);
                self.covered.push(rect);
            }
        }
    }

    fn perf_box(
        &mut self,
        ctx: &egui::Context,
        at: Pos2,
        telemetry: &Telemetry,
        events: &mut Vec<BarEvent>,
    ) -> Rect {
        let mut changed = false;
        let mut save = false;
        let host = self.short_host().to_string();
        let profile = &mut self.profile;
        let effective = profile.effective(telemetry.mbps, telemetry.rtt_ms);
        let rect = popup(ctx, self.id.with("perf"), at, 340.0, |ui| {
            ui.label(egui::RichText::new(crate::lang::tr("Connection & Performance")).size(13.0).strong().color(TEXT));
            ui.add_space(6.0);

            // Telemetry.
            ui.columns(4, |cols| {
                let rtt = telemetry.rtt_ms.map_or("–".to_string(), |v| v.to_string());
                let mbps = telemetry.mbps.map_or("–".to_string(), |v| format!("{v:.1}"));
                let fps = telemetry.fps.map_or("–".to_string(), |v| format!("{v:.0}"));
                tile(&mut cols[0], &rtt, "ms");
                tile(&mut cols[1], &mbps, "Mbps");
                tile(&mut cols[2], &fps, "FPS");
                let (first, rest) = telemetry.codec.split_once(" / ").unwrap_or((telemetry.codec.as_str(), ""));
                tile(&mut cols[3], if first.is_empty() { "–" } else { first }, rest);
            });
            if !telemetry.codec.is_empty() {
                ui.add_space(2.0);
                ui.label(egui::RichText::new(&telemetry.codec).size(11.0).color(MUTED));
            }
            section(ui, "Speed & quality");

            for s in Speed::ALL {
                if radio_row(ui, s.label(), profile.speed == s).clicked() && profile.speed != s {
                    // Manual starts from what the current profile gives.
                    if s == Speed::Manual {
                        profile.disable_wallpaper = effective.wallpaper_off;
                        profile.disable_audio = effective.audio_off;
                        profile.disable_effects = effective.effects_off;
                    }
                    profile.speed = s;
                    changed = true;
                }
            }
            section(ui, "Manual optimization");

            let manual = profile.speed == Speed::Manual;
            let shown = profile.effective(telemetry.mbps, telemetry.rtt_ms);
            ui.add_enabled_ui(manual, |ui| {
                let mut wall = if manual { profile.disable_wallpaper } else { shown.wallpaper_off };
                if switch_row(ui, "Disable desktop wallpaper", &mut wall) && manual {
                    profile.disable_wallpaper = wall;
                    changed = true;
                }
                let mut audio = if manual { profile.disable_audio } else { shown.audio_off };
                if switch_row(ui, "Disable / mute remote audio", &mut audio) && manual {
                    profile.disable_audio = audio;
                    changed = true;
                }
                let mut fx = if manual { profile.disable_effects } else { shown.effects_off };
                if switch_row(ui, "Disable animations & UI effects", &mut fx) && manual {
                    profile.disable_effects = fx;
                    changed = true;
                }
            });
            if !manual {
                ui.label(egui::RichText::new(crate::lang::tr("Choose Manual to change these by hand.")).size(11.0).color(MUTED));
            }

            ui.add_space(10.0);
            let button = egui::Button::new(
                egui::RichText::new(crate::lang::tr("Save to Host Settings")).size(12.5).color(BAR).strong(),
            )
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(ui.available_width(), 28.0));
            if ui.add(button).clicked() {
                save = true;
            }
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} {host}",
                    crate::lang::tr("Apply these performance settings as the default for"),
                ))
                .size(11.0)
                .color(MUTED),
            );
        });
        if changed {
            events.push(BarEvent::Profile(self.profile.clone()));
        }
        if save {
            events.push(BarEvent::SaveProfile(self.profile.clone()));
            let text = format!("{} {}", crate::lang::tr("Saved as default for"), self.short_host());
            self.toast(text);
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
    perf: Rect,
    scale: Rect,
    keys: Rect,
}

impl Default for Anchors {
    fn default() -> Self {
        Self {
            env: Rect::ZERO,
            perf: Rect::ZERO,
            scale: Rect::ZERO,
            keys: Rect::ZERO,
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

fn tile(ui: &mut egui::Ui, value: &str, unit: &str) {
    egui::Frame::new()
        .fill(HOVER)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(value).size(14.0).strong().color(TEXT));
                ui.label(egui::RichText::new(unit).size(10.5).color(MUTED));
            });
        });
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

fn signal_color(rtt: Option<u32>) -> Color32 {
    match rtt {
        Some(ms) if ms < 60 => GREEN,
        Some(ms) if ms < 150 => YELLOW,
        Some(_) => RED,
        None => MUTED,
    }
}

fn latency_button(ui: &mut egui::Ui, rtt: Option<u32>, open: bool) -> egui::Response {
    let text = rtt.map_or("– ms".to_string(), |ms| format!("{ms} ms"));
    let galley = ui.painter().layout_no_wrap(text, FontId::proportional(12.5), TEXT);
    let size = vec2(6.0 + ICON + 6.0 + galley.size().x + 8.0, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    if open || r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), HOVER);
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 6.0 + ICON / 2.0, rect.center().y), Vec2::splat(ICON));
    // Signal bars: as many lit as the connection is good.
    let lit = match rtt {
        Some(ms) if ms < 60 => 4,
        Some(ms) if ms < 100 => 3,
        Some(ms) if ms < 150 => 2,
        Some(_) => 1,
        None => 0,
    };
    let color = signal_color(rtt);
    for i in 0..4 {
        let h = 4.0 + i as f32 * 3.0;
        let x = icon.left() + 1.5 + i as f32 * 4.0;
        let bar = Rect::from_min_max(pos2(x, icon.bottom() - 1.0 - h), pos2(x + 2.5, icon.bottom() - 1.0));
        let c = if i < lit { color } else { BORDER };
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
    Audio,
    Muted,
    Keys,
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
        Icon::Audio | Icon::Muted => {
            p.add(Shape::line(vec![at(2.0, 6.0), at(5.0, 6.0), at(9.0, 2.5), at(9.0, 13.5), at(5.0, 10.0), at(2.0, 10.0), at(2.0, 6.0)], s));
            if matches!(icon, Icon::Audio) {
                p.add(Shape::line(vec![at(11.5, 5.5), at(13.0, 8.0), at(11.5, 10.5)], s));
            } else {
                line(at(11.0, 5.5), at(14.5, 10.5));
                line(at(14.5, 5.5), at(11.0, 10.5));
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_the_measured_speed() {
        let auto = RdpProfile::default();
        let quiet = auto.effective(None, None);
        assert!(quiet.wallpaper_off && quiet.effects_off && !quiet.audio_off);
        assert_eq!(auto.effective(Some(50.0), Some(10)), Effective::default());
        let slow = auto.effective(Some(1.0), Some(300));
        assert!(slow.wallpaper_off && slow.audio_off && slow.effects_off);
        assert_eq!(auto.effective(Some(5.0), Some(20)), quiet);
    }

    #[test]
    fn manual_uses_the_switches() {
        let p = RdpProfile {
            speed: Speed::Manual,
            disable_audio: true,
            ..RdpProfile::default()
        };
        let e = p.effective(Some(100.0), Some(1));
        assert!(e.audio_off && !e.wallpaper_off && !e.effects_off);
    }

    #[test]
    fn profile_round_trips_in_toml() {
        let p = RdpProfile {
            speed: Speed::LowWan,
            disable_wallpaper: true,
            ..RdpProfile::default()
        };
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("low_wan"));
        assert_eq!(toml::from_str::<RdpProfile>(&text).unwrap(), p);
        // Old files without the field still load.
        assert_eq!(toml::from_str::<RdpProfile>("").unwrap(), RdpProfile::default());
    }

    #[test]
    fn env_from_tags() {
        let tags = vec!["web".to_string(), "production".to_string()];
        assert_eq!(Env::from_tags(&tags), Some(Env::Prod));
        assert_eq!(Env::from_tags(&["dev".into()]), Some(Env::Dev));
        assert_eq!(Env::from_tags(&["x".into()]), None);
    }
}
