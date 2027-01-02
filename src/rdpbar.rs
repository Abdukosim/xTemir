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

/// The colours of the bar: those of the theme.
mod pal {
    use eframe::egui::Color32;

    fn p() -> crate::theme::Palette {
        crate::theme::current()
    }
    pub fn bar_fill() -> Color32 {
        p().panel
    }
    pub fn hover_fill() -> Color32 {
        p().button_hover
    }
    pub fn border() -> Color32 {
        p().line
    }
    pub fn text_color() -> Color32 {
        p().text
    }
    pub fn text2() -> Color32 {
        p().text.lerp_to_gamma(p().weak_text, 0.2)
    }
    pub fn muted() -> Color32 {
        p().weak_text
    }
    pub fn accent() -> Color32 {
        p().accent
    }
    pub fn red() -> Color32 {
        p().error
    }
    pub fn yellow() -> Color32 {
        p().warn
    }
    pub fn green() -> Color32 {
        p().ok
    }
}

const ICON: f32 = 16.0;
const STROKE: f32 = 1.6;
/// How far from the edge of the picture the bar sits.
const GAP: f32 = 8.0;
/// A new bar stays this long, so that it is found.
const INTRO: Duration = Duration::from_millis(3000);
const HIDE_AFTER: Duration = Duration::from_millis(600);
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
    /// Visual themes (visual styles) of the remote desktop.
    pub themes: bool,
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
            themes: true,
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
            Speed::Medium => Spec {
                speed: 1,
                bits: 16 | 32,
            },
            Speed::Quality => Spec {
                speed: 2,
                bits: 8 | 16 | 32,
            },
            Speed::Custom => Spec {
                speed: 3,
                bits: u8::from(self.wallpaper)
                    | u8::from(self.animations) << 1
                    | u8::from(self.shadows) << 2
                    | u8::from(self.smoothing) << 3
                    | u8::from(self.depth32) << 4
                    | u8::from(self.themes) << 5,
            },
        }
    }

    /// What the three quick boxes of the connection box show:
    /// (font smoothing, visual themes, wallpaper and animations).
    pub fn quick(&self) -> (bool, bool, bool) {
        match self.speed {
            Speed::Low => (false, false, false),
            Speed::Medium => (false, true, false),
            Speed::Quality => (true, true, false),
            Speed::Custom => (
                self.smoothing,
                self.themes,
                self.wallpaper || self.animations,
            ),
        }
    }

    /// Switches to `Custom`, keeping what the current profile does.
    pub fn make_custom(&mut self) {
        if self.speed != Speed::Custom {
            let (smoothing, themes, fx) = self.quick();
            self.smoothing = smoothing;
            self.themes = themes;
            self.wallpaper = fx;
            self.animations = fx;
            self.shadows = fx;
            self.depth32 = true;
            self.speed = Speed::Custom;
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
        directories::UserDirs::new().and_then(|d| d.download_dir().map(|p| p.display().to_string()))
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
            Env::Prod => pal::red(),
            Env::Test => pal::yellow(),
            Env::Dev => pal::green(),
        }
    }

    fn ink(self) -> Color32 {
        match self {
            Env::Prod => pal::text_color(),
            _ => pal::bar_fill(),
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

/// How the remote picture is shown in the tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    /// The picture is scaled to the tab; the remote size stays as it is.
    Fit,
    /// The remote desktop is resized to the tab (1:1, sharp).
    #[default]
    MatchClient,
    /// A fixed zoom, in percent (100 is the original size).
    Percent(u16),
}

impl Scale {
    pub const PRESETS: [(u16, &'static str); 4] = [
        (100, "100% (Original)"),
        (125, "125%"),
        (150, "150%"),
        (200, "200% (Zoom)"),
    ];

    /// The zoom, if it is a fixed one.
    /// As saved: 0 match the tab, 1 fit, otherwise the percent.
    pub fn code(self) -> u16 {
        match self {
            Scale::MatchClient => 0,
            Scale::Fit => 1,
            Scale::Percent(p) => p,
        }
    }

    pub fn from_code(code: u16) -> Self {
        match code {
            0 => Scale::MatchClient,
            1 => Scale::Fit,
            p => Scale::Percent(p.clamp(25, 400)),
        }
    }

    pub fn percent(self) -> Option<f32> {
        match self {
            Scale::Percent(p) => Some(f32::from(p) / 100.0),
            _ => None,
        }
    }
}

/// The edge of the picture the bar is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

/// Where the bar was left, and how the picture is scaled; kept in the
/// settings for all remote desktops.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarPlace {
    pub edge: Edge,
    /// The spot along the edge, 0 (left, top) to 1.
    pub pos: f32,
    /// Stays instead of hiding.
    pub pinned: bool,
    /// See [`Scale::code`].
    pub scale: u16,
}

impl Default for BarPlace {
    fn default() -> Self {
        Self {
            edge: Edge::Top,
            pos: 0.5,
            pinned: false,
            scale: 0,
        }
    }
}

impl BarPlace {
    /// The rectangle of a bar of `size` inside `view`.
    fn rect(&self, view: Rect, size: Vec2) -> Rect {
        let t = self.pos.clamp(0.0, 1.0);
        let x = view.left() + t * (view.width() - size.x).max(0.0);
        let y = view.top() + t * (view.height() - size.y).max(0.0);
        let min = match self.edge {
            Edge::Top => pos2(x, view.top() + GAP),
            Edge::Bottom => pos2(x, view.bottom() - GAP - size.y),
            Edge::Left => pos2(view.left() + GAP, y),
            Edge::Right => pos2(view.right() - GAP - size.x, y),
        };
        Rect::from_min_size(min, size)
    }

    /// The tab left at the edge while the bar of `size` is hidden.
    fn handle(&self, view: Rect, size: Vec2) -> Rect {
        let c = self.rect(view, size).center();
        let (center, size) = match self.edge {
            Edge::Top => (pos2(c.x, view.top() + 4.0), vec2(56.0, 8.0)),
            Edge::Bottom => (pos2(c.x, view.bottom() - 4.0), vec2(56.0, 8.0)),
            Edge::Left => (pos2(view.left() + 4.0, c.y), vec2(8.0, 56.0)),
            Edge::Right => (pos2(view.right() - 4.0, c.y), vec2(8.0, 56.0)),
        };
        Rect::from_center_size(center, size)
    }

    /// The pointer drags the bar: it goes to the nearest edge.
    fn drag(&mut self, view: Rect, p: Pos2, size: Vec2) {
        let w = view.width().max(1.0);
        let h = view.height().max(1.0);
        // Distances as parts of the picture, so that the sides of a wide
        // picture can be reached too.
        let near = [
            (Edge::Top, (p.y - view.top()) / h),
            (Edge::Bottom, (view.bottom() - p.y) / h),
            (Edge::Left, (p.x - view.left()) / w),
            (Edge::Right, (view.right() - p.x) / w),
        ];
        let edge = near
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(Edge::Top, |n| n.0);
        // The bar turns when it changes between a side and top or bottom.
        let size = if edge.vertical() == self.edge.vertical() {
            size
        } else {
            vec2(size.y, size.x)
        };
        self.edge = edge;
        let (at, start, len, own) = if edge.vertical() {
            (p.y, view.top(), h, size.y)
        } else {
            (p.x, view.left(), w, size.x)
        };
        self.pos = ((at - start - own / 2.0) / (len - own).max(1.0)).clamp(0.0, 1.0);
    }
}

/// The connection as the plugin reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// Round trip to the server when connecting; 0 is unknown.
    pub ping_ms: u32,
    /// Bytes in the last second.
    pub down: u32,
    pub up: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialKey {
    CtrlAltDel,
    WinL,
    AltTab,
    Win,
    TaskManager,
    Explorer,
    Run,
    Desktop,
    PrintScreen,
}

impl SpecialKey {
    const BASIC: [SpecialKey; 2] = [SpecialKey::WinL, SpecialKey::AltTab];
    const ALL: [SpecialKey; 8] = [
        SpecialKey::Win,
        SpecialKey::WinL,
        SpecialKey::AltTab,
        SpecialKey::TaskManager,
        SpecialKey::Explorer,
        SpecialKey::Run,
        SpecialKey::Desktop,
        SpecialKey::PrintScreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SpecialKey::CtrlAltDel => "Ctrl+Alt+Del",
            SpecialKey::WinL => "Win+L",
            SpecialKey::AltTab => "Alt+Tab",
            SpecialKey::Win => "Win",
            SpecialKey::TaskManager => "Ctrl+Shift+Esc",
            SpecialKey::Explorer => "Win+E",
            SpecialKey::Run => "Win+R",
            SpecialKey::Desktop => "Win+D",
            SpecialKey::PrintScreen => "Print Screen",
        }
    }

    /// The byte of message 24 (Ctrl+Alt+Del has its own message).
    pub fn code(self) -> u8 {
        match self {
            SpecialKey::CtrlAltDel | SpecialKey::WinL => 0,
            SpecialKey::AltTab => 1,
            SpecialKey::Win => 2,
            SpecialKey::TaskManager => 3,
            SpecialKey::Explorer => 4,
            SpecialKey::Run => 5,
            SpecialKey::Desktop => 6,
            SpecialKey::PrintScreen => 7,
        }
    }
}

/// What the user asked for; the caller acts on it.
#[derive(Clone, Debug, PartialEq)]
pub enum BarEvent {
    /// Full screen on or off (the window).
    FullScreen(bool),
    Keys(SpecialKey),
    Screenshot,
    Disconnect,
    /// The file transfer button of a VNC tab: the caller shows its own window.
    Files,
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
    More,
    Conn,
    Clip,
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
    pub place: BarPlace,
    /// The connection numbers, once the plugin sent them.
    pub link: Option<Link>,
    dragging: bool,
    /// Only the handle is shown.
    hidden: bool,
    born: Option<Instant>,
    /// Since when the pointer is away from the bar.
    left: Option<Instant>,
    pub scale: Scale,
    /// Fit to Window keeps the proportions (off: the picture fills the tab).
    pub keep_aspect: bool,
    pub fullscreen: bool,
    /// The zoom of "Custom Scaling" and whether its slider is shown.
    custom_pct: u16,
    custom_open: bool,
    /// "Apply" in the connection box also keeps the profile for the host.
    as_default: bool,
    open: Open,
    toast: Option<(String, Instant)>,
    /// Show the file transfer button.
    pub files: bool,
    /// A VNC tab: only what VNC can do is offered, and the files button opens
    /// the file window of the caller, not the share box.
    pub vnc: bool,
    /// VNC: whether the connection is encrypted, once the plugin said so.
    pub encrypted: Option<bool>,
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
            place: BarPlace::default(),
            link: None,
            dragging: false,
            hidden: false,
            born: None,
            left: None,
            scale: Scale::default(),
            keep_aspect: true,
            fullscreen: false,
            custom_pct: 175,
            custom_open: false,
            as_default: true,
            open: Open::None,
            toast: None,
            files: true,
            vnc: false,
            encrypted: None,
            covered: Vec::new(),
        }
    }

    /// Makes this the bar of a VNC tab. "Custom" is a set of RDP switches, so
    /// a host saved with it is Medium here (as in the plugin).
    pub fn set_vnc(&mut self) {
        self.vnc = true;
        for p in [&mut self.profile, &mut self.applied] {
            if p.speed == Speed::Custom {
                p.speed = Speed::Medium;
            }
        }
    }

    /// The security line of the tooltip.
    fn security(&self) -> Option<&'static str> {
        match (self.vnc, self.encrypted) {
            (false, _) => Some("TLS + NLA"),
            (true, Some(true)) => Some("TLS"),
            (true, Some(false)) => {
                Some("Not encrypted: the screen and what you type can be read on the way")
            }
            (true, None) => None,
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
        let prev_covered = std::mem::take(&mut self.covered);

        // Esc closes the open box first; only then it may reach the picture.
        if self.open != Open::None
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.open = Open::None;
        }

        // Ctrl+Alt+Enter and Ctrl+Alt+F, as written in the display menu.
        let chord = egui::Modifiers::CTRL | egui::Modifiers::ALT;
        if ctx.input_mut(|i| i.consume_key(chord, egui::Key::Enter)) {
            self.fullscreen = !self.fullscreen;
            events.push(BarEvent::FullScreen(self.fullscreen));
        }
        if ctx.input_mut(|i| i.consume_key(chord, egui::Key::F)) {
            self.scale = Scale::Fit;
        }

        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let vertical = self.place.edge.vertical();
        // The size the bar had last frame (it sizes itself to its buttons).
        let size_id = self.id.with(("size", vertical));
        let size = ctx
            .data(|d| d.get_temp::<Vec2>(size_id))
            .unwrap_or(if vertical {
                vec2(40.0, 340.0)
            } else {
                vec2(360.0, 36.0)
            });
        let shown = self.place.rect(view, size);
        let handle = self.place.handle(view, size);
        let since = *self.born.get_or_insert_with(Instant::now);
        let intro = since.elapsed() < INTRO;
        // An open box closes with a click outside it.
        let near_bar = pointer.is_some_and(|p| {
            if self.hidden {
                handle.expand(16.0).contains(p)
            } else {
                shown.union(handle).expand(12.0).contains(p)
            }
        });
        if self.open != Open::None {
            let over = near_bar
                || pointer.is_some_and(|p| prev_covered.iter().any(|r| r.expand(4.0).contains(p)));
            if !over && ctx.input(|i| i.pointer.any_pressed()) {
                self.open = Open::None;
            }
        }
        let keep = self.place.pinned || self.dragging || self.open != Open::None || intro;
        if keep || near_bar {
            self.left = None;
            self.hidden = false;
        } else if !self.hidden {
            // A moment of grace, so that it does not vanish under the pointer.
            let left = *self.left.get_or_insert_with(Instant::now);
            if left.elapsed() >= HIDE_AFTER {
                self.hidden = true;
                self.left = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if intro && !self.place.pinned {
            ctx.request_repaint_after(INTRO.saturating_sub(since.elapsed()));
        }

        let mut drag_to = None;
        let mut dragging = false;
        let mut bar_rect = shown;
        if self.hidden {
            // Only the handle stays at the edge.
            let area = egui::Area::new(self.id.with("handle"))
                .order(Order::Foreground)
                .fixed_pos(handle.min)
                .sense(Sense::click_and_drag())
                .show(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(handle.size(), Sense::hover());
                    ui.painter().rect(
                        r,
                        CornerRadius::same(4),
                        pal::bar_fill().gamma_multiply(0.85),
                        Stroke::new(1.0, pal::border()),
                        StrokeKind::Inside,
                    );
                });
            if area.response.dragged() {
                dragging = true;
                drag_to = area.response.interact_pointer_pos();
            }
            self.covered.push(handle);
            self.open = Open::None;
        } else {
            let area = egui::Area::new(self.id.with("bar"))
                .order(Order::Foreground)
                .fixed_pos(shown.min)
                .sense(Sense::click_and_drag())
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal::bar_fill().gamma_multiply(0.93))
                        .stroke(Stroke::new(1.0, pal::border()))
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(egui::Margin::symmetric(
                            if vertical { 5 } else { 8 },
                            if vertical { 8 } else { 4 },
                        ))
                        .show(ui, |ui| {
                            let layout = if vertical {
                                egui::Layout::top_down(egui::Align::Center)
                            } else {
                                egui::Layout::left_to_right(egui::Align::Center)
                            };
                            let room = if vertical {
                                vec2(30.0, 0.0)
                            } else {
                                vec2(0.0, 26.0)
                            };
                            ui.allocate_ui_with_layout(room, layout, |ui| {
                                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                                self.contents(ui, &mut events)
                            })
                            .inner
                        })
                });
            bar_rect = area.response.rect;
            let grip = area.inner.inner;
            // The grip, or any free spot of the bar, moves it.
            for r in [&grip, &area.response] {
                if r.dragged() {
                    dragging = true;
                    drag_to = r.interact_pointer_pos();
                }
            }
            if bar_rect.size() != size {
                ctx.data_mut(|d| d.insert_temp(size_id, bar_rect.size()));
                ctx.request_repaint();
            }
            self.covered.push(bar_rect.expand(1.0));
        }
        self.dragging = dragging;
        if let Some(p) = drag_to {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            self.place.drag(view, p, size);
            self.open = Open::None;
            ctx.request_repaint();
        }

        if !self.hidden {
            let anchor = self.anchor(ctx);
            self.boxes(ctx, bar_rect, anchor, &mut events);
        }
        self.show_toast(ctx, bar_rect);
        events
    }

    /// Where each button is, kept by the last frame (for the boxes).
    fn anchor(&self, ctx: &egui::Context) -> Anchors {
        ctx.data(|d| d.get_temp::<Anchors>(self.id.with("anchors")))
            .unwrap_or_default()
    }

    /// The buttons; returns the grip that moves the bar.
    fn contents(&mut self, ui: &mut egui::Ui, events: &mut Vec<BarEvent>) -> egui::Response {
        let mut anchors = Anchors::default();
        let vertical = self.place.edge.vertical();

        let grip =
            grip(ui, vertical).on_hover_text(crate::lang::tr("Drag to move the bar to any edge"));

        // The state of the connection.
        let mut tip = self.host.clone();
        if let Some(line) = self.security() {
            tip += &format!("\n{}", crate::lang::tr(line));
        }
        let mut ping = None;
        if let Some(link) = self.link {
            if link.ping_ms > 0 {
                ping = Some(link.ping_ms);
                tip += &format!("\nPing: {} ms", link.ping_ms);
            }
            tip += &format!(
                "\n\u{2193} {} KB/s  \u{2191} {} KB/s",
                link.down / 1024,
                link.up / 1024
            );
        }
        status_dot(ui, ping, vertical).on_hover_text(tip.as_str());
        if self.vnc && self.encrypted == Some(false) {
            let text = if vertical {
                "!".to_string()
            } else {
                crate::lang::tr("No TLS")
            };
            ui.label(
                egui::RichText::new(text)
                    .size(11.5)
                    .strong()
                    .color(pal::yellow()),
            )
            .on_hover_text(tip);
        }
        if let Some(env) = self.env {
            let r = badge(ui, env);
            let r = ui.interact(r.rect, self.id.with("env badge"), Sense::click());
            if r.clicked() {
                self.toggle(Open::Env);
            }
            anchors.env = r.rect;
            r.on_hover_text(crate::lang::tr("Environment of this host"));
        }
        separator(ui, vertical);

        if text_button(ui, "CAD", "Ctrl+Alt+Del").clicked() {
            events.push(BarEvent::Keys(SpecialKey::CtrlAltDel));
        }
        // Copy and paste: its box shows and changes the clipboard settings.
        let tip = if self.applied.clipboard {
            "Clipboard: on"
        } else {
            "Clipboard: off"
        };
        let r = icon_button(
            ui,
            Icon::Clipboard,
            self.open == Open::Clip || self.applied.clipboard,
            tip,
        );
        if r.clicked() {
            self.toggle(Open::Clip);
        }
        anchors.clip = r.rect;

        if self.files {
            // File transfer: share a folder with the remote side.
            let tip = if self.applied.drive {
                "File transfer: on"
            } else {
                "File transfer"
            };
            let r = icon_button(
                ui,
                Icon::Folder,
                self.open == Open::Files || self.applied.drive,
                tip,
            );
            if r.clicked() {
                if self.vnc {
                    events.push(BarEvent::Files);
                } else {
                    self.toggle(Open::Files);
                }
            }
            anchors.files = r.rect;
        }
        separator(ui, vertical);

        let r = profile_button(ui, self.applied.speed, self.open == Open::Conn);
        if r.clicked() {
            self.toggle(Open::Conn);
        }
        anchors.conn = r.rect;
        r.on_hover_text(format!(
            "{}: {}",
            crate::lang::tr("Connection settings"),
            crate::lang::tr(self.applied.speed.label())
        ));
        let r = icon_button(
            ui,
            Icon::Display,
            self.open == Open::Scale,
            "Display / Scaling",
        );
        if r.clicked() {
            self.toggle(Open::Scale);
        }
        anchors.scale = r.rect;
        separator(ui, vertical);

        let tip = if self.fullscreen {
            "Leave full screen (Ctrl+Alt+Enter)"
        } else {
            "Full screen (Ctrl+Alt+Enter)"
        };
        if icon_button(ui, Icon::Fullscreen, self.fullscreen, tip).clicked() {
            self.fullscreen = !self.fullscreen;
            events.push(BarEvent::FullScreen(self.fullscreen));
            self.open = Open::None;
        }
        if danger_button(ui, Icon::Power, "Disconnect").clicked() {
            events.push(BarEvent::Disconnect);
        }
        separator(ui, vertical);
        let pin = icon_button(
            ui,
            Icon::Pin,
            self.place.pinned,
            if self.place.pinned {
                "Unpin (auto-hide)"
            } else {
                "Pin the bar"
            },
        );
        if pin.clicked() {
            self.place.pinned = !self.place.pinned;
            // Unpinned by a click: do not vanish at once.
            self.born = None;
        }
        let r = icon_button(ui, Icon::More, self.open == Open::More, "More");
        if r.clicked() {
            self.toggle(Open::More);
        }
        anchors.more = r.rect;

        ui.ctx()
            .data_mut(|d| d.insert_temp(self.id.with("anchors"), anchors));
        grip
    }

    fn toggle(&mut self, what: Open) {
        self.open = if self.open == what { Open::None } else { what };
    }

    /// Where a box opens: beside the button, away from the edge of the bar.
    fn at(&self, button: Rect, bar: Rect) -> At {
        match self.place.edge {
            Edge::Top => (
                pos2(button.left() - 8.0, bar.bottom() + 6.0),
                Align2::LEFT_TOP,
            ),
            Edge::Bottom => (
                pos2(button.left() - 8.0, bar.top() - 6.0),
                Align2::LEFT_BOTTOM,
            ),
            Edge::Left => (
                pos2(bar.right() + 6.0, button.top() - 8.0),
                Align2::LEFT_TOP,
            ),
            Edge::Right => (
                pos2(bar.left() - 6.0, button.top() - 8.0),
                Align2::RIGHT_TOP,
            ),
        }
    }

    fn boxes(
        &mut self,
        ctx: &egui::Context,
        bar: Rect,
        anchor: Anchors,
        events: &mut Vec<BarEvent>,
    ) {
        match self.open {
            Open::None => {}
            Open::Env => {
                let at = self.at(anchor.env, bar);
                let env = self.env;
                let rect = popup(ctx, self.id.with("env"), at, 250.0, |ui| {
                    ui.label(
                        egui::RichText::new(crate::lang::tr("Environment tags"))
                            .size(11.5)
                            .color(pal::muted()),
                    );
                    ui.add_space(4.0);
                    for e in Env::ALL {
                        ui.horizontal(|ui| {
                            badge(ui, e);
                            let mut text = egui::RichText::new(crate::lang::tr(e.info()))
                                .size(12.0)
                                .color(pal::text2());
                            if env == Some(e) {
                                text = text.strong().color(pal::text_color());
                            }
                            ui.label(text);
                        });
                        ui.add_space(2.0);
                    }
                });
                self.covered.push(rect);
            }
            Open::Scale => {
                let at = self.at(anchor.scale, bar);
                let rect = self.scale_box(ctx, at, events);
                self.covered.push(rect);
            }
            Open::More => {
                let at = self.at(anchor.more, bar);
                // The VNC plugin knows only the first keys.
                let keys = if self.vnc {
                    &SpecialKey::BASIC[..]
                } else {
                    &SpecialKey::ALL[..]
                };
                let mut pick = None;
                let mut shot = false;
                let rect = popup(ctx, self.id.with("more"), at, 210.0, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                    small_title(ui, "Special keys");
                    for k in keys {
                        if menu_row(ui, Icon::Keys, k.label(), false).clicked() {
                            pick = Some(*k);
                        }
                    }
                    menu_separator(ui);
                    shot = menu_row(ui, Icon::Camera, "Screenshot", false).clicked();
                });
                self.covered.push(rect);
                if let Some(k) = pick {
                    self.open = Open::None;
                    events.push(BarEvent::Keys(k));
                }
                if shot {
                    self.open = Open::None;
                    events.push(BarEvent::Screenshot);
                }
            }
            Open::Files => {
                let at = self.at(anchor.files, bar);
                let rect = self.files_box(ctx, at, events);
                self.covered.push(rect);
            }
            Open::Clip => {
                let at = self.at(anchor.clip, bar);
                let rect = self.clip_box(ctx, at, events);
                self.covered.push(rect);
            }
            Open::Conn => {
                let at = self.at(anchor.conn, bar);
                let rect = self.conn_box(ctx, at, events);
                self.covered.push(rect);
            }
        }
    }

    /// The display menu: how the picture is fitted, zoom, full screen.
    fn scale_box(&mut self, ctx: &egui::Context, at: At, events: &mut Vec<BarEvent>) -> Rect {
        let (scale, keep, full, mut pct) = (
            self.scale,
            self.keep_aspect,
            self.fullscreen,
            self.custom_pct,
        );
        let custom_shown = self.custom_open
            || matches!(scale, Scale::Percent(p) if !Scale::PRESETS.iter().any(|(v, _)| *v == p));
        let mut pick = None;
        let mut toggle_keep = false;
        let mut toggle_full = false;
        let mut open_custom = false;
        let rect = popup(ctx, self.id.with("scale"), at, 270.0, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let dot = |on: bool| if on { Mark::Dot } else { Mark::None };
            if menu_item(
                ui,
                Icon::Fit,
                "Fit to Window",
                "Ctrl+Alt+F",
                dot(scale == Scale::Fit),
                None,
                true,
            )
            .clicked()
            {
                pick = Some(Scale::Fit);
            }
            let m = if keep { Mark::Check } else { Mark::None };
            if menu_item(ui, Icon::Aspect, "Keep Aspect Ratio", "", m, None, true)
                .on_hover_text(crate::lang::tr(
                    "Used by Fit to Window; off stretches the picture to the tab",
                ))
                .clicked()
            {
                toggle_keep = true;
            }
            if menu_item(
                ui,
                Icon::Match,
                "Match Client Resolution",
                "",
                dot(scale == Scale::MatchClient),
                None,
                true,
            )
            .on_hover_text(crate::lang::tr(
                "The remote desktop takes the size of this tab",
            ))
            .clicked()
            {
                pick = Some(Scale::MatchClient);
            }
            menu_separator(ui);
            for (p, label) in Scale::PRESETS {
                if menu_item(
                    ui,
                    Icon::Zoom,
                    label,
                    "",
                    dot(scale == Scale::Percent(p)),
                    None,
                    true,
                )
                .clicked()
                {
                    pick = Some(Scale::Percent(p));
                }
            }
            let is_custom =
                matches!(scale, Scale::Percent(p) if !Scale::PRESETS.iter().any(|(v, _)| *v == p));
            if menu_item(
                ui,
                Icon::Custom,
                "Custom Scaling...",
                "",
                dot(is_custom),
                None,
                true,
            )
            .clicked()
            {
                open_custom = true;
            }
            if custom_shown {
                ui.horizontal(|ui| {
                    ui.add_space(38.0);
                    ui.spacing_mut().slider_width = 130.0;
                    if ui
                        .add(egui::Slider::new(&mut pct, 25..=400).suffix("%"))
                        .changed()
                    {
                        pick = Some(Scale::Percent(pct));
                    }
                });
            }
            menu_separator(ui);
            let m = if full { Mark::Check } else { Mark::None };
            if menu_item(
                ui,
                Icon::Fullscreen,
                "Full Screen",
                "Ctrl+Alt+Enter",
                m,
                None,
                true,
            )
            .clicked()
            {
                toggle_full = true;
            }
        });
        if open_custom {
            self.custom_open = true;
            self.scale = Scale::Percent(self.custom_pct);
        }
        if toggle_keep {
            self.keep_aspect = !self.keep_aspect;
        }
        if let Some(s) = pick {
            if let Scale::Percent(p) = s
                && !Scale::PRESETS.iter().any(|(v, _)| *v == p)
            {
                // The slider: stays open while it is dragged.
                self.custom_pct = p;
            } else {
                self.custom_open = false;
                self.open = Open::None;
            }
            self.scale = s;
        }
        if toggle_full {
            self.fullscreen = !self.fullscreen;
            events.push(BarEvent::FullScreen(self.fullscreen));
            self.open = Open::None;
        }
        rect
    }

    fn conn_box(&mut self, ctx: &egui::Context, at: At, events: &mut Vec<BarEvent>) -> Rect {
        let mut save = false;
        let mut apply = false;
        let mut configure = false;
        let host = self.short_host().to_string();
        let dirty = self.profile != self.applied;
        let (vnc, encrypted) = (self.vnc, self.encrypted);
        let profile = &mut self.profile;
        let as_default = &mut self.as_default;
        let rect = popup(ctx, self.id.with("conn"), at, 430.0, |ui| {
            box_title(ui, Icon::Gear, "Connection settings");
            section_icon(ui, Icon::Gauge, "Speed & quality");
            if vnc {
                let modes = [
                    (Speed::Low, "Low \u{2014} Fewer screen updates (slow links)"),
                    (Speed::Medium, "Medium \u{2014} Balanced"),
                    (
                        Speed::Quality,
                        "Quality / High \u{2014} Most updates (fast links)",
                    ),
                ];
                for (s, text) in modes {
                    if radio_row(ui, text, profile.speed == s).clicked() {
                        profile.speed = s;
                    }
                }

                section_icon(ui, Icon::Share, "Sharing & Redirection");
                switch_row(ui, "Clipboard (text)", &mut profile.clipboard);

                section_icon(ui, Icon::Lock, "Advanced & Security");
                if let Some(on) = encrypted {
                    disabled_switch(ui, "Encryption (TLS)", on, "Set by the server");
                }
            } else {
                let modes = [
                    (
                        Speed::Low,
                        "Low \u{2014} Fastest (low bandwidth, disables effects)",
                    ),
                    (
                        Speed::Medium,
                        "Medium \u{2014} Balanced (standard performance, recommended)",
                    ),
                    (
                        Speed::Quality,
                        "Quality / High \u{2014} Best graphics (high bandwidth, font smoothing)",
                    ),
                    (Speed::Custom, "Custom... (Advanced fine-tuning)"),
                ];
                for (s, text) in modes {
                    if radio_row(ui, text, profile.speed == s).clicked() {
                        if s == Speed::Custom {
                            profile.make_custom();
                        } else {
                            profile.speed = s;
                        }
                    }
                }
                ui.add_space(2.0);
                let (mut smoothing, mut themes, mut fx) = profile.quick();
                let (mut c1, mut c2, mut c3) = (false, false, false);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    c1 = check_box(ui, "Font smoothing", &mut smoothing);
                    c2 = check_box(ui, "Visual themes", &mut themes);
                    c3 = check_box(ui, "Wallpaper & animations", &mut fx);
                });
                if c1 || c2 || c3 {
                    profile.make_custom();
                    profile.smoothing = smoothing;
                    profile.themes = themes;
                    profile.wallpaper = fx;
                    profile.animations = fx;
                    profile.shadows = fx;
                }
                if profile.speed == Speed::Custom {
                    switch_row(ui, "Shadows & cursor effects", &mut profile.shadows);
                    switch_row(ui, "32-bit colour", &mut profile.depth32);
                }
                let bandwidth = match profile.speed {
                    Speed::Low => "Low bandwidth",
                    Speed::Medium => "Medium bandwidth",
                    Speed::Quality => "High bandwidth",
                    Speed::Custom => "Custom bandwidth",
                };
                let line = format!(
                    "{} {}",
                    crate::lang::tr("Current:"),
                    crate::lang::tr(bandwidth)
                );
                ui.add_space(2.0);
                ui.label(egui::RichText::new(line).size(11.5).color(pal::muted()));

                section_icon(ui, Icon::Share, "Sharing & Redirection");
                switch_row(ui, "Clipboard (text and files)", &mut profile.clipboard);
                if switch_link_row(
                    ui,
                    "File transfer (share folders)",
                    &mut profile.drive,
                    "Configure...",
                ) {
                    configure = true;
                }
                switch_row(
                    ui,
                    "Printers (redirect local printers)",
                    &mut profile.printer,
                );

                section_icon(ui, Icon::Lock, "Advanced & Security");
                disabled_switch(ui, "Network level authentication (NLA)", true, "Always on");
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 6.0) / 2.0;
                let apply_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Apply"))
                        .size(12.5)
                        .color(if dirty { pal::bar_fill() } else { pal::muted() })
                        .strong(),
                )
                .fill(if dirty {
                    pal::accent()
                } else {
                    pal::bar_fill()
                })
                .stroke(Stroke::new(
                    1.0,
                    if dirty { pal::accent() } else { pal::border() },
                ))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 30.0));
                if ui
                    .add_enabled(dirty, apply_btn)
                    .on_hover_text(crate::lang::tr("Connects again with these settings"))
                    .clicked()
                {
                    apply = true;
                }
                let save_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Save to Host Settings"))
                        .size(12.5)
                        .color(pal::text_color())
                        .strong(),
                )
                .fill(pal::hover_fill())
                .stroke(Stroke::new(1.0, pal::border()))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 30.0));
                if ui.add(save_btn).clicked() {
                    save = true;
                }
            });
            ui.add_space(4.0);
            let text = format!(
                "{} {host}",
                crate::lang::tr("Apply these settings as default for")
            );
            check_row(ui, &text, as_default);
        });
        if configure {
            self.open = Open::Files;
        }
        if apply {
            self.applied = self.profile.clone();
            events.push(BarEvent::Apply(self.profile.clone()));
            if self.as_default {
                events.push(BarEvent::SaveProfile(self.profile.clone()));
            }
            self.open = Open::None;
        }
        if save {
            events.push(BarEvent::SaveProfile(self.profile.clone()));
            let text = format!(
                "{} {}",
                crate::lang::tr("Saved as default for"),
                self.short_host()
            );
            self.toast(text);
        }
        rect
    }

    /// The clipboard box. Only the switch works so far (it needs a new
    /// connection); the rest is marked as coming.
    fn clip_box(&mut self, ctx: &egui::Context, at: At, events: &mut Vec<BarEvent>) -> Rect {
        let mut save = false;
        let mut apply = false;
        let dirty = self.profile != self.applied;
        let active = self.applied.clipboard;
        // The RDP plugin has no clipboard elsewhere; VNC does.
        let windows_only = !self.vnc && !cfg!(windows);
        let changed = self.profile.clipboard != self.applied.clipboard;
        let profile = &mut self.profile;
        let rect = popup(ctx, self.id.with("clip"), at, 380.0, |ui| {
            box_title(ui, Icon::Clipboard, "Clipboard Settings");
            section(ui, "Clipboard synchronization");
            switch_row(
                ui,
                "Enable Clipboard sync (bi-directional)",
                &mut profile.clipboard,
            );

            section(ui, "Status & Activity");
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::lang::tr("Status:"))
                        .size(12.5)
                        .color(pal::text2()),
                );
                let (text, color) = if windows_only {
                    ("Works on Windows only", pal::yellow())
                } else if active {
                    ("Connected & Synchronized", pal::green())
                } else {
                    ("Off in this connection", pal::muted())
                };
                ui.label(
                    egui::RichText::new(crate::lang::tr(text))
                        .size(12.5)
                        .color(pal::text2()),
                );
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, color);
            });
            if changed {
                ui.label(
                    egui::RichText::new(crate::lang::tr(
                        "Press Apply to connect again with this change.",
                    ))
                    .size(11.0)
                    .color(pal::yellow()),
                );
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 6.0) / 2.0;
                let apply_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Apply"))
                        .size(12.5)
                        .color(if dirty { pal::bar_fill() } else { pal::muted() })
                        .strong(),
                )
                .fill(if dirty {
                    pal::accent()
                } else {
                    pal::bar_fill()
                })
                .stroke(Stroke::new(
                    1.0,
                    if dirty { pal::accent() } else { pal::border() },
                ))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 30.0));
                if ui
                    .add_enabled(dirty, apply_btn)
                    .on_hover_text(crate::lang::tr("Connects again with these settings"))
                    .clicked()
                {
                    apply = true;
                }
                let save_btn = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Save as Default"))
                        .size(12.5)
                        .color(pal::text_color())
                        .strong(),
                )
                .fill(pal::hover_fill())
                .stroke(Stroke::new(1.0, pal::border()))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(w, 30.0));
                if ui.add(save_btn).clicked() {
                    save = true;
                }
            });
        });
        if apply {
            self.applied = self.profile.clone();
            events.push(BarEvent::Apply(self.profile.clone()));
            self.open = Open::None;
        }
        if save {
            events.push(BarEvent::SaveProfile(self.profile.clone()));
            let text = format!(
                "{} {}",
                crate::lang::tr("Saved as default for"),
                self.short_host()
            );
            self.toast(text);
        }
        rect
    }

    /// The file transfer box: share a local folder with the remote side.
    fn files_box(&mut self, ctx: &egui::Context, at: At, events: &mut Vec<BarEvent>) -> Rect {
        let mut apply = false;
        let dirty = self.profile != self.applied;
        let shared = self.profile.shared_folder();
        let profile = &mut self.profile;
        let rect = popup(ctx, self.id.with("files"), at, 360.0, |ui| {
            box_title(ui, Icon::Folder, "File transfer");
            ui.add_space(4.0);
            switch_row(
                ui,
                "Share a folder with the remote side",
                &mut profile.drive,
            );
            if profile.drive {
                ui.add_space(4.0);
                small_title(ui, "Local folder:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut profile.drive_path)
                            .hint_text(crate::lang::tr("Folder (empty: Downloads)"))
                            .desired_width(ui.available_width() - 84.0),
                    );
                    if ui.button(crate::lang::tr("Browse...")).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        profile.drive_path = dir.display().to_string();
                    }
                });
                small_title(ui, "Shared folders list");
                let mut stop = false;
                egui::Frame::new()
                    .stroke(Stroke::new(1.0, pal::border()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        if let Some(path) = &shared {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(path).size(11.5).color(pal::text2()));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("\u{00d7}")
                                            .on_hover_text(crate::lang::tr("Stop sharing"))
                                            .clicked()
                                        {
                                            stop = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(crate::lang::tr("Read-Write"))
                                                .size(10.5)
                                                .color(pal::green()),
                                        );
                                    },
                                );
                            });
                        }
                    });
                if stop {
                    profile.drive = false;
                }
            }
            if dirty {
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(pal::hover_fill())
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(crate::lang::tr(
                                "Requires reconnection to apply changes",
                            ))
                            .size(11.5)
                            .color(pal::yellow()),
                        );
                        ui.add_space(4.0);
                        let btn = egui::Button::new(
                            egui::RichText::new(crate::lang::tr("Apply & Reconnect"))
                                .size(12.5)
                                .color(pal::bar_fill())
                                .strong(),
                        )
                        .fill(pal::accent())
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(ui.available_width(), 28.0));
                        if ui.add(btn).clicked() {
                            apply = true;
                        }
                    });
            }
            if profile.drive {
                ui.label(
                    egui::RichText::new(crate::lang::tr(
                        "The folder is the drive \"xTemir\" (This PC) on the remote side.",
                    ))
                    .size(11.0)
                    .color(pal::muted()),
                );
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
        let Some((text, since)) = &self.toast else {
            return;
        };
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
                    .fill(pal::bar_fill().gamma_multiply(alpha))
                    .stroke(Stroke::new(1.0, pal::border().gamma_multiply(alpha)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            let c = pal::green().gamma_multiply(alpha);
                            ui.painter().line_segment(
                                [
                                    r.left_center() + vec2(1.0, 1.0),
                                    r.center() + vec2(-1.0, 4.0),
                                ],
                                Stroke::new(1.6, c),
                            );
                            ui.painter().line_segment(
                                [r.center() + vec2(-1.0, 4.0), r.right_top() + vec2(0.0, 2.0)],
                                Stroke::new(1.6, c),
                            );
                            ui.label(
                                egui::RichText::new(text)
                                    .size(12.0)
                                    .color(pal::text_color().gamma_multiply(alpha)),
                            );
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
    more: Rect,
    clip: Rect,
    files: Rect,
}

impl Default for Anchors {
    fn default() -> Self {
        Self {
            env: Rect::ZERO,
            conn: Rect::ZERO,
            scale: Rect::ZERO,
            more: Rect::ZERO,
            clip: Rect::ZERO,
            files: Rect::ZERO,
        }
    }
}

// ---- Widgets -------------------------------------------------------------

/// Where a box goes: a point and which of its corners is there.
type At = (Pos2, Align2);

/// A box beside the bar. Returns the rectangle it covers.
fn popup(ctx: &egui::Context, id: Id, at: At, width: f32, add: impl FnOnce(&mut egui::Ui)) -> Rect {
    let area = egui::Area::new(id)
        .order(Order::Foreground)
        .pivot(at.1)
        .fixed_pos(at.0)
        // Clicks on the empty parts of the box stay in the box (the area
        // is below its own widgets, unlike a widget added after them).
        .sense(Sense::click_and_drag())
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(pal::bar_fill())
                .stroke(Stroke::new(1.0, pal::border()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12));
            let r = frame.show(ui, |ui| {
                ui.set_width(width - 24.0);
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                add(ui);
            });
            r.response.rect
        });
    area.inner
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal::border());
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(crate::lang::tr(title))
            .size(11.5)
            .color(pal::muted()),
    );
    ui.add_space(2.0);
}

/// A section title with a small icon.
fn section_icon(ui: &mut egui::Ui, icon: Icon, title: &str) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal::border());
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
        paint_icon(ui.painter(), icon, ir, pal::muted());
        ui.label(
            egui::RichText::new(crate::lang::tr(title))
                .size(11.5)
                .color(pal::muted()),
        );
    });
    ui.add_space(2.0);
}

/// The title of a box, with its icon.
fn box_title(ui: &mut egui::Ui, icon: Icon, title: &str) {
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
        paint_icon(ui.painter(), icon, ir, pal::accent());
        ui.label(
            egui::RichText::new(crate::lang::tr(title))
                .size(14.0)
                .strong()
                .color(pal::text_color()),
        );
    });
}

fn menu_row(ui: &mut egui::Ui, icon: Icon, text: &str, current: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal::hover_fill());
    }
    let color = if current {
        pal::accent()
    } else {
        pal::text_color()
    };
    paint_icon(
        ui.painter(),
        icon,
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(ICON)),
        pal::accent(),
    );
    ui.painter().text(
        rect.left_center() + vec2(36.0, 0.0),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        color,
    );
    if current {
        let c = pos2(rect.right() - 12.0, rect.center().y);
        ui.painter().circle_filled(c, 3.0, pal::accent());
    }
    r
}

fn radio_row(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal::hover_fill());
    }
    let c = pos2(rect.left() + 12.0, rect.center().y);
    ui.painter().circle_stroke(
        c,
        6.0,
        Stroke::new(1.5, if on { pal::accent() } else { pal::muted() }),
    );
    if on {
        ui.painter().circle_filled(c, 3.0, pal::accent());
    }
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        if on { pal::text_color() } else { pal::text2() },
    );
    r
}

/// A row with a switch on the right. Returns true when it was clicked.
fn switch_row(ui: &mut egui::Ui, text: &str, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let enabled = ui.is_enabled();
    if enabled && (r.hovered() || r.has_focus()) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal::hover_fill());
    }
    let dim = if enabled { 1.0 } else { 0.5 };
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        pal::text2().gamma_multiply(dim),
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(30.0, 16.0));
    let fill = if *on { pal::accent() } else { pal::border() };
    ui.painter()
        .rect_filled(track, CornerRadius::same(8), fill.gamma_multiply(dim));
    let knob_x = if *on {
        track.right() - 8.0
    } else {
        track.left() + 8.0
    };
    ui.painter().circle_filled(
        pos2(knob_x, track.center().y),
        6.0,
        pal::text_color().gamma_multiply(dim),
    );
    if r.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// The dots that move the bar.
fn grip(ui: &mut egui::Ui, vertical: bool) -> egui::Response {
    let size = if vertical {
        vec2(28.0, 12.0)
    } else {
        vec2(12.0, 26.0)
    };
    let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let color = if r.hovered() || r.dragged() {
        pal::text_color()
    } else {
        pal::muted()
    };
    for a in [-4.0_f32, 0.0, 4.0] {
        for b in [-2.0_f32, 2.0] {
            let d = if vertical { vec2(a, b) } else { vec2(b, a) };
            ui.painter().circle_filled(rect.center() + d, 1.2, color);
        }
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    r
}

/// Green dot, with the ping beside (or below) it.
fn status_dot(ui: &mut egui::Ui, ping: Option<u32>, vertical: bool) -> egui::Response {
    let text = ping.map(|p| {
        let text = if vertical {
            format!("{p}")
        } else {
            format!("{p} ms")
        };
        ui.painter()
            .layout_no_wrap(text, FontId::proportional(10.5), pal::text2())
    });
    let tw = text.as_ref().map_or(0.0, |g| g.size().x);
    let size = if vertical {
        vec2(28.0, if text.is_some() { 24.0 } else { 14.0 })
    } else {
        vec2(16.0 + if tw > 0.0 { tw + 4.0 } else { 0.0 }, 26.0)
    };
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let dot = if vertical {
        pos2(rect.center().x, rect.top() + 7.0)
    } else {
        pos2(rect.left() + 8.0, rect.center().y)
    };
    ui.painter().circle_filled(dot, 4.0, pal::green());
    if let Some(g) = text {
        let at = if vertical {
            pos2(rect.center().x - g.size().x / 2.0, rect.top() + 12.0)
        } else {
            pos2(rect.left() + 16.0, rect.center().y - g.size().y / 2.0)
        };
        ui.painter().galley(at, g, pal::text2());
    }
    r
}

fn text_button(ui: &mut egui::Ui, text: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal::hover_fill());
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0),
        pal::text_color(),
    );
    r.on_hover_text(tip)
}

fn separator(ui: &mut egui::Ui, vertical: bool) {
    let size = if vertical {
        vec2(18.0, 9.0)
    } else {
        vec2(9.0, 18.0)
    };
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = if vertical {
        [r.left_center(), r.right_center()]
    } else {
        [r.center_top(), r.center_bottom()]
    };
    ui.painter()
        .line_segment(line, Stroke::new(1.0, pal::border()));
}

fn badge(ui: &mut egui::Ui, env: Env) -> egui::Response {
    let font = FontId::proportional(9.5);
    let galley = ui
        .painter()
        .layout_no_wrap(env.label().into(), font, env.ink());
    let size = galley.size() + vec2(6.0, 4.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), env.fill());
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, env.ink());
    r
}

/// Three bars: as many lit as the quality asks for.
fn profile_button(ui: &mut egui::Ui, speed: Speed, open: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    if open || r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal::hover_fill());
    }
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(ICON));
    let lit = match speed {
        Speed::Low => 1,
        Speed::Medium => 2,
        Speed::Quality | Speed::Custom => 3,
    };
    for i in 0..3 {
        let h = 5.0 + i as f32 * 4.0;
        let x = icon.left() + 1.5 + i as f32 * 5.0;
        let bar = Rect::from_min_max(
            pos2(x, icon.bottom() - 1.0 - h),
            pos2(x + 3.0, icon.bottom() - 1.0),
        );
        let c = if i < lit {
            pal::accent()
        } else {
            pal::border()
        };
        ui.painter().rect_filled(bar, CornerRadius::same(1), c);
    }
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
    Fit,
    Aspect,
    Match,
    Zoom,
    Custom,
    Fullscreen,
    Gear,
    Gauge,
    Share,
    Lock,
    More,
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal::hover_fill());
    }
    let color = if active { pal::accent() } else { pal::muted() };
    paint_icon(
        ui.painter(),
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(ICON)),
        color,
    );
    r.on_hover_text(crate::lang::tr(tip))
}

/// Like `icon_button`, red on hover.
fn danger_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal::red());
    }
    paint_icon(
        ui.painter(),
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(ICON)),
        if hot { pal::text_color() } else { pal::muted() },
    );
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
        Icon::More => {
            for x in [3.0, 8.0, 13.0] {
                p.circle_filled(at(x, 8.0), 1.4, color);
            }
        }
        Icon::Pin => {
            // A pin: head, body and needle.
            line(at(5.0, 2.0), at(11.0, 2.0));
            line(at(6.0, 2.0), at(6.0, 7.0));
            line(at(10.0, 2.0), at(10.0, 7.0));
            p.add(Shape::line(
                vec![at(6.0, 7.0), at(3.5, 10.0), at(12.5, 10.0), at(10.0, 7.0)],
                s,
            ));
            line(at(8.0, 10.0), at(8.0, 14.5));
        }
        Icon::Display => {
            p.rect_stroke(
                Rect::from_min_max(at(1.5, 2.5), at(14.5, 11.0)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            line(at(5.5, 14.0), at(10.5, 14.0));
            line(at(8.0, 11.0), at(8.0, 14.0));
        }
        Icon::Clipboard => {
            p.rect_stroke(
                Rect::from_min_max(at(3.0, 3.0), at(13.0, 14.5)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            p.rect_stroke(
                Rect::from_min_max(at(5.5, 1.2), at(10.5, 4.2)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            line(at(5.5, 8.0), at(10.5, 8.0));
            line(at(5.5, 11.0), at(9.0, 11.0));
        }
        Icon::Folder => {
            p.add(Shape::line(
                vec![
                    at(1.5, 13.5),
                    at(1.5, 3.5),
                    at(6.0, 3.5),
                    at(7.5, 5.5),
                    at(14.5, 5.5),
                    at(14.5, 13.5),
                    at(1.5, 13.5),
                ],
                s,
            ));
        }
        Icon::Keys => {
            p.rect_stroke(
                Rect::from_min_max(at(1.2, 4.0), at(14.8, 12.5)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            for x in [4.0, 7.0, 10.0, 12.5] {
                p.circle_filled(at(x, 7.0), 0.7, color);
            }
            line(at(4.5, 10.0), at(11.5, 10.0));
        }
        Icon::Camera => {
            p.rect_stroke(
                Rect::from_min_max(at(1.5, 4.5), at(14.5, 13.5)),
                CornerRadius::same(2),
                s,
                StrokeKind::Middle,
            );
            p.add(Shape::line(
                vec![at(5.0, 4.5), at(6.0, 2.5), at(10.0, 2.5), at(11.0, 4.5)],
                s,
            ));
            p.circle_stroke(at(8.0, 9.0), 2.5, s);
        }
        Icon::Fit => {
            p.rect_stroke(
                Rect::from_min_max(at(4.5, 4.5), at(11.5, 11.5)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            corners(p, r, s, 1.5, 4.0);
        }
        Icon::Fullscreen => corners(p, r, s, 1.5, 4.5),
        Icon::Aspect | Icon::Zoom => {
            p.rect_stroke(
                Rect::from_min_max(at(1.5, 1.5), at(14.5, 14.5)),
                CornerRadius::same(2),
                s,
                StrokeKind::Middle,
            );
            line(at(5.0, 11.0), at(11.0, 5.0));
            line(at(5.0, 11.0), at(5.0, 8.0));
            line(at(5.0, 11.0), at(8.0, 11.0));
            line(at(11.0, 5.0), at(11.0, 8.0));
            line(at(11.0, 5.0), at(8.0, 5.0));
        }
        Icon::Match => {
            // A dashed frame with a diagonal arrow.
            for (a, b) in [
                ((1.5, 1.5), (5.0, 1.5)),
                ((8.0, 1.5), (11.0, 1.5)),
                ((14.5, 1.5), (14.5, 4.0)),
                ((14.5, 7.0), (14.5, 10.0)),
                ((14.5, 13.0), (14.5, 14.5)),
                ((1.5, 1.5), (1.5, 5.0)),
                ((1.5, 8.0), (1.5, 11.0)),
                ((1.5, 14.0), (1.5, 14.5)),
                ((1.5, 14.5), (4.5, 14.5)),
                ((7.5, 14.5), (10.5, 14.5)),
            ] {
                line(at(a.0, a.1), at(b.0, b.1));
            }
            line(at(5.0, 11.0), at(11.0, 5.0));
            line(at(11.0, 5.0), at(11.0, 8.0));
            line(at(11.0, 5.0), at(8.0, 5.0));
        }
        Icon::Custom => {
            p.rect_stroke(
                Rect::from_min_max(at(1.5, 5.5), at(10.5, 14.5)),
                CornerRadius::same(1),
                s,
                StrokeKind::Middle,
            );
            line(at(10.0, 6.0), at(14.5, 1.5));
            line(at(14.5, 1.5), at(14.5, 5.0));
            line(at(14.5, 1.5), at(11.0, 1.5));
        }
        Icon::Gear => {
            let c = at(8.0, 8.0);
            p.circle_stroke(c, 2.4, s);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * 4.6, c + d * 6.6], s);
            }
            p.circle_stroke(c, 4.6, Stroke::new(1.2, color));
        }
        Icon::Gauge => {
            let c = at(8.0, 10.0);
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = (180.0 + 180.0 * i as f32 / 16.0).to_radians();
                    c + vec2(a.cos(), a.sin()) * 6.5
                })
                .collect();
            p.add(Shape::line(pts, s));
            line(c, at(11.0, 5.5));
            line(at(1.5, 10.0), at(14.5, 10.0));
        }
        Icon::Share => {
            let (a, b, d) = (at(4.0, 8.0), at(12.0, 3.5), at(12.0, 12.5));
            line(a, b);
            line(a, d);
            for c in [a, b, d] {
                p.circle_filled(c, 2.2, pal::bar_fill());
                p.circle_stroke(c, 2.2, s);
            }
        }
        Icon::Lock => {
            p.rect_stroke(
                Rect::from_min_max(at(2.5, 7.0), at(13.5, 14.5)),
                CornerRadius::same(2),
                s,
                StrokeKind::Middle,
            );
            let c = at(8.0, 7.0);
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = (180.0 + 180.0 * i as f32 / 12.0).to_radians();
                    c + vec2(a.cos() * 3.2, a.sin() * 3.6)
                })
                .collect();
            p.add(Shape::line(pts, s));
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

/// Four corner brackets of a 16 px box, `len` long, `inset` from the edge.
fn corners(p: &egui::Painter, r: Rect, s: Stroke, inset: f32, len: f32) {
    let (l, t, rr, b) = (
        r.left() + inset,
        r.top() + inset,
        r.right() - inset,
        r.bottom() - inset,
    );
    for (cx, cy, dx, dy) in [
        (l, t, 1.0, 1.0),
        (rr, t, -1.0, 1.0),
        (l, b, 1.0, -1.0),
        (rr, b, -1.0, -1.0),
    ] {
        p.line_segment([pos2(cx, cy), pos2(cx + dx * len, cy)], s);
        p.line_segment([pos2(cx, cy), pos2(cx, cy + dy * len)], s);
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
            crate::menu::check(ui, &mut p.wallpaper, tr("Desktop wallpaper"));
            crate::menu::check(ui, &mut p.animations, tr("Menu & window animations"));
            crate::menu::check(ui, &mut p.shadows, tr("Shadows & cursor effects"));
            crate::menu::check(ui, &mut p.smoothing, tr("Font smoothing & composition"));
            crate::menu::check(ui, &mut p.depth32, tr("32-bit colour"));
            crate::menu::check(ui, &mut p.themes, tr("Visual themes"));
        });
    }
    ui.add_space(8.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("Sharing")).strong());
    crate::menu::check(
        ui,
        &mut p.clipboard,
        tr("Clipboard (copy and paste of text and files)"),
    );
    crate::menu::check(
        ui,
        &mut p.drive,
        tr("File transfer (share a local folder as a drive)"),
    );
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Dot,
    Check,
}

/// A row of the display menu: text, an optional shortcut on the right, a dot
/// or a tick for the current choice. `enabled` false shows "Soon".
fn menu_item(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    right: &str,
    mark: Mark,
    sub: Option<&str>,
    enabled: bool,
) -> egui::Response {
    let h = if sub.is_some() { 38.0 } else { 28.0 };
    let (rect, r) = ui.allocate_exact_size(
        vec2(ui.available_width(), h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && (r.hovered() || r.has_focus() || mark == Mark::Dot) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal::hover_fill());
    }
    let dim = if enabled { 1.0 } else { 0.45 };
    let ty = if sub.is_some() {
        rect.top() + 12.0
    } else {
        rect.center().y
    };
    paint_icon(
        ui.painter(),
        icon,
        Rect::from_center_size(pos2(rect.left() + 20.0, ty), Vec2::splat(ICON)),
        pal::accent().gamma_multiply(dim),
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, ty),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        pal::text_color().gamma_multiply(dim),
    );
    if let Some(sub) = sub {
        ui.painter().text(
            pos2(rect.left() + 38.0, rect.top() + 26.0),
            Align2::LEFT_CENTER,
            crate::lang::tr(sub),
            FontId::proportional(10.5),
            pal::muted().gamma_multiply(dim),
        );
    }
    let edge = rect.right() - 10.0;
    match mark {
        Mark::Dot => {
            ui.painter()
                .circle_filled(pos2(edge - 2.0, ty), 3.5, pal::accent());
        }
        Mark::Check => {
            let s = Stroke::new(1.6, pal::text_color());
            ui.painter()
                .line_segment([pos2(edge - 10.0, ty), pos2(edge - 6.0, ty + 4.0)], s);
            ui.painter()
                .line_segment([pos2(edge - 6.0, ty + 4.0), pos2(edge + 1.0, ty - 4.0)], s);
        }
        Mark::None => {}
    }
    let hint = if enabled {
        right.to_string()
    } else {
        crate::lang::tr("Soon").to_string()
    };
    if !hint.is_empty() {
        let x = if mark == Mark::None {
            edge
        } else {
            edge - 22.0
        };
        ui.painter().text(
            pos2(x, ty),
            Align2::RIGHT_CENTER,
            hint,
            FontId::proportional(11.0),
            pal::muted().gamma_multiply(if enabled { 1.0 } else { 0.8 }),
        );
    }
    r
}

fn menu_separator(ui: &mut egui::Ui) {
    ui.add_space(3.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal::border());
    ui.add_space(3.0);
}

/// A small label above a field.
fn small_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(crate::lang::tr(text))
            .size(11.5)
            .color(pal::muted()),
    );
}

/// A tick box with its text, as wide as its text.
fn check_box(ui: &mut egui::Ui, text: &str, on: &mut bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        crate::lang::tr(text).to_string(),
        FontId::proportional(12.5),
        pal::text2(),
    );
    let (rect, r) = ui.allocate_exact_size(vec2(20.0 + galley.size().x, 22.0), Sense::click());
    paint_tick(
        ui,
        Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(15.0)),
        *on,
        ui.is_enabled(),
    );
    ui.painter().galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        pal::text2(),
    );
    if r.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// A tick box that takes the whole row.
fn check_row(ui: &mut egui::Ui, text: &str, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    paint_tick(
        ui,
        Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), Vec2::splat(15.0)),
        *on,
        true,
    );
    ui.painter().text(
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.5),
        pal::muted(),
    );
    if r.clicked() {
        *on = !*on;
        return true;
    }
    false
}

fn paint_tick(ui: &egui::Ui, b: Rect, on: bool, enabled: bool) {
    let dim = if enabled { 1.0 } else { 0.5 };
    if on {
        ui.painter()
            .rect_filled(b, CornerRadius::same(3), pal::accent().gamma_multiply(dim));
        let s = Stroke::new(1.7, pal::bar_fill());
        let c = b.center();
        ui.painter()
            .line_segment([c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0)], s);
        ui.painter()
            .line_segment([c + vec2(-1.0, 3.0), c + vec2(4.0, -3.5)], s);
    } else {
        ui.painter().rect_stroke(
            b,
            CornerRadius::same(3),
            Stroke::new(1.3, pal::muted().gamma_multiply(dim)),
            StrokeKind::Inside,
        );
    }
}

/// A switch that is not available: drawn dim with a note beside it.
fn disabled_switch(ui: &mut egui::Ui, text: &str, on: bool, note: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        pal::text2().gamma_multiply(0.55),
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(30.0, 16.0));
    ui.painter().rect_filled(
        track,
        CornerRadius::same(8),
        (if on { pal::accent() } else { pal::border() }).gamma_multiply(0.5),
    );
    let knob_x = if on {
        track.right() - 8.0
    } else {
        track.left() + 8.0
    };
    ui.painter().circle_filled(
        pos2(knob_x, track.center().y),
        6.0,
        pal::text_color().gamma_multiply(0.5),
    );
    ui.painter().text(
        pos2(track.left() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        crate::lang::tr(note),
        FontId::proportional(11.0),
        pal::muted(),
    );
}

/// A switch row with a link on the right. Returns true when the link was clicked.
fn switch_link_row(ui: &mut egui::Ui, text: &str, on: &mut bool, link: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal::hover_fill());
    }
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        crate::lang::tr(text),
        FontId::proportional(12.5),
        pal::text2(),
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(30.0, 16.0));
    ui.painter().rect_filled(
        track,
        CornerRadius::same(8),
        if *on { pal::accent() } else { pal::border() },
    );
    let knob_x = if *on {
        track.right() - 8.0
    } else {
        track.left() + 8.0
    };
    ui.painter()
        .circle_filled(pos2(knob_x, track.center().y), 6.0, pal::text_color());
    let galley = ui.painter().layout_no_wrap(
        crate::lang::tr(link).to_string(),
        FontId::proportional(12.0),
        pal::accent(),
    );
    let lr = Rect::from_min_size(
        pos2(
            track.left() - 14.0 - galley.size().x,
            rect.center().y - 10.0,
        ),
        vec2(galley.size().x + 4.0, 20.0),
    );
    let lresp = ui.interact(lr, ui.scope_id().with(("link", text)), Sense::click());
    ui.painter().galley(
        pos2(lr.left() + 2.0, rect.center().y - galley.size().y / 2.0),
        galley,
        if lresp.hovered() {
            pal::text_color()
        } else {
            pal::accent()
        },
    );
    if lresp.clicked() {
        return true;
    }
    if r.clicked() && !lresp.hovered() {
        *on = !*on;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_give_their_switches() {
        let p = |speed| RdpProfile {
            speed,
            ..RdpProfile::default()
        };
        assert_eq!(p(Speed::Low).spec(), Spec { speed: 0, bits: 16 });
        assert_eq!(p(Speed::Medium).spec().speed, 1);
        let q = p(Speed::Quality).spec();
        assert!(q.bits & 16 != 0 && q.bits & 8 != 0 && q.bits & 1 == 0);
    }

    #[test]
    fn custom_uses_the_switches() {
        let p = RdpProfile {
            speed: Speed::Custom,
            wallpaper: true,
            depth32: true,
            ..RdpProfile::default()
        };
        let s = p.spec();
        assert_eq!(s.speed, 3);
        assert!(s.bits & 1 != 0 && s.bits & 16 != 0 && s.bits & 2 == 0);
    }

    #[test]
    fn quick_boxes_follow_the_preset_and_make_custom_keeps_it() {
        let mut p = RdpProfile {
            speed: Speed::Quality,
            ..RdpProfile::default()
        };
        assert_eq!(p.quick(), (true, true, false));
        p.make_custom();
        assert_eq!(p.speed, Speed::Custom);
        assert_eq!((p.smoothing, p.themes, p.wallpaper), (true, true, false));
        let s = p.spec();
        assert!(s.bits & 8 != 0 && s.bits & 32 != 0 && s.bits & 1 == 0);
        let mut low = RdpProfile::default();
        low.make_custom();
        assert_eq!(low.spec().bits & 32, 0, "Low has no themes");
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
        assert_eq!(
            toml::from_str::<RdpProfile>("").unwrap(),
            RdpProfile::default()
        );
        assert_eq!(
            toml::from_str::<RdpProfile>("speed = \"auto\"")
                .unwrap()
                .speed,
            Speed::Low
        );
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
    fn the_bar_goes_to_the_nearest_edge() {
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 500.0));
        let mut place = BarPlace::default();
        let size = vec2(300.0, 36.0);
        place.drag(view, pos2(10.0, 250.0), size);
        assert_eq!(place.edge, Edge::Left);
        let r = place.rect(view, vec2(36.0, 300.0));
        assert_eq!(r.left(), GAP);
        assert!((r.center().y - 250.0).abs() < 1.0);
        place.drag(view, pos2(990.0, 495.0), vec2(36.0, 300.0));
        assert!(matches!(place.edge, Edge::Right | Edge::Bottom));
        assert!(view.contains_rect(place.rect(view, size)));
        let text = toml::to_string(&place).unwrap();
        assert_eq!(toml::from_str::<BarPlace>(&text).unwrap(), place);
    }

    #[test]
    fn env_from_tags() {
        let tags = vec!["web".to_string(), "production".to_string()];
        assert_eq!(Env::from_tags(&tags), Some(Env::Prod));
        assert_eq!(Env::from_tags(&["dev".into()]), Some(Env::Dev));
        assert_eq!(Env::from_tags(&["x".into()]), None);
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;

    fn frame(ctx: &egui::Context, bar: &mut RdpBar, events: Vec<egui::Event>) -> Vec<BarEvent> {
        let mut out = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0))),
            events,
            ..Default::default()
        };
        let mut full = ctx.run_pass(input, |ctx| {
            out = bar.show(
                ctx,
                Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0)),
            );
        });
        full.textures_delta.clear();
        out
    }

    fn click(ctx: &egui::Context, bar: &mut RdpBar, p: Pos2) {
        frame(ctx, bar, vec![egui::Event::PointerMoved(p)]);
        frame(
            ctx,
            bar,
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        frame(
            ctx,
            bar,
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
    }

    #[test]
    fn explore_connection_box_clicks() {
        let ctx = egui::Context::default();
        let mut bar = RdpBar::new(
            Id::unique("t"),
            "srv (1.2.3.4)",
            None,
            RdpProfile {
                speed: Speed::Medium,
                ..RdpProfile::default()
            },
        );
        for _ in 0..30 {
            frame(&ctx, &mut bar, vec![]);
        }
        bar.open = Open::Conn;
        for _ in 0..5 {
            frame(&ctx, &mut bar, vec![]);
        }
        let boxr = bar.covered.last().copied().unwrap();
        println!("box {boxr:?}");
        let mut hits = Vec::new();
        let mut y = boxr.top() + 10.0;
        while y < boxr.bottom() {
            let before = bar.profile.clone();
            click(&ctx, &mut bar, pos2(boxr.left() + 60.0, y));
            if bar.profile != before {
                hits.push((
                    y as i32,
                    bar.profile.speed,
                    bar.profile.clipboard,
                    bar.profile.printer,
                ));
            }
            y += 6.0;
        }
        println!("{hits:?}");
        assert!(
            hits.iter().any(|h| h.1 == Speed::Low),
            "the Low radio must react to a click"
        );
    }
}
