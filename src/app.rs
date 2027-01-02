//! Main window: state, menu, toolbar, tabs and the unlock screen.

use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Key, Modifiers, Sense, ViewportCommand};
use zeroize::Zeroizing;

use crate::config::{Legacy, Loaded, Session, Store, TabStyle};
use crate::dialogs::Dialog;
use crate::files::{SftpView, ViewEvent};
use crate::fonts::SystemFonts;
use crate::keybind;
use crate::keystore::KeePass;
use crate::offer::Offer;
use crate::options::{OptionsState, Page};
use crate::panes::{Dir, Pane, Panes};
use crate::sessionlog::LogConfig;
use crate::settings::{Gateway, Settings, Side};
use crate::terminal::Terminal;
use crate::theme;
use crate::update::Release;
use crate::vault::{Envelope, Vault};
use crate::view::{self, ViewState};
use crate::{proxy, putty, ssh};

pub enum Content {
    Shell {
        terminal: Result<Terminal, String>,
        view: ViewState,
        /// The saved password, while `ssh` may still ask for it.
        _offer: Option<Offer>,
    },
    Files(Box<SftpView>),
    /// A shell that was split into several panes.
    Split(Box<Panes>),
    /// The start page: Quick Connect, recent hosts, shortcuts.
    Dashboard,
    /// The Sessions as cards (Modern Hub).
    Hub,
    /// A tab of the last time that is not connected again yet.
    Asleep {
        files: bool,
    },
}

impl Content {
    /// The terminal that takes the keyboard.
    pub fn terminal(&self) -> Option<&Terminal> {
        match self {
            Content::Shell { terminal, .. } => terminal.as_ref().ok(),
            Content::Split(p) => p.focused().and_then(|p| p.terminal.as_ref().ok()),
            Content::Files(_) | Content::Dashboard | Content::Hub | Content::Asleep { .. } => None,
        }
    }
}

fn terminal_color(terminal: &Result<Terminal, String>) -> Color32 {
    match terminal {
        Ok(t) => match t.exit_code() {
            // `ssh` is running; it may still be asking for a password.
            None => theme::ok(),
            Some(0) => theme::current().weak_text,
            Some(_) => theme::error(),
        },
        Err(_) => theme::error(),
    }
}

pub struct Tab {
    pub id: u64,
    pub session: Session,
    pub content: Content,
    /// Tells apart tabs of the same session: 1, 2, 3, ...
    pub number: u32,
    /// A name the user gave the tab.
    pub custom: Option<String>,
    /// Automatic reconnects done since the connection last held.
    pub retries: u32,
    /// When the next automatic reconnect is due.
    pub retry_at: Option<std::time::Instant>,
    /// The connection held at least once, so a cut-off is worth retrying.
    pub held: bool,
    /// Typing was allowed in a host that asks for it first (Options > Window > Tags).
    pub typing_ok: bool,
    /// Kept in front of the other tabs, without a close button.
    pub pinned: bool,
    /// What happened in it while another tab was shown.
    pub news: crate::tabs::News,
}

/// The name a tab has before it is numbered.
fn tab_title(session: &Session, content: &Content) -> String {
    match content {
        Content::Shell { .. } | Content::Split(_) => session.name.clone(),
        Content::Dashboard => crate::lang::tr("Dashboard"),
        Content::Hub => crate::lang::tr("Sessions Hub"),
        Content::Asleep { files: false } => session.name.clone(),
        Content::Files(_) | Content::Asleep { .. } if session.is_ftp() => {
            format!("FTP: {}", session.name)
        }
        Content::Files(_) | Content::Asleep { .. } => format!("SFTP: {}", session.name),
    }
}

/// The program of a local terminal when none is set.
fn default_shell() -> String {
    if cfg!(windows) {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into())
    }
}

/// A session that is not saved: a terminal on this computer.
pub(crate) fn local_session() -> Session {
    Session {
        name: "Local".into(),
        protocol: "local".into(),
        ..Default::default()
    }
}

/// Where a connection stands, for the status chips.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Connected,
    /// Ended with an error.
    Aborted,
    Disconnected,
    Reconnecting,
}

impl Phase {
    pub fn color(self) -> Color32 {
        match self {
            Phase::Connected => theme::ok(),
            Phase::Connecting => theme::info(),
            Phase::Aborted => theme::error(),
            Phase::Disconnected => theme::current().weak_text,
            Phase::Reconnecting => theme::warn(),
        }
    }

    /// The dot of a tab: green connected, yellow while connecting, red when not.
    pub fn dot_color(self) -> Color32 {
        match self {
            Phase::Connected => theme::ok(),
            Phase::Connecting | Phase::Reconnecting => theme::warn(),
            Phase::Aborted | Phase::Disconnected => theme::error(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Connected => "Connected",
            Phase::Connecting => "Connecting",
            Phase::Aborted => "Aborted",
            Phase::Disconnected => "Disconnected",
            Phase::Reconnecting => "Reconnecting",
        }
    }

    /// Reconnect makes sense.
    pub fn can_reconnect(self) -> bool {
        matches!(self, Phase::Aborted | Phase::Disconnected)
    }
}

fn terminal_phase(terminal: &Result<Terminal, String>, ssh: bool) -> Phase {
    match terminal {
        Err(_) => Phase::Aborted,
        Ok(t) => match t.exit_code() {
            Some(0) => Phase::Disconnected,
            Some(_) => Phase::Aborted,
            None if t.ended_by_server() => Phase::Disconnected,
            None => {
                // Nothing printed yet by a running ssh: it is still connecting.
                let term = t.screen();
                let c = term.grid().cursor.point;
                if ssh
                    && t.age() < std::time::Duration::from_secs(30)
                    && c.line.0 == 0
                    && c.column.0 == 0
                {
                    Phase::Connecting
                } else {
                    Phase::Connected
                }
            }
        },
    }
}

impl Tab {
    pub fn phase(&self) -> Phase {
        if self.retry_at.is_some() {
            return Phase::Reconnecting;
        }
        let ssh = self.session.is_ssh();
        match &self.content {
            Content::Shell { terminal, .. } => terminal_phase(terminal, ssh),
            Content::Split(p) => p
                .focused()
                .map_or(Phase::Aborted, |p| terminal_phase(&p.terminal, ssh)),
            Content::Files(files) => files.phase(),
            Content::Dashboard | Content::Hub => Phase::Connected,
            Content::Asleep { .. } => Phase::Disconnected,
        }
    }

    /// Closing it would interrupt something.
    pub fn is_running(&self) -> bool {
        match &self.content {
            Content::Shell { terminal, .. } => terminal.as_ref().is_ok_and(Terminal::is_running),
            Content::Split(p) => p.any_running(),
            Content::Files(files) => files.is_transferring(),
            Content::Dashboard | Content::Hub | Content::Asleep { .. } => false,
        }
    }

    /// Closing it would interrupt something the user started. A local shell
    /// waiting at its prompt does not count.
    pub fn needs_confirm(&self) -> bool {
        match &self.content {
            Content::Shell {
                terminal: Ok(t), ..
            } if self.session.is_local() => t.is_running() && t.has_child_process(),
            _ => self.is_running(),
        }
    }

    fn is_dropped(&self) -> bool {
        match &self.content {
            Content::Shell { .. } => !self.is_running(),
            Content::Split(_) => !self.is_running(),
            Content::Files(files) => !files.is_alive(),
            Content::Dashboard | Content::Hub | Content::Asleep { .. } => false,
        }
    }

    pub(crate) fn title(&self) -> String {
        self.custom
            .clone()
            .unwrap_or_else(|| tab_title(&self.session, &self.content))
    }

    /// The colour of its status dot.
    pub(crate) fn status_color(&self) -> Color32 {
        if self.retry_at.is_some() {
            return theme::warn();
        }
        match &self.content {
            Content::Shell { terminal, .. } => terminal_color(terminal),
            Content::Split(p) => p
                .focused()
                .map_or(theme::error(), |p| terminal_color(&p.terminal)),
            Content::Files(files) if !files.is_alive() => theme::error(),
            Content::Files(files) if files.is_connected() => theme::ok(),
            Content::Files(_) | Content::Dashboard | Content::Hub | Content::Asleep { .. } => {
                theme::current().weak_text
            }
        }
    }
}

/// Turns `\0 \e \r \n \b \t \\ \xNN` of a setting into bytes.
pub fn unescape(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('0') => out.push(0),
            Some('e') => out.push(0x1b),
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('b') => out.push(8),
            Some('t') => out.push(b'\t'),
            Some('\\') => out.push(b'\\'),
            Some('x') => {
                let hex: String = (0..2)
                    .filter_map(|_| chars.next_if(char::is_ascii_hexdigit))
                    .collect();
                if let Ok(b) = u8::from_str_radix(&hex, 16) {
                    out.push(b);
                }
            }
            Some(other) => {
                out.push(b'\\');
                let mut buf = [0u8; 4];
                out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
            None => out.push(b'\\'),
        }
    }
    out
}

/// How often a lost connection is tried again, and how long to wait between.
const AUTO_TRIES: u32 = 5;
const AUTO_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// A connection that held this long was really lost, not refused.
const AUTO_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(20);

/// Commands for the panes of the active tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaneCmd {
    /// `true`: side by side; `false`: one above the other.
    Split(bool),
    Go(Dir),
    Next,
    Close,
    Zoom,
}

#[derive(Default)]
pub struct ScreenLock {
    password: Zeroizing<String>,
    error: String,
    reveal: crate::reveal::Reveal,
}

/// The lock screen: a centred card. Colours come from the active theme.
/// Returns true when the user asks to unlock (Unlock button or Enter).
fn lock_card(
    ui: &mut egui::Ui,
    subtitle: &str,
    password: &mut Zeroizing<String>,
    reveal: &mut crate::reveal::Reveal,
    error: &str,
) -> bool {
    let shown = reveal.on(ui.ctx());
    let v = ui.visuals().clone();
    let text = v.text_color();
    let weak = v.weak_text_color();
    let logo = {
        let ctx = ui.ctx().clone();
        let id = egui::Id::NULL.with("unlock-logo");
        match ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            Some(t) => Some(t),
            None => image::load_from_memory(include_bytes!("../assets/unlock_logo.png"))
                .ok()
                .map(|img| {
                    let img = img.to_rgba8();
                    let size = [img.width() as usize, img.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let t = ctx.load_texture("unlock-logo", color, egui::TextureOptions::LINEAR);
                    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                    t
                }),
        }
    };
    let mut submit = false;
    let area = ui.available_rect_before_wrap();
    let card_w = 380.0_f32.min(area.width() - 24.0);
    let top = (area.height() - 400.0).max(0.0) / 2.0;
    ui.add_space(top);
    ui.vertical_centered(|ui| {
        egui::Frame::new()
            .fill(v.window_fill)
            .stroke(v.window_stroke)
            .corner_radius(egui::CornerRadius::same(16))
            .shadow(egui::Shadow {
                offset: [0, 12],
                blur: 40,
                spread: 0,
                color: Color32::from_black_alpha(90),
            })
            .inner_margin(egui::Margin::symmetric(34, 32))
            .show(ui, |ui| {
                ui.set_width(card_w - 68.0);
                if let Some(t) = &logo {
                    ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(80.0, 80.0)));
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(crate::lang::tr("xTemir"))
                        .size(24.0)
                        .strong()
                        .color(text),
                );
                ui.add_space(2.0);
                ui.label(egui::RichText::new(subtitle).color(weak));
                ui.add_space(18.0);
                let w = ui.available_width();
                let bad = !error.is_empty();
                let stroke = if bad {
                    egui::Stroke::new(1.5, v.error_fg_color)
                } else {
                    egui::Stroke::new(1.5, v.widgets.inactive.bg_stroke.color)
                };
                let mut toggle = false;
                egui::Frame::new()
                    .fill(v.extreme_bg_color)
                    .stroke(stroke)
                    .corner_radius(egui::CornerRadius::same(9))
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_width(w - 22.0);
                        ui.horizontal(|ui| {
                            let field = ui.add(
                                egui::TextEdit::singleline(&mut **password)
                                    .password(!shown)
                                    .hint_text(crate::lang::tr("Master password"))
                                    .frame(egui::Frame::NONE)
                                    .desired_width(w - 60.0),
                            );
                            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                submit = true;
                            }
                            if ui.memory(|m| m.focused().is_none()) && !submit {
                                field.request_focus();
                            }
                            let (r, resp) =
                                ui.allocate_exact_size(egui::vec2(24.0, 28.0), Sense::click());
                            let c = if resp.hovered() { text } else { weak };
                            let p = ui.painter();
                            let m = r.center();
                            let st = egui::Stroke::new(1.6, c);
                            // an eye: two arcs and a pupil
                            let pts = |sign: f32| {
                                (0..=12)
                                    .map(|i| {
                                        let t = i as f32 / 12.0 * 2.0 - 1.0;
                                        egui::pos2(m.x + t * 9.0, m.y + sign * (1.0 - t * t) * 5.5)
                                    })
                                    .collect::<Vec<_>>()
                            };
                            p.add(egui::Shape::line(pts(-1.0), st));
                            p.add(egui::Shape::line(pts(1.0), st));
                            p.circle_stroke(m, 2.6, st);
                            if !shown {
                                p.line_segment(
                                    [m + egui::vec2(-8.0, 8.0), m + egui::vec2(8.0, -8.0)],
                                    st,
                                );
                            }
                            if resp.clicked() {
                                toggle = true;
                            }
                        });
                    });
                if toggle {
                    reveal.toggle();
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(w, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if bad {
                            ui.label(
                                egui::RichText::new(crate::lang::msg(error))
                                    .size(12.5)
                                    .color(v.error_fg_color),
                            );
                        }
                    },
                );
                let btn =
                    crate::ui::styled(ui, crate::lang::tr("Unlock"), crate::ui::Kind::Primary)
                        .min_size(egui::vec2(w, crate::ui::BUTTON_H));
                if ui.add(btn).clicked() {
                    submit = true;
                }
            });
    });
    submit
}

/// A padlock button; drawn, because no font is sure to have one.
/// The Hub button: four rounded squares, drawn (no font glyph needed).
pub(crate) fn hub_button(
    ui: &mut egui::Ui,
    size: f32,
    color: Color32,
    tip: &str,
    enabled: bool,
    active: bool,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 6.0, size + 6.0), Sense::click());
    let response = response.on_hover_text(crate::lang::tr(tip));
    let color = if enabled {
        if response.hovered() {
            ui.visuals().strong_text_color()
        } else {
            color
        }
    } else {
        color.gamma_multiply(0.4)
    };
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    } else if response.hovered() && enabled {
        painter.rect_filled(
            rect,
            3.0,
            ui.visuals()
                .widgets
                .hovered
                .weak_bg_fill
                .gamma_multiply(0.6),
        );
    }
    let cell = size * 0.34;
    let gap = size * 0.1;
    let c = rect.center();
    for dx in [-1.0, 1.0] {
        for dy in [-1.0, 1.0] {
            let center = c + egui::vec2(dx, dy) * (cell + gap) / 2.0;
            painter.rect_filled(
                egui::Rect::from_center_size(center, egui::vec2(cell, cell)),
                cell * 0.22,
                color,
            );
        }
    }
    response.clicked() && enabled
}

fn lock_button(ui: &mut egui::Ui, size: f32, color: Color32, tip: &str, enabled: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 6.0, size + 6.0), Sense::click());
    let response = response.on_hover_text(crate::lang::tr(tip));
    let color = if enabled {
        color
    } else {
        color.gamma_multiply(0.4)
    };
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let c = rect.center();
    let u = size / 20.0;
    let body =
        egui::Rect::from_center_size(c + egui::vec2(0.0, 3.0 * u), egui::vec2(12.0 * u, 9.0 * u));
    let stroke = egui::Stroke::new(1.8 * u.max(0.8), color);
    // The shackle: two posts and an arch.
    let (left, right, top) = (
        body.left() + 2.5 * u,
        body.right() - 2.5 * u,
        body.top() - 5.0 * u,
    );
    let mid = (left + right) / 2.0;
    let radius = (right - left) / 2.0;
    let mut points = vec![egui::pos2(left, body.top()), egui::pos2(left, top + radius)];
    for step in 0..=12 {
        let a = std::f32::consts::PI * (1.0 + step as f32 / 12.0);
        points.push(egui::pos2(
            mid + radius * a.cos(),
            top + radius + radius * a.sin(),
        ));
    }
    points.push(egui::pos2(right, body.top()));
    painter.add(egui::Shape::line(points, stroke));
    painter.rect_filled(body, 2.0, color);
    painter.circle_filled(body.center(), 1.4 * u, ui.visuals().panel_fill);
    response.clicked()
}

// Outline icons in one color with a label; the tooltip names the command.
fn tool(
    ui: &mut egui::Ui,
    icon: &str,
    color: Color32,
    size: f32,
    tip: &str,
    enabled: bool,
) -> bool {
    let key = egui::Id::NULL.with("toolbar labels");
    let labels: bool = ui.ctx().data(|d| d.get_temp(key)).unwrap_or(false);
    let on: bool = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL.with("toolbar active")))
        .unwrap_or_default();
    let active = on == (tip == "New Local Terminal") && on;
    // The picked icon style (colored, glossy) is used only when asked for.
    let own: bool = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL.with("toolbar own icons")))
        .unwrap_or(false);
    let word = if labels {
        match tip {
            "New Local Terminal" => "Terminal",
            "Quick Connect…" => "Quick",
            "Connect selected session" => "Play",
            "Reconnect" => "Refresh",
            "Disconnect" => "Stop",
            "Open SFTP" => "Folder",
            "Lock (Ctrl+Shift+L)" => "Lock",
            "Modern Hub" => "Hub",
            "Global Options" => "Settings",
            "Key generator" => "Key",
            _ => "",
        }
    } else {
        ""
    };
    let word = if word.is_empty() {
        String::new()
    } else {
        crate::lang::tr(word).to_string()
    };
    let icons: crate::iconset::MenuIcons = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL))
        .unwrap_or_default();
    let lookup = match tip {
        "Global Options" => "Global Options…",
        "Lock (Ctrl+Shift+L)" => "Lock xTemir",
        other => other,
    };
    let picture = own
        .then(|| crate::iconset::icon(ui, &icons, lookup, enabled))
        .flatten();
    let text_color = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    };
    let font = egui::FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(word.clone(), font, text_color);
    let isize = if picture.is_some() {
        size.max(16.0)
    } else {
        16.0
    };
    let pad = 9.0;
    let gap = if word.is_empty() { 0.0 } else { 7.0 };
    let width = pad * 2.0 + isize + gap + galley.size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click());
    let response = if enabled {
        response
    } else {
        response.on_disabled_hover_text("")
    };
    if ui.is_rect_visible(rect) {
        let hover = enabled && response.hovered();
        let fill = if active {
            ui.visuals().widgets.hovered.weak_bg_fill
        } else if hover {
            ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(
                if response.is_pointer_button_down_on() {
                    1.0
                } else {
                    0.6
                },
            )
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let center = egui::pos2(rect.left() + pad + isize / 2.0, rect.center().y);
        match picture {
            Some(image) => {
                let r = egui::Rect::from_center_size(center, egui::Vec2::splat(isize));
                image.paint_at(ui, r);
            }
            None => outline_icon(ui.painter(), center, tip, text_color),
        }
        if !word.is_empty() {
            ui.painter().galley(
                egui::pos2(
                    rect.left() + pad + isize + gap,
                    rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                text_color,
            );
        }
        if hover {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    let _ = (icon, color, size);
    response.on_hover_text(crate::lang::tr(tip)).clicked()
}

/// The small arrow that folds the toolbar away, or brings it back.
fn fold_button(ui: &mut egui::Ui, hide: bool, tip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
    let response = response.on_hover_text(crate::lang::tr(tip));
    let color = if response.hovered() {
        let fill = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(rect, 3.0, fill);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.visuals().strong_text_color()
    } else {
        theme::current().weak_text
    };
    let d = if hide { -1.0 } else { 1.0 };
    let c = rect.center();
    let points = vec![
        c + egui::vec2(-4.0, -2.0 * d),
        c + egui::vec2(0.0, 2.0 * d),
        c + egui::vec2(4.0, -2.0 * d),
    ];
    ui.painter()
        .add(egui::Shape::line(points, egui::Stroke::new(1.6, color)));
    response.clicked()
}

/// `HH:MM` as hour and minute, when it is a time of day.
fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

#[allow(clippy::large_enum_variant)]
pub enum Action {
    /// The RDP bar saved a speed profile for the host of this session.
    SaveRdp(Session, crate::rdpbar::RdpProfile),
    /// Hide everything behind the master password.
    Lock,
    /// Type the sudo password of the active tab from KeePass.
    SendSudo,
    Pane(PaneCmd),
    Connect(Vec<Session>),
    Files(Session),
    /// Serve the files of the active SFTP tab through sudo (or not), then
    /// send the request that was refused.
    SftpSudo(
        Option<zeroize::Zeroizing<String>>,
        Vec<crate::files::session::Request>,
    ),
    New(String),
    Edit(usize),
    Duplicate(usize),
    Favorite(usize),
    Delete(Vec<usize>),
    /// Sessions to move into the folder `String` (`""` is the root).
    Move(Vec<usize>, String),
    /// New folder under a parent, optionally taking sessions with it.
    NewFolder(String, Vec<usize>),
    EditFolder(String),
    /// One KeePass login for all sessions of a group.
    GroupLogin(String),
    GroupGateway(String),
    DeleteFolder(String),
    QuickConnect,
    Dashboard,
    /// Opens the Modern Hub tab.
    Hub,
    /// The Status button: show or hide the banner of this tab.
    Status,
    /// Settings of the status banner changed.
    StatusSaved,
    /// Restart the status reader.
    StatusRefresh,
    Import,
    LocalTerminal,
    ImportSshConfig,
    ImportOld,
    SendSnippet(crate::settings::Snippet),
    /// `None`: a new one.
    EditSnippet(Option<(crate::snippets::Origin, usize)>),
    DeleteSnippet(crate::snippets::Origin, usize),
    SnippetToGlobal(usize),
    ToggleSnippets,
    CloseTab(u64),
    CloseTabs(Vec<u64>),
    DuplicateTab(u64),
    TogglePin(u64),
    ReopenTab,
    /// Connects a tab of the last time.
    WakeTab(u64),
    Reconnect,
    /// Asks for a new name for a tab.
    Rename(u64),
    /// Opens the properties of the session of a tab.
    SessionSettings(u64),
    /// Shows what the active tab printed while connecting.
    ShowLog(u64),
    CopyLog(u64),
    /// Asks for the colours of a tab, a session or a group.
    SetColor(ColorTarget),
    /// A ready colour (or none) for the session of a tab.
    QuickColor(u64, Option<Color32>),
    /// A dragged tab is put before another one (`None`: at the end).
    MoveTab(u64, Option<u64>),
    /// Moves the tab bar to a side of the window.
    TabBar(Side),
    /// Opens the "Run on hosts" window with these sessions ticked.
    ScriptOnHosts(Vec<Session>),
    /// Starts the script of that window on these sessions.
    RunOnHosts(Vec<Session>),
    Disconnect,
    /// Closes the connection of one tab.
    DisconnectTab(u64),
    /// Closes the connections of every tab of these sessions.
    DisconnectSessions(Vec<usize>),
    /// Asks for a tag to add to a session.
    AddTag(usize),
    Options(Page),
    SkipIdentical(bool),
    QueuePanel(bool),
    SftpColumns(bool, bool),
    /// Make a key and put it on the server of this session.
    InstallKey(usize),
    SpeedLimit(u32),
    GraphMinutes(u32),
    /// The cipher choice of the active tab's session (key of `ssh::CIPHERS`).
    SetCipher(String),
    /// A TERM type chosen in the status bar for the session of the active tab.
    SetTerm(String),
    /// Allow the legacy algorithms the server offers, for this host, and reconnect.
    AllowLegacy(u64),
    /// The favorite folders of a server (`user@host:port`).
    Bookmarks(String, Vec<String>),
    StartAt(String),
    LockKeePass,
    ToggleManager,
    PinManager,
    ToggleToolbar,
    About,
    Quit,
}

/// What a "Set Color" dialog changes.
#[derive(Clone, Debug)]
pub enum ColorTarget {
    /// The session of an open tab (saved into it when it is a saved session).
    Tab(u64),
    Session(usize),
    Group(String),
}

struct Locked {
    envelope: Envelope,
    password: Zeroizing<String>,
    error: String,
    reveal: crate::reveal::Reveal,
}

pub struct App {
    /// The place of the remote desktop bar changed and is not saved yet.
    rdp_bar_unsaved: bool,
    /// A remote desktop fills the screen; what the window was before.
    rdp_full: bool,
    was_fullscreen: bool,
    pub store: Store,
    pub path: PathBuf,
    /// Set when a master password is in use.
    pub vault: Option<Vault>,
    /// The master password, kept while the program runs so that it can also
    /// open the KeePass database.
    pub master: Option<Zeroizing<String>>,
    master_tried: bool,
    locked: Option<Locked>,
    /// Set while the screen is locked (see `lock_screen`).
    pub screen_lock: Option<ScreenLock>,
    last_input: std::time::Instant,
    /// The password database, while unlocked.
    pub keepass: Option<KeePass>,
    /// Saving is disabled if the file exists but could not be read.
    read_only: bool,
    pub settings: Settings,
    pub settings_path: PathBuf,
    /// Look of the Sessions panel, from `sessions_theme.toml`.
    pub sessions_theme: crate::sessions::theme::Live,
    pub plugins: Vec<crate::plugin::Plugin>,
    /// Colours of the tab bar (tabs_theme.toml) and a problem reading them.
    pub tab_theme: crate::tabs::style::TabColors,
    pub tab_theme_problem: Option<String>,
    pub plugin_problems: Vec<String>,
    /// The login script for the tab that is about to be opened.
    pub pending_script: Option<crate::script::LoginScript>,
    /// Values typed for login scripts earlier in this run (no secrets).
    pub script_last: std::collections::HashMap<String, String>,
    pub fonts: Option<SystemFonts>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    pub selected: BTreeSet<usize>,
    /// Start of a Shift+click range.
    pub anchor: Option<usize>,
    /// Sessions in the order they are shown in the tree.
    pub order: Vec<usize>,
    pub filter: String,
    /// Sessions panel: only sessions with this tag.
    pub tag_filter: Option<String>,
    pub(crate) show_manager: bool,
    /// Closed tabs that can be opened again, the last one at the end.
    pub(crate) closed_tabs: Vec<crate::tabs::Closed>,
    /// Where the tab that is being opened goes, when it stands for an earlier one.
    pub(crate) landing: Option<crate::tabs::Landing>,
    pub(crate) restore: crate::tabs::restore::Restore,
    pub dash: crate::dashboard::DashState,
    pub hub: crate::sessions::hub::HubState,
    /// The server status banner: theme, open tabs, the running reader.
    pub status: crate::status::State,
    /// Sessions panel: only sessions of this protocol label (`SSH`, `RDP`, ...).
    pub proto_filter: Option<String>,
    /// Sessions panel: only favorites.
    pub fav_only: bool,
    /// "Collapse all" / "Expand all" of the Sessions panel: the choice and how many frames it lasts.
    pub collapse_cmd: Option<(bool, u8)>,
    pub groups_folded: bool,
    /// The chosen tab of the coloured groups: all, favorites or recent hosts.
    pub sessions_tab: crate::sessions::Tab,
    pub dialog: Option<Dialog>,
    pub snip: crate::snippets_panel::PanelState,
    /// The "Run on hosts" window, while it is open or still working.
    pub host_run: Option<crate::hostrun::HostRun>,
    /// A running check for a newer version.
    update_rx: Option<std::sync::mpsc::Receiver<Result<Option<Release>, String>>>,
    /// The key being put on a server: the session and the result.
    key_job: Option<(usize, std::sync::mpsc::Receiver<Result<(), String>>)>,
    update_last: std::time::Instant,
    update_note: String,
    pub update_available: Option<Release>,
    /// Sessions files with hosts found elsewhere while this list is empty.
    pub recover: Vec<crate::recover::Candidate>,
    recover_checked: bool,
    /// The moved config folder from Settings > Paths is missing.
    pub moved_missing: Option<std::path::PathBuf>,
    update_hidden: bool,
    pub focus_terminal: bool,
    /// Set after the pane prefix key (like Ctrl+B of tmux): the next key is a command.
    pub prefix_until: Option<std::time::Instant>,
    pub quit_confirmed: bool,
    /// Backup & Restore: the schedule and the running backup.
    pub backups: crate::backups::Backups,
    /// The icon in the Windows tray.
    tray: Option<crate::tray::Tray>,
    /// "Quit" of the tray menu was chosen: the window really closes.
    quit_from_tray: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Ctrl+Minus and friends belong to the remote shell.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // For the RDP diagnostics: which OpenGL is drawing (a software one is slow).
        if let Some(gl) = cc.gl.as_ref() {
            use eframe::glow::HasContext;
            // SAFETY: plain string queries on the context eframe just made.
            let (renderer, version) = unsafe {
                (
                    gl.get_parameter_string(eframe::glow::RENDERER),
                    gl.get_parameter_string(eframe::glow::VERSION),
                )
            };
            crate::frames::log(&format!(
                "OpenGL: {renderer} ({version}), xTemir {}",
                env!("CARGO_PKG_VERSION")
            ));
        }
        let path = Store::default_path();
        let settings_path = Settings::path_for(&path);
        let mut app = Self {
            store: Store::default(),
            vault: None,
            master: None,
            master_tried: false,
            locked: None,
            screen_lock: None,
            last_input: std::time::Instant::now(),
            keepass: None,
            key_job: None,
            read_only: false,
            settings: {
                let mut loaded = Settings::load(&settings_path);
                if crate::plugin::take_autoenable(
                    &crate::plugin::dir_of(&settings_path),
                    &mut loaded.plugins_enabled,
                ) {
                    let _ = loaded.save(&settings_path);
                }
                if loaded.sessions_look.start_folded {
                    loaded.sidebar_pinned = false;
                }
                loaded
            },
            sessions_theme: crate::sessions::theme::Live::load(
                settings_path.parent().unwrap_or(std::path::Path::new("")),
            ),
            status: crate::status::State::new(
                settings_path.parent().unwrap_or(std::path::Path::new("")),
            ),
            backups: crate::backups::Backups::new(
                settings_path.parent().unwrap_or(std::path::Path::new("")),
            ),
            settings_path,
            plugins: Vec::new(),
            tab_theme: Default::default(),
            tab_theme_problem: None,
            plugin_problems: Vec::new(),
            pending_script: None,
            script_last: std::collections::HashMap::new(),
            fonts: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            selected: BTreeSet::new(),
            anchor: None,
            order: Vec::new(),
            filter: String::new(),
            tag_filter: None,
            show_manager: true,
            closed_tabs: Vec::new(),
            landing: None,
            restore: Default::default(),
            dash: Default::default(),
            hub: Default::default(),
            proto_filter: None,
            fav_only: false,
            collapse_cmd: None,
            groups_folded: false,
            sessions_tab: Default::default(),
            dialog: None,
            snip: Default::default(),
            host_run: None,
            update_rx: None,
            update_last: std::time::Instant::now(),
            update_note: String::new(),
            update_available: None,
            recover: Vec::new(),
            recover_checked: false,
            moved_missing: Store::missing_moved_dir(),
            update_hidden: false,
            focus_terminal: false,
            rdp_bar_unsaved: false,
            rdp_full: false,
            was_fullscreen: false,
            prefix_until: None,
            quit_confirmed: false,
            tray: None,
            quit_from_tray: false,
            path,
        };
        app.reload_plugins();
        app.reload_tab_theme();
        match Store::load(&app.path) {
            Ok(Loaded::Plain(store)) => app.store = store,
            Ok(Loaded::Locked(envelope)) => {
                app.locked = Some(Locked {
                    envelope,
                    password: Zeroizing::default(),
                    error: String::new(),
                    reveal: Default::default(),
                });
            }
            Err(e) => {
                app.read_only = true;
                app.dialog = Some(Dialog::Message(format!(
                    "{e:#}\n\nChanges will not be saved until the file is fixed."
                )));
            }
        }
        if !app.settings.master_offered
            && app.dialog.is_none()
            && app.locked.is_none()
            && !app.path.exists()
        {
            app.dialog = Some(Dialog::FirstRun {
                new: Zeroizing::default(),
                repeat: Zeroizing::default(),
                error: String::new(),
            });
        }
        if app.settings.check_updates {
            app.start_update_check(&cc.egui_ctx);
        }
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let _ = theme::load_custom(&theme::dir_of(&app.path));
        let _ = crate::lang::select(&app.settings.language, &crate::lang::dir_of(&app.path));
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win) = handle.as_raw()
            {
                crate::embed::set_parent(win.hwnd.get());
            }
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win) = handle.as_raw()
                && let Some((rgba, size)) = crate::tray::icon_rgba()
            {
                app.tray = crate::tray::start(&cc.egui_ctx, win.hwnd.get(), rgba, size);
            }
        }
        app.apply_theme(&cc.egui_ctx);
        app.apply_font(&cc.egui_ctx);
        // The list of installed fonts is only needed in the options.
        app.fonts = None;
        app
    }

    pub fn apply_theme(&self, ctx: &egui::Context) {
        theme::apply(ctx, &self.settings);
    }

    /// The fonts the user imported.
    pub fn fonts_dir(&self) -> std::path::PathBuf {
        self.path.with_file_name("fonts")
    }

    pub fn apply_font(&mut self, ctx: &egui::Context) {
        let own = self.fonts_dir();
        self.fonts
            .get_or_insert_with(|| SystemFonts::load(&own))
            .apply(ctx, &self.settings.font);
    }

    pub fn save(&mut self) {
        if self.read_only {
            return;
        }
        if let Err(e) = self.store.save(&self.path, self.vault.as_ref()) {
            self.dialog = Some(Dialog::Message(format!("Cannot save: {e:#}")));
        }
    }

    pub fn can_save(&self) -> bool {
        !self.read_only
    }

    /// Copies the configuration folder (sessions, settings, plugins, themes)
    /// to `dir` and switches to it. The old folder stays as it was. With
    /// `reset` the pointer is removed, so the default folder is used again.
    pub fn move_config(
        &mut self,
        dir: &std::path::Path,
        replace: bool,
        reset: bool,
    ) -> anyhow::Result<String> {
        use anyhow::bail;
        if !self.can_save() {
            bail!("The sessions file could not be read.");
        }
        if crate::config::Store::env_override() {
            bail!("XTEMIR_CONFIG is set; it decides the place.");
        }
        let old = self
            .path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        // The files on disk must be current before they are copied.
        self.store.save(&self.path, self.vault.as_ref())?;
        self.settings.save(&self.settings_path)?;
        // Only the files xTemir owns are moved, never "everything in the folder".
        let files = crate::relocate::plan(&old);
        if files.is_empty() {
            bail!("No xTemir files were found in {}.", old.display());
        }
        let report = crate::relocate::copy_files(&old, dir, &files, replace)?;
        let default_dir = crate::config::Store::default_dir();
        if let Some(default_dir) = &default_dir {
            // The log and the Undo record: which file went from where to where.
            let moved = crate::relocate::Moved {
                time: crate::relocate::now(),
                from: old.clone(),
                to: dir.to_path_buf(),
                files: files.iter().map(|i| i.rel.clone()).collect(),
                backup: report.backup.clone(),
            };
            crate::relocate::record(default_dir, &moved)?;
        }
        let back_home = reset || default_dir.as_deref() == Some(dir);
        if let Some(default_dir) = &default_dir {
            crate::relocate::write_pointer(default_dir, (!back_home).then_some(dir))?;
        }
        self.path = dir.join("sessions.json");
        self.settings_path = crate::settings::Settings::path_for(&self.path);
        let mut text = format!(
            "Moved to {} ({} files). The old folder is kept.",
            dir.display(),
            report.copied
        );
        self.follow_move(&old, dir);
        self.open_keepass_with_master();
        if let Some(backup) = report.backup {
            text.push_str(&format!(" Replaced files saved in {}.", backup.display()));
        }
        text.push_str(" Restart xTemir to load plugins and themes from the new place.");
        Ok(text)
    }

    /// Closes the window without questions, past the tray too.
    pub fn quit_now(&mut self, ctx: &egui::Context) {
        self.quit_confirmed = true;
        self.quit_from_tray = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// The saved paths of files that were moved from `old` to `new`.
    fn follow_move(&mut self, old: &std::path::Path, new: &std::path::Path) {
        let (keepass, keys) =
            crate::relocate::rebase_all(&mut self.settings, &mut self.store, old, new);
        if keepass {
            self.keepass = None;
            self.master_tried = false;
        }
        if keys {
            self.save();
        }
        self.save_settings();
    }

    /// Undoes the last move of the configuration folder: the files are copied
    /// back to the old place (files there are saved first). Nothing is deleted.
    pub fn undo_move_config(&mut self) -> anyhow::Result<String> {
        use anyhow::bail;
        if !self.can_save() {
            bail!("The sessions file could not be read.");
        }
        let Some(default_dir) = crate::config::Store::default_dir() else {
            bail!("There is no default folder.");
        };
        self.store.save(&self.path, self.vault.as_ref())?;
        self.settings.save(&self.settings_path)?;
        let (moved, report) = crate::relocate::undo(&default_dir)?;
        let back_home = default_dir == moved.from;
        crate::relocate::write_pointer(&default_dir, (!back_home).then_some(moved.from.as_path()))?;
        self.path = moved.from.join("sessions.json");
        self.settings_path = crate::settings::Settings::path_for(&self.path);
        self.follow_move(&moved.to, &moved.from);
        self.open_keepass_with_master();
        let mut text = format!(
            "Back in {} ({} files). {} is kept.",
            moved.from.display(),
            report.copied,
            moved.to.display()
        );
        if let Some(backup) = report.backup {
            text.push_str(&format!(" Replaced files saved in {}.", backup.display()));
        }
        text.push_str(" Restart xTemir to load plugins and themes from this place.");
        Ok(text)
    }

    /// Copies the KeePass database into `dir` and uses it from there.
    pub fn move_passwords(
        &mut self,
        dir: &std::path::Path,
        replace: bool,
    ) -> anyhow::Result<String> {
        let from = std::path::PathBuf::from(&self.settings.keepass_database);
        let Some(name) = from.file_name() else {
            anyhow::bail!("No database is set.");
        };
        let to = dir.join(name);
        let report = crate::relocate::copy_file(&from, &to, replace)?;
        self.settings.keepass_database = to.display().to_string();
        self.keepass = None;
        self.master_tried = false;
        self.save_settings();
        self.open_keepass_with_master();
        let mut text = format!(
            "The database was copied to {}. The old file is kept.",
            to.display()
        );
        if let Some(backup) = report.backup {
            text.push_str(&format!(" Replaced file saved in {}.", backup.display()));
        }
        Ok(text)
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            self.dialog = Some(Dialog::Message(format!("Cannot save settings: {e:#}")));
        }
    }

    /// Opens the database quietly after the master password was entered: with
    /// the database password kept in the encrypted file, else with the master
    /// password itself.
    fn open_keepass_with_master(&mut self) {
        if self.keepass.is_some()
            || self.master_tried
            || !self.settings.master_opens_keepass
            || self.settings.keepass_database.is_empty()
        {
            return;
        }
        let Some(master) = &self.master else {
            return;
        };
        self.master_tried = true;
        let path = std::path::Path::new(&self.settings.keepass_database);
        if !path.is_file() {
            return;
        }
        let key_file = &self.settings.keepass_key_file;
        let remembered = Zeroizing::new(self.store.keepass_password.clone());
        let opened = (!remembered.is_empty())
            .then(|| KeePass::open(path, &remembered, key_file).ok())
            .flatten()
            .or_else(|| KeePass::open(path, master, key_file).ok());
        if let Some(keepass) = opened {
            self.keepass = Some(keepass);
        }
    }

    /// Keeps the database password in the encrypted sessions file (or forgets
    /// it). Only possible with a master password.
    pub fn remember_keepass_password(&mut self, on: bool) {
        let password = match (&self.keepass, on, self.vault.is_some()) {
            (Some(keepass), true, true) => keepass.database_password().to_string(),
            _ => String::new(),
        };
        if self.store.keepass_password != password {
            self.store.keepass_password = password;
            self.save();
        }
    }

    /// After a manual unlock: a remembered password follows a changed one.
    pub fn keepass_unlocked(&mut self) {
        crate::audit::log("keepass unlocked", "");
        if self.settings.master_opens_keepass && self.vault.is_some() {
            self.remember_keepass_password(true);
        }
    }

    pub fn update_busy(&self) -> bool {
        self.update_rx.is_some()
    }

    /// What the last check found, for the options page.
    pub fn update_status(&self) -> String {
        match &self.update_available {
            Some(r) => format!("Version {} is available.", r.version),
            None => self.update_note.clone(),
        }
    }

    /// Background tabs must keep receiving transfer results.
    fn poll_files(&mut self) {
        for tab in &mut self.tabs {
            if let Content::Files(files) = &mut tab.content {
                files.poll();
            }
        }
    }

    /// Sends the anti-idle character to the tabs that ask for it.
    fn anti_idle(&mut self, ctx: &egui::Context) {
        let wait = std::time::Duration::from_secs(u64::from(self.settings.anti_idle_secs.max(5)));
        let bytes = unescape(&self.settings.anti_idle_text);
        let mut any = false;
        for tab in &self.tabs {
            if !tab.session.anti_idle {
                continue;
            }
            let mut keep = |t: &Terminal| {
                if t.is_running() {
                    any = true;
                    if t.quiet_for() >= wait && !bytes.is_empty() {
                        t.send(bytes.clone());
                    }
                }
            };
            match &tab.content {
                Content::Shell {
                    terminal: Ok(t), ..
                } => keep(t),
                Content::Split(panes) => panes.each(|pane| {
                    if let Ok(t) = &pane.terminal {
                        keep(t);
                    }
                }),
                _ => {}
            }
        }
        if any {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    /// Connects a tab again when its ssh was cut off (exit code 255).
    fn auto_reconnect(&mut self, ctx: &egui::Context) {
        if !self.settings.auto_reconnect {
            return;
        }
        let now = std::time::Instant::now();
        let mut due = None;
        let mut waiting = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let Content::Shell {
                terminal: Ok(t), ..
            } = &tab.content
            else {
                tab.retry_at = None;
                continue;
            };
            if !tab.session.is_ssh() {
                // A remote desktop: the plugin tells when the network broke.
                let Some(f) = t.pid().and_then(crate::frames::get) else {
                    continue;
                };
                if let Some(up) = f.connected_for() {
                    if up >= AUTO_MIN_AGE {
                        tab.held = true;
                    }
                    if up > std::time::Duration::from_secs(60) {
                        tab.retries = 0;
                    }
                    tab.retry_at = None;
                } else if f.lost() && tab.held && tab.retries < AUTO_TRIES {
                    match tab.retry_at {
                        None => {
                            tab.retry_at = Some(now + AUTO_WAIT);
                            waiting = true;
                        }
                        Some(at) if at <= now => due = due.or(Some(i)),
                        Some(_) => waiting = true,
                    }
                } else if !f.lost() {
                    tab.retry_at = None;
                }
                continue;
            }
            let ended = t.ended_by_server();
            match t.exit_code() {
                None if ended => match tab.retry_at {
                    // A login that never held (cancelled or wrong password) is not retried.
                    None if tab.retries < AUTO_TRIES && tab.held => {
                        tab.retry_at = Some(now + AUTO_WAIT);
                        waiting = true;
                    }
                    Some(at) if at <= now => due = due.or(Some(i)),
                    Some(_) => waiting = true,
                    None => {}
                },
                None => {
                    if t.age() >= AUTO_MIN_AGE {
                        tab.held = true;
                    }
                    if t.age() > std::time::Duration::from_secs(60) {
                        tab.retries = 0;
                    }
                    tab.retry_at = None;
                }
                Some(255) => match tab.retry_at {
                    None if tab.retries < AUTO_TRIES && tab.held => {
                        tab.retry_at = Some(now + AUTO_WAIT);
                        waiting = true;
                    }
                    Some(at) if at <= now => due = due.or(Some(i)),
                    Some(_) => waiting = true,
                    None => {}
                },
                Some(_) => tab.retry_at = None,
            }
        }
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let Some(i) = due else {
            return;
        };
        let locked = self.needs_unlock(std::iter::once(&self.tabs[i].session));
        if self.dialog.is_some() || locked {
            // Nobody can answer a question now: ask again a little later.
            self.tabs[i].retry_at = Some(now + AUTO_WAIT);
            return;
        }
        self.tabs[i].retries += 1;
        self.tabs[i].retry_at = None;
        let before = self.active;
        self.active = i;
        self.run_now(Action::Reconnect, ctx);
        self.active = before.min(self.tabs.len().saturating_sub(1));
    }

    pub fn start_update_check(&mut self, ctx: &egui::Context) {
        if self.update_rx.is_none() {
            self.update_rx = Some(crate::update::check(ctx.clone()));
            self.update_last = std::time::Instant::now();
            self.update_note.clear();
        }
    }

    /// The result of putting a key on a server: the session then uses it.
    fn poll_key_job(&mut self) {
        let Some((i, rx)) = &self.key_job else {
            return;
        };
        let i = *i;
        let outcome = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("stopped".into()),
        };
        self.key_job = None;
        self.dialog = Some(Dialog::Message(match outcome {
            Ok(()) => {
                let path = crate::keyinstall::key_path().display().to_string();
                if let Some(s) = self.store.sessions.get_mut(i) {
                    if s.identity_file.is_empty() {
                        s.identity_file = path.clone();
                    }
                    self.save();
                }
                format!("The key {path} is on the server now, and the session uses it.")
            }
            Err(e) => format!("The key could not be put on the server: {e}"),
        }));
    }

    fn poll_update(&mut self) {
        let Some(rx) = &self.update_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.update_rx = None;
                match result {
                    Ok(Some(release)) => {
                        self.update_hidden = false;
                        self.update_available = Some(release);
                    }
                    Ok(None) => {
                        self.update_note = format!(
                            "xTemir {} is the latest version.",
                            env!("CARGO_PKG_VERSION")
                        );
                    }
                    // A silent check shows nothing on screen, but Options →
                    // Updates tells why it failed.
                    Err(e) => self.update_note = format!("The check failed. {e}"),
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.update_rx = None,
        }
    }

    /// A strip under the toolbar when the list is empty but a sessions file
    /// with hosts exists elsewhere (old folder, backup, default folder), or
    /// when the folder chosen in Settings > Paths is gone.
    fn recover_banner(&mut self, ui: &mut egui::Ui) {
        if !self.recover_checked && self.locked.is_none() && !self.read_only {
            self.recover_checked = true;
            let found = crate::recover::find(&self.path, &crate::recover::default_dirs());
            if self.store.sessions.is_empty() {
                self.recover = found;
            } else if let Some(old) = crate::oldimport::old_dir(&self.path) {
                // Hosts exist here, but the old tabterm folder may hold more
                // (hosts, gateways and other servers): offer to merge them.
                let found = found
                    .into_iter()
                    .filter(|c| c.path.parent() == Some(old.as_path()))
                    .collect();
                self.recover = crate::recover::only_new(found, &self.store, &self.settings);
            }
        }
        if self.recover.is_empty() && self.moved_missing.is_none() {
            return;
        }
        let accent = ui.visuals().warn_fg_color;
        let mut import = None;
        let mut dismiss = false;
        egui::Panel::top("recover")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill.lerp_to_gamma(accent, 0.2))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(dir) = &self.moved_missing {
                        ui.label(format!(
                            "{} {}",
                            crate::lang::tr("The folder chosen in Paths was not found:"),
                            dir.display()
                        ));
                    }
                    if let Some(best) = self.recover.first() {
                        let mut text = format!(
                            "{} {} ({} {}",
                            crate::lang::tr("Old sessions found:"),
                            best.path.display(),
                            best.sessions,
                            crate::lang::tr("hosts")
                        );
                        if best.servers > 0 {
                            text += &format!(", {} {}", best.servers, crate::lang::tr("servers"));
                        }
                        ui.label(text + ")");
                        if ui.button(crate::lang::tr("Import")).clicked() {
                            import = Some(best.clone());
                        }
                    }
                    if ui.button("×").clicked() {
                        dismiss = true;
                    }
                });
            });
        let old_folder = import
            .as_ref()
            .and_then(|c| c.path.parent())
            .and_then(|p| crate::oldimport::old_dir(&self.path).filter(|o| o == p));
        if let Some(old) = old_folder {
            // The old tabterm folder: merge hosts, servers and missing plugins
            // without replacing anything.
            let new_dir = self.path.parent().unwrap_or(std::path::Path::new("."));
            let plan = crate::oldimport::plan(&old, new_dir);
            self.import_old(&plan, false, ui.ctx());
            self.recover.clear();
        } else if let Some(c) = import {
            let message = match crate::recover::merge(&c.path, &mut self.store) {
                Ok(n) => {
                    self.save();
                    self.recover.clear();
                    format!("Imported {n} session(s) from {}.", c.path.display())
                }
                Err(e) => format!("Import failed: {e:#}"),
            };
            self.dialog = Some(Dialog::Message(message));
        }
        if dismiss {
            self.recover.clear();
            self.moved_missing = None;
        }
    }

    /// A strip under the toolbar when a new version exists.
    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let Some(release) = self.update_available.clone() else {
            return;
        };
        if self.update_hidden {
            return;
        }
        let accent = ui.visuals().selection.bg_fill;
        egui::Panel::top("update")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill.lerp_to_gamma(accent, 0.18))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::lang::msg(&format!(
                        "A new version of xTemir is available: {} (you have {}).",
                        release.version,
                        env!("CARGO_PKG_VERSION")
                    )));
                    if ui.link(crate::lang::tr("Open download page")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(release.url));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame(false)).clicked() {
                            self.update_hidden = true;
                        }
                    });
                });
            });
    }

    pub fn lock_keepass(&mut self) {
        crate::audit::log("keepass locked", "");
        self.keepass = None;
        // Locked on purpose: do not open it again by itself.
        self.master_tried = true;
    }

    /// Takes the new master password (or none) for later use.
    pub fn set_master(&mut self, password: Option<&str>) {
        crate::audit::log(
            "master password",
            if password.is_some() { "set" } else { "removed" },
        );
        self.master = password.map(|p| Zeroizing::new(p.to_string()));
        if password.is_none() {
            self.store.keepass_password.clear();
        }
        self.master_tried = false;
    }

    /// First-run: encrypts the sessions file with a new master password.
    pub fn create_master(&mut self, password: &str) -> anyhow::Result<()> {
        let vault = Vault::create(password)?;
        self.store.save(&self.path, Some(&vault))?;
        self.vault = Some(vault);
        self.set_master(Some(password));
        self.auto_keepass(password);
        Ok(())
    }

    /// With a new master password the KeePass database is made at once, with
    /// the same password (or an existing one at the default place is opened).
    /// Failing here is harmless: it can be set up in Options > Credentials.
    pub fn auto_keepass(&mut self, password: &str) {
        self.settings.master_opens_keepass = true;
        if self.settings.keepass_database.trim().is_empty() {
            let dir = self
                .path
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_default();
            let file = dir.join("passwords.kdbx");
            let opened = if file.exists() {
                KeePass::open(&file, password, "")
            } else {
                KeePass::create(&file, password)
            };
            if let Ok(keepass) = opened {
                self.keepass = Some(keepass);
                self.settings.keepass_database = file.display().to_string();
            }
        }
        self.save_settings();
        self.remember_keepass_password(true);
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// The saved passwords of a session (and of its proxy), ready for the
    /// helpers of `ssh` to collect.
    pub(crate) fn offer(&mut self, session: &Session) -> Option<Offer> {
        self.offer_with_code_tries(session, 3)
    }

    /// Like `offer`, with a limit on how often the one time code is given out.
    pub(crate) fn offer_with_code_tries(&mut self, session: &Session, tries: u8) -> Option<Offer> {
        let proxy = proxy::find(&self.settings.proxies, session).ok().flatten();
        let proxy_entry = proxy
            .filter(|p| !p.user.is_empty())
            .map(|p| p.keepass_entry.clone())
            .unwrap_or_default();
        // A typed password may be saved when the database is open and writable.
        let can_save = session.is_ssh()
            && session.keepass_entry.is_empty()
            && self.keepass.as_ref().is_some_and(|k| k.writable())
            && self.saved_index(session).is_some();
        if session.keepass_entry.is_empty() && proxy_entry.is_empty() && !can_save {
            return None;
        }
        let keepass = self.keepass.as_mut()?;
        // Pick up a password changed in KeePassXC; else use what we have.
        let _ = keepass.refresh();
        let otp = if session.totp && !session.keepass_entry.is_empty() {
            keepass.otp(&session.keepass_entry)
        } else {
            None
        };
        let mut get = |id: &str, what: &str| -> Option<Zeroizing<String>> {
            if id.is_empty() {
                return None;
            }
            let found = keepass.password(id);
            if found.is_none() {
                self.dialog = Some(Dialog::Message(format!(
                    "The KeePass entry of {what} no longer exists. Choose another one."
                )));
            }
            found
        };
        let password = get(&session.keepass_entry, &format!("\"{}\"", session.name));
        let proxy_password = get(&proxy_entry, "the proxy");
        Offer::with_code_tries(session, password, proxy_password, otp, can_save, tries).ok()
    }

    /// Types the sudo password into the active terminal, only when a
    /// password prompt is on the cursor line. A "sudo" custom field of the
    /// KeePass entry wins over the login password. Never logged or copied.
    fn send_sudo(&mut self) {
        let msg = |s: &str| Dialog::Message(crate::lang::tr(s));
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let entry = tab.session.password_entry().to_string();
        let kind = tab.session.escalation.clone();
        let Some(t) = tab.content.terminal() else {
            return;
        };
        if !crate::escalate::is_prompt(&kind, &tab.session.escalation_prompt, &t.prompt_line()) {
            self.dialog = Some(msg(
                "No password prompt is shown. Type the command first, then use this item when it asks for the password.",
            ));
            return;
        }
        let Some(keepass) = self.keepass.as_ref() else {
            self.dialog = Some(msg("KeePass is not open."));
            return;
        };
        let password = (!entry.is_empty())
            .then(|| {
                keepass
                    .custom(&entry, crate::escalate::field(&kind))
                    .or_else(|| keepass.password(&entry))
            })
            .flatten();
        let Some(password) = password else {
            self.dialog = Some(msg("This session has no KeePass entry with a password."));
            return;
        };
        let mut bytes = password.as_bytes().to_vec();
        bytes.push(b'\r');
        t.send(bytes);
        crate::audit::log("password entered for escalation", "");
    }

    /// Saves passwords that were typed in the prompt window with "Save
    /// password" ticked, and links the session to the new KeePass entry.
    fn save_typed_passwords(&mut self) {
        for saved in crate::offer::take_saved() {
            let Some(i) =
                self.store.sessions.iter().position(|s| {
                    s.name == saved.name && s.host == saved.host && s.user == saved.user
                })
            else {
                continue;
            };
            let mut session = self.store.sessions[i].clone();
            if !session.keepass_entry.is_empty() {
                continue;
            }
            match self.save_password(&mut session, &saved.password) {
                Ok(()) => {
                    let entry = session.keepass_entry.clone();
                    self.store.sessions[i].keepass_entry.clone_from(&entry);
                    for tab in &mut self.tabs {
                        if tab.session.name == saved.name && tab.session.host == saved.host {
                            tab.session.keepass_entry.clone_from(&entry);
                        }
                    }
                    self.save();
                }
                Err(e) => {
                    self.dialog = Some(Dialog::Message(format!("Cannot save the password: {e:#}")));
                }
            }
        }
    }

    fn needs_unlock<'a>(&self, mut sessions: impl Iterator<Item = &'a Session>) -> bool {
        self.keepass.is_none()
            && !self.settings.keepass_database.is_empty()
            && sessions.any(|s| {
                !s.keepass_entry.is_empty()
                    || (!s.script_entry.is_empty() && !s.login_script.is_empty())
                    || self.gateway_needs_keepass(s)
                    || proxy::find(&self.settings.proxies, s)
                        .ok()
                        .flatten()
                        .is_some_and(|p| !p.user.is_empty() && !p.keepass_entry.is_empty())
            })
    }

    /// A session that names a gateway that cannot be used (removed, or its
    /// plugin is missing or off). Says so, and the session must not connect
    /// directly instead.
    fn gateway_missing(&mut self, session: &Session) -> bool {
        if session.gateway.is_empty() || !session.is_ssh() || self.gateway_of(session).is_some() {
            return false;
        }
        self.dialog = Some(Dialog::GatewayMissing {
            session: session.name.clone(),
            gateway: session.gateway.clone(),
        });
        true
    }

    /// Whether the gateway of a session has a login kept in KeePass.
    fn gateway_needs_keepass(&self, session: &Session) -> bool {
        !session.gateway.is_empty()
            && self
                .settings
                .gateways
                .iter()
                .any(|g| g.name == session.gateway && !g.keepass_entry.is_empty())
    }

    /// The gateway of an SSH session and its plugin, when both exist and the
    /// plugin is switched on.
    pub(crate) fn gateway_of(&self, session: &Session) -> Option<(Gateway, crate::plugin::Plugin)> {
        if !session.is_ssh() || session.gateway.is_empty() {
            return None;
        }
        let gateway = self
            .settings
            .gateways
            .iter()
            .find(|g| g.name == session.gateway)?;
        let plugin = self
            .plugins
            .iter()
            .find(|p| p.manifest.protocol == gateway.plugin && p.is_gateway())
            .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol))?;
        Some((gateway.clone(), plugin.clone()))
    }

    /// The session as it is reached: through its gateway, when it has one.
    pub(crate) fn routed(&self, session: &Session) -> Session {
        let Some((gateway, _)) = self.gateway_of(session) else {
            return session.clone();
        };
        let mut routed = session.clone();
        routed.host = gateway.host;
        routed.port = gateway.port;
        routed.user = gateway.user;
        routed.keepass_entry = gateway.keepass_entry;
        routed.identity_file.clear();
        routed.jump_host.clear();
        routed.login_script.clear();
        routed.gateway.clear();
        routed.totp = gateway.totp;
        routed
    }

    /// The session for the file window: the gateway has its own address.
    pub(crate) fn routed_files(&self, session: &Session) -> Session {
        let Some((gateway, _)) = self.gateway_of(session) else {
            return session.clone();
        };
        let user = self.effective(session).map_or(String::new(), |s| s.user);
        let mut routed = self.routed(session);
        if !gateway.sftp_host.trim().is_empty() {
            routed.host = gateway.sftp_host;
        }
        routed.port = gateway.sftp_port;
        if !gateway.sftp_entry.is_empty() {
            routed.keepass_entry = gateway.sftp_entry;
        }
        routed.user = if gateway.sftp_user.trim().is_empty() {
            user
        } else {
            gateway
                .sftp_user
                .replace("{user}", &user)
                .replace("{target}", &session.host)
        };
        routed
    }

    /// The session as `ssh` should see it, with the program wide options.
    pub(crate) fn effective(&self, session: &Session) -> Result<Session, String> {
        let mut session = session.clone();
        // A shared login: the user name comes from the KeePass entry.
        if session.user.trim().is_empty()
            && !session.keepass_entry.is_empty()
            && let Some(keepass) = &self.keepass
            && let Some(found) = keepass
                .entries()
                .into_iter()
                .find(|e| e.id == session.keepass_entry)
        {
            session.user = found.user;
        }
        if session.user.trim().is_empty() && !self.settings.default_user.trim().is_empty() {
            session.user = self.settings.default_user.trim().to_string();
        }
        // Per host choice (Default / On / Off) over the global option; SSH and
        // SFTP are separate. After this both hold On or Off.
        let legacy_ssh = session.legacy_algorithms.resolve(self.settings.legacy_ssh);
        let legacy_sftp = session.legacy_sftp.resolve(self.settings.legacy_ssh);
        session.legacy_algorithms = if legacy_ssh { Legacy::On } else { Legacy::Off };
        session.legacy_sftp = if legacy_sftp { Legacy::On } else { Legacy::Off };
        let legacy_any = legacy_ssh || legacy_sftp;
        session.keepalive = self.settings.keepalive;
        if session.cipher.is_empty()
            && !legacy_any
            && !session.ssh_options.to_lowercase().contains("ciphers")
            && let Some(list) = self.settings.cipher_preference()
        {
            session.ssh_options.push_str(&format!("\nCiphers={list}"));
        }
        for (name, list) in [
            ("KexAlgorithms", self.settings.kex.list(&ssh::kex_names())),
            (
                "HostKeyAlgorithms",
                self.settings.hostkeys.list(&ssh::host_key_names()),
            ),
            ("RekeyLimit", self.settings.rekey_limit()),
        ] {
            // A legacy host takes its own lists first: ssh keeps the first value.
            let legacy_host = legacy_any && matches!(name, "KexAlgorithms" | "HostKeyAlgorithms");
            if let Some(list) = list
                && !legacy_host
                && !session
                    .ssh_options
                    .to_lowercase()
                    .contains(&name.to_lowercase())
            {
                session.ssh_options.push_str(&format!("\n{name}={list}"));
            }
        }
        if let Some(problem) = ssh::key_problem(&session.identity_file) {
            return Err(problem);
        }
        let proxy = proxy::find(&self.settings.proxies, &session).map_err(|e| format!("{e:#}"))?;
        if let Some(proxy) = proxy {
            session.proxy_command = proxy::command(proxy).map_err(|e| format!("{e:#}"))?;
        }
        Ok(session)
    }

    fn pane_command(&mut self, cmd: PaneCmd, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if matches!(tab.content, Content::Files(_)) {
            return;
        }
        let (id, session) = (tab.id, tab.session.clone());
        // A remote desktop (plugin) takes the whole tab: it is never split.
        if matches!(cmd, PaneCmd::Split(_))
            && !(session.is_ssh() || session.is_local() || session.is_serial())
        {
            return;
        }
        match cmd {
            PaneCmd::Split(side_by_side) => {
                // The new pane starts the same session again, like a new tmux shell.
                let Content::Shell {
                    terminal,
                    view,
                    _offer,
                } = self.shell(&session, ctx)
                else {
                    return;
                };
                let pane = Pane {
                    id: 0,
                    terminal,
                    view,
                    offer: _offer,
                };
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                if matches!(tab.content, Content::Shell { .. }) {
                    let old = std::mem::replace(
                        &mut tab.content,
                        Content::Shell {
                            terminal: Err(String::new()),
                            view: ViewState::default(),
                            _offer: None,
                        },
                    );
                    if let Content::Shell {
                        terminal,
                        view,
                        _offer,
                    } = old
                    {
                        tab.content = Content::Split(Box::new(Panes::new(Pane {
                            id: 0,
                            terminal,
                            view,
                            offer: _offer,
                        })));
                    }
                }
                if let Content::Split(panes) = &mut tab.content {
                    panes.split(side_by_side, pane);
                }
            }
            PaneCmd::Close => {
                let closed = match &mut self.tabs[self.active].content {
                    Content::Split(panes) => panes.close_focused(),
                    _ => false,
                };
                // Like Ctrl+Shift+W: the keyboard does not close a pinned tab.
                if !closed && !self.tabs[self.active].pinned {
                    self.run_now(Action::CloseTab(id), ctx);
                }
            }
            PaneCmd::Go(dir) => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content {
                    panes.go(dir);
                }
            }
            PaneCmd::Next => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content {
                    panes.next();
                }
            }
            PaneCmd::Zoom => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content
                    && panes.len() > 1
                {
                    panes.zoom = !panes.zoom;
                }
            }
        }
        self.focus_terminal = true;
    }

    /// Reads tabs_theme.toml again.
    pub fn reload_tab_theme(&mut self) {
        let (theme, problem) =
            crate::tabs::style::load(&crate::tabs::style::theme_path(&self.path));
        self.tab_theme = theme;
        self.tab_theme_problem = problem;
    }

    /// Runs the import of the old `tabterm` config and shows what happened.
    pub fn import_old(
        &mut self,
        plan: &crate::oldimport::Plan,
        overwrite: bool,
        ctx: &egui::Context,
    ) {
        let message = match crate::oldimport::run(plan, &self.path, &mut self.store, overwrite) {
            Ok(r) => {
                self.clear_selection();
                self.save();
                self.settings = Settings::load(&self.settings_path);
                self.reload_plugins();
                ctx.request_repaint();
                let mut text = format!(
                    "Imported {} session(s) and {} file(s), replaced {}, kept {} existing.",
                    r.sessions, r.copied, r.overwritten, r.kept
                );
                if r.locked {
                    text += "\n\nThe old sessions file is protected by a master password, so its sessions were not read.";
                }
                text
            }
            Err(e) => format!("Import failed: {e:#}"),
        };
        self.dialog = Some(Dialog::Message(message));
    }

    pub fn reload_plugins(&mut self) {
        let (plugins, problems) = crate::plugin::load(&crate::plugin::dir_of(&self.path));
        self.plugins = plugins;
        self.plugin_problems = problems;
    }

    /// A tab for a serial line or a plugin: no `ssh` and no password offer.
    fn other_shell(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let scrollback = self.settings.scrollback.clamp(100, 100_000) as usize;
        let log = self.log_config(session);
        let terminal = if session.is_local() {
            let line = if session.command.trim().is_empty() {
                self.settings.local_shell.clone()
            } else {
                session.command.clone()
            };
            let mut words = line.split_whitespace().map(str::to_string);
            let program = words.next().unwrap_or_else(default_shell);
            let args: Vec<String> = words.collect();
            Terminal::spawn(&program, &args, &[], scrollback, log, ctx.clone())
        } else if session.is_serial() {
            crate::serial::SerialLine::from_session(session)
                .and_then(|line| Terminal::spawn_serial(&line, scrollback, log, ctx.clone()))
        } else {
            let plugin = self
                .plugins
                .iter()
                .find(|p| p.manifest.protocol == session.protocol)
                .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol));
            match plugin {
                Some(plugin) => {
                    #[cfg(windows)]
                    crate::embed::note(&format!(
                        "start {}: manifest embed = {}",
                        plugin.manifest.protocol, plugin.manifest.embed
                    ));
                    let mut envs = if plugin.embeds() {
                        vec![
                            ("XTEMIR_EMBED".to_string(), "1".to_string()),
                            // Old plugins (before the rename) read this one.
                            ("TABTERM_EMBED".to_string(), "1".to_string()),
                        ]
                    } else {
                        Vec::new()
                    };
                    // The picture of the remote screen comes over a local socket.
                    let mut frames = None;
                    if plugin.draws_frames() {
                        match crate::frames::Frames::start(ctx) {
                            Ok(f) => {
                                envs.push(("XTEMIR_FRAMES".to_string(), f.env()));
                                let label =
                                    if session.name.is_empty() || session.name == session.host {
                                        session.host.clone()
                                    } else {
                                        format!("{} ({})", session.name, session.host)
                                    };
                                let tags = session.tag_list();
                                envs.extend(crate::frames::profile_env(&session.rdp));
                                let native = ctx
                                    .input(|i| i.viewport().native_pixels_per_point)
                                    .unwrap_or(1.0);
                                envs.push((
                                    "XTEMIR_RDP_SCALE".into(),
                                    format!("{}", (native * 100.0).round()),
                                ));
                                f.configure(
                                    label,
                                    crate::rdpbar::Env::from_tags(&tags),
                                    session.rdp.clone(),
                                    plugin.manifest.protocol == "rdp",
                                );
                                frames = Some(f);
                            }
                            Err(e) => crate::frames::log(&format!("cannot listen: {e}")),
                        }
                    }
                    // The saved password goes in the environment, not in the
                    // arguments (those show in process lists); never logged.
                    if plugin.manifest.password
                        && !session.keepass_entry.is_empty()
                        && let Some(keepass) = self.keepass.as_mut()
                    {
                        let _ = keepass.refresh();
                        if let Some(pw) = keepass.password(&session.keepass_entry) {
                            envs.push(("XTEMIR_PASSWORD".to_string(), pw.to_string()));
                            envs.push(("TABTERM_PASSWORD".to_string(), pw.to_string()));
                        }
                    }
                    crate::plugin::command_for(plugin, session).and_then(|(program, args)| {
                        let t =
                            Terminal::spawn(&program, &args, &envs, scrollback, log, ctx.clone())?;
                        if let (Some(f), Some(pid)) = (frames, t.pid()) {
                            crate::frames::register(pid, f);
                        }
                        Ok(t)
                    })
                }
                None => Err(anyhow::anyhow!(
                    "the plugin `{}` is not installed or not enabled (Options > Plugins)",
                    session.protocol
                )),
            }
        };
        Content::Shell {
            terminal: terminal.map_err(|e| format!("{e:#}")),
            view: ViewState::default(),
            _offer: None,
        }
    }

    fn shell(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let mut script = self.pending_script.take();
        if script.is_none()
            && session.is_ssh()
            && let Some(plugin) = self.login_script_of(session)
        {
            // Reconnect, a new tab of the same session, a split pane.
            let values = self.script_values(session, &plugin);
            if Self::script_ready(&plugin, &values) {
                script = plugin
                    .script(&values)
                    .ok()
                    .map(|s| self.with_otp(session, s));
            }
        }
        if !session.is_ssh() {
            return self.other_shell(session, ctx);
        }
        let routed = self.routed(session);
        let offer = self.offer(&routed);
        let mut envs = offer.as_ref().map_or(&[][..], Offer::envs).to_vec();
        envs.push(("TERM".into(), self.term_type_of(Some(session))));
        if session.x11 && cfg!(windows) && std::env::var_os("DISPLAY").is_none() {
            // The usual address of VcXsrv and X410.
            envs.push(("DISPLAY".into(), "localhost:0.0".into()));
        }
        let scrollback = self.settings.scrollback.clamp(100, 100_000) as usize;
        let log = self.log_config(session);
        let terminal = self.effective(&routed).and_then(|session| {
            ssh::probe_cipher(&session, false, ctx.clone());
            ssh::args(&session)
                .and_then(|args| {
                    Terminal::spawn_script(
                        "ssh",
                        &args,
                        &envs,
                        scrollback,
                        log,
                        script,
                        ctx.clone(),
                    )
                })
                .map_err(|e| format!("{e:#}"))
        });
        if let (Ok(t), Some((_, plugin))) = (&terminal, self.gateway_of(session)) {
            t.set_watch(plugin.manifest.reconnect_on.clone());
        }
        Content::Shell {
            terminal,
            view: ViewState::default(),
            _offer: offer,
        }
    }

    /// The folder of the log files.
    /// The folder of the settings file (the audit log goes there too).
    pub fn settings_dir(&self) -> std::path::PathBuf {
        self.settings_path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default()
    }

    pub fn log_dir(&self) -> std::path::PathBuf {
        let chosen = self.settings.log_dir.trim();
        if chosen.is_empty() {
            self.path.with_file_name("logs")
        } else {
            std::path::PathBuf::from(chosen)
        }
    }

    fn log_config(&self, session: &Session) -> Option<LogConfig> {
        self.settings.log_sessions.then(|| LogConfig {
            dir: self.log_dir(),
            title: session.name.clone(),
            max_bytes: u64::from(self.settings.log_max_mb.clamp(1, 1000)) * 1024 * 1024,
            keep_days: self.settings.log_keep_days.clamp(1, 3650),
        })
    }

    fn files(&mut self, session: &Session, ctx: &egui::Context) -> Option<Content> {
        if !session.is_ssh() && !session.is_ftp() {
            return None;
        }
        if self.gateway_missing(session) {
            return None;
        }
        let session = self.routed_files(session);
        let offer = self.offer(&session);
        match self.effective(&session) {
            Ok(session) => {
                if session.is_ssh() {
                    ssh::probe_cipher(&session, true, ctx.clone());
                }
                Some(Content::Files(Box::new(SftpView::open(
                    &session, offer, ctx,
                ))))
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message(e));
                None
            }
        }
    }

    pub(crate) fn add_tab(&mut self, session: Session, content: Content) {
        self.next_id += 1;
        // The lowest number not taken by a tab of the same name.
        let title = tab_title(&session, &content);
        let number = (1..)
            .find(|n| {
                !self
                    .tabs
                    .iter()
                    .any(|t| t.number == *n && t.title() == title)
            })
            .unwrap_or(1);
        self.tabs.push(Tab {
            id: self.next_id,
            session,
            content,
            number,
            custom: None,
            retries: 0,
            retry_at: None,
            held: false,
            typing_ok: false,
            pinned: false,
            news: Default::default(),
        });
        self.active = self.tabs.len() - 1;
        self.land();
        self.focus_terminal = true;
    }

    /// The login-script plugin of an SSH session, when it is installed and on.
    /// Gives a gateway's login script the one-time code generator.
    fn with_otp(
        &self,
        session: &Session,
        mut script: crate::script::LoginScript,
    ) -> crate::script::LoginScript {
        if let Some((gateway, _)) = self.gateway_of(session)
            && gateway.totp
            && !gateway.keepass_entry.is_empty()
        {
            script.set_otp(
                self.keepass
                    .as_ref()
                    .and_then(|k| k.otp(&gateway.keepass_entry)),
            );
        }
        script
    }

    fn login_script_of(&self, session: &Session) -> Option<crate::plugin::Plugin> {
        if let Some((_, plugin)) = self.gateway_of(session) {
            return Some(plugin);
        }
        if !session.is_ssh() || session.login_script.is_empty() {
            return None;
        }
        self.plugins
            .iter()
            .find(|p| p.manifest.protocol == session.login_script && p.is_login_script())
            .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol))
            .cloned()
    }

    /// The values of a login script for one session: saved settings, and the
    /// user name and password of the KeePass entry. Empty where unknown.
    fn script_values(
        &self,
        session: &Session,
        plugin: &crate::plugin::Plugin,
    ) -> Vec<Zeroizing<String>> {
        if plugin.is_gateway() {
            // The target and the login of the machine itself.
            let user = self.effective(session).map_or(String::new(), |s| s.user);
            let password = (!session.keepass_entry.is_empty())
                .then(|| {
                    self.keepass
                        .as_ref()
                        .and_then(|k| k.password(&session.keepass_entry))
                })
                .flatten()
                .map(|p| p.to_string())
                .unwrap_or_default();
            return vec![
                Zeroizing::new(session.host.clone()),
                Zeroizing::new(user),
                Zeroizing::new(password),
            ];
        }
        let entry = (!session.script_entry.is_empty())
            .then(|| {
                self.keepass.as_ref().and_then(|k| {
                    let found = k
                        .entries()
                        .into_iter()
                        .find(|e| e.id == session.script_entry);
                    found.map(|f| (f.user, k.password(&session.script_entry)))
                })
            })
            .flatten();
        plugin
            .manifest
            .fields
            .iter()
            .map(|f| {
                let value = match f.source.as_str() {
                    "keepass-user" => entry.as_ref().map(|(u, _)| u.clone()),
                    "keepass-password" => entry
                        .as_ref()
                        .and_then(|(_, p)| p.as_ref().map(|p| p.to_string())),
                    _ => None,
                };
                let value = value.or_else(|| {
                    (!f.secret && f.source.is_empty())
                        .then(|| {
                            session.script_values.get(&f.id).cloned().or_else(|| {
                                self.script_last
                                    .get(&format!("{}/{}", plugin.manifest.protocol, f.id))
                                    .cloned()
                            })
                        })
                        .flatten()
                });
                let value = value.filter(|v| !v.is_empty());
                Zeroizing::new(if f.options.is_empty() {
                    value.unwrap_or_else(|| f.default.clone())
                } else {
                    value
                        .filter(|v| f.options.contains(v))
                        .or_else(|| Some(f.default.clone()).filter(|d| f.options.contains(d)))
                        .or_else(|| f.options.first().cloned())
                        .unwrap_or_default()
                })
            })
            .collect()
    }

    /// Whether every value the script needs is known. A gateway can do
    /// without a password (a vault account needs none).
    fn script_ready(plugin: &crate::plugin::Plugin, values: &[Zeroizing<String>]) -> bool {
        values.iter().enumerate().all(|(i, v)| {
            !v.is_empty()
                || !plugin.field_active(i, values)
                || (plugin.is_gateway() && plugin.manifest.fields[i].secret)
        })
    }

    /// The script, when the session's settings give every value; otherwise
    /// the dialog that asks for the missing ones.
    fn script_or_dialog(
        &self,
        session: Session,
        plugin: &crate::plugin::Plugin,
        then: Vec<Session>,
    ) -> Result<crate::script::LoginScript, Box<Dialog>> {
        let values = self.script_values(&session, plugin);
        if Self::script_ready(plugin, &values)
            && let Ok(script) = plugin.script(&values)
        {
            return Ok(self.with_otp(&session, script));
        }
        Err(Box::new(Dialog::Script {
            session,
            plugin: plugin.manifest.protocol.clone(),
            values,
            then,
            error: String::new(),
        }))
    }

    pub fn connect(&mut self, session: Session, ctx: &egui::Context) {
        // FTP, and SSH sessions made for files only, open the file window.
        if session.is_ftp() || (session.is_ssh() && session.sftp_only) {
            if let Some(files) = self.files(&session, ctx) {
                self.add_tab(session, files);
            }
            return;
        }
        crate::audit::log(
            "connect",
            &format!(
                "{} -> {}@{}:{} ({})",
                session.name,
                session.user,
                session.host,
                session.port,
                if session.protocol.is_empty() {
                    "ssh"
                } else {
                    &session.protocol
                }
            ),
        );
        let content = self.shell(&session, ctx);
        self.add_tab(session, content);
    }

    /// Opens the Modern Hub tab, or goes to it when it is open already.
    pub fn open_hub(&mut self) {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| matches!(t.content, Content::Hub))
        {
            self.active = i;
            return;
        }
        let session = Session {
            name: "Sessions Hub".into(),
            protocol: "hub".into(),
            ..Default::default()
        };
        self.hub.grid = self.settings.hub.default_grid;
        self.add_tab(session, Content::Hub);
        self.focus_terminal = false;
    }

    /// Opens the Dashboard tab, or goes to it when it is open already.
    pub fn open_dashboard(&mut self) {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| matches!(t.content, Content::Dashboard))
        {
            self.active = i;
            return;
        }
        let session = Session {
            name: "Dashboard".into(),
            protocol: "dashboard".into(),
            ..Default::default()
        };
        self.add_tab(session, Content::Dashboard);
        // The Dashboard is the first tab, so it sits at the left.
        let last = self.tabs.len() - 1;
        if last > 0 {
            let id = self.tabs[last].id;
            let first = self.tabs[0].id;
            self.move_tab(id, Some(first));
        }
        self.focus_terminal = false;
    }

    pub fn close_tab(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            let s = &self.tabs[i].session;
            crate::audit::log("disconnect", &format!("{} ({}@{})", s.name, s.user, s.host));
            self.remember_closed(i);
            self.tabs.remove(i);
            if self.active > i || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.focus_terminal = true;
        }
    }

    /// Runs an action, first asking for the password database if it needs it.
    pub(crate) fn run(&mut self, action: Action, ctx: &egui::Context) {
        self.open_keepass_with_master();
        if let Action::Connect(sessions) = &action
            && self.settings.sessions_look.confirm_prod
            && sessions.iter().any(Session::has_prod_tag)
        {
            self.dialog = Some(Dialog::ConfirmProd {
                names: sessions
                    .iter()
                    .filter(|s| s.has_prod_tag())
                    .map(|s| s.name.clone())
                    .collect(),
                then: Some(Box::new(Action::Connect(sessions.clone()))),
            });
            return;
        }
        let locked = match &action {
            Action::Connect(sessions) => self.needs_unlock(sessions.iter()),
            Action::Files(session) => self.needs_unlock(std::iter::once(session)),
            Action::RunOnHosts(sessions) => self.needs_unlock(sessions.iter()),
            Action::SendSudo => {
                self.keepass.is_none() && !self.settings.keepass_database.is_empty()
            }
            Action::Reconnect => {
                self.needs_unlock(self.tabs.get(self.active).map(|t| &t.session).into_iter())
            }
            Action::GroupLogin(_) => {
                self.keepass.is_none() && !self.settings.keepass_database.is_empty()
            }
            _ => false,
        };
        if locked {
            self.dialog = Some(Dialog::unlock(action));
        } else {
            self.run_now(action, ctx);
        }
    }

    pub fn run_now(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Connect(sessions) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                for s in &sessions {
                    self.settings.last_connected.insert(s.name.clone(), now);
                }
                self.save_settings();
                let mut sessions = sessions.into_iter();
                while let Some(session) = sessions.next() {
                    if self.gateway_missing(&session) {
                        break;
                    }
                    if let Some(plugin) = self.login_script_of(&session) {
                        match self.script_or_dialog(session.clone(), &plugin, Vec::new()) {
                            Ok(script) => {
                                self.pending_script = Some(script);
                                self.connect(session, ctx);
                                self.pending_script = None;
                            }
                            Err(mut dialog) => {
                                // Ask for the missing values; the rest follow after that.
                                if let Dialog::Script { then, .. } = &mut *dialog {
                                    *then = sessions.collect();
                                }
                                self.dialog = Some(*dialog);
                                break;
                            }
                        }
                        continue;
                    }
                    self.connect(session, ctx);
                }
            }
            Action::Files(session) => {
                if let Some(files) = self.files(&session, ctx) {
                    self.add_tab(session, files);
                }
            }
            Action::SftpSudo(password, retry) => {
                let Some(tab) = self.tabs.get(self.active) else {
                    return;
                };
                let (id, session) = (tab.id, tab.session.clone());
                if !matches!(tab.content, Content::Files(_)) {
                    return;
                }
                let routed = self.routed_files(&session);
                let offer = self.offer(&routed);
                let effective = match self.effective(&routed) {
                    Ok(s) => s,
                    Err(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                };
                let server = session
                    .sftp_server_path(&self.settings.sftp_server_path)
                    .to_string();
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                    && let Content::Files(files) = &mut tab.content
                {
                    let sudo = password.as_ref().map(|p| (p.as_str(), server.as_str()));
                    files.restart(&effective, offer, ctx, sudo, retry);
                }
            }
            Action::New(folder) => {
                let draft = Session {
                    folder,
                    ..Default::default()
                };
                self.dialog = Some(Dialog::edit(None, draft));
            }
            Action::Rename(id) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    self.dialog = Some(Dialog::Rename {
                        tab: id,
                        text: tab.custom.clone().unwrap_or_default(),
                    });
                }
            }
            Action::SessionSettings(id) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    let session = tab.session.clone();
                    let index = self.saved_index(&session);
                    self.dialog = Some(match index {
                        Some(i) => Dialog::edit(Some(i), self.store.sessions[i].clone()),
                        // Not a saved session (Quick Connect): offer to save it.
                        None => Dialog::edit(None, session),
                    });
                }
            }
            Action::Edit(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    self.dialog = Some(Dialog::edit(Some(i), s.clone()));
                }
            }
            Action::Favorite(i) => {
                if let Some(s) = self.store.sessions.get_mut(i) {
                    s.favorite = !s.favorite;
                    self.save();
                }
            }
            Action::Duplicate(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    let mut copy = s.clone();
                    copy.name.push_str(" (copy)");
                    // A copy is usually edited into another server, which
                    // must not receive this one's password by accident.
                    copy.keepass_entry.clear();
                    self.dialog = Some(Dialog::edit(None, copy));
                }
            }
            Action::Delete(indices) => self.dialog = Some(Dialog::DeleteSessions(indices)),
            Action::Move(indices, folder) => {
                self.store.move_sessions(&indices, &folder);
                self.save();
            }
            Action::NewFolder(parent, members) => {
                let name = if parent.is_empty() {
                    parent
                } else {
                    format!("{parent}/")
                };
                self.dialog = Some(Dialog::Folder {
                    old: None,
                    name,
                    icon: self.settings.sessions_look.new_group_icon.clone(),
                    members,
                });
            }
            Action::EditFolder(folder) => {
                self.dialog = Some(Dialog::Folder {
                    icon: self.store.icons.get(&folder).cloned().unwrap_or_default(),
                    name: folder.clone(),
                    old: Some(folder),
                    members: Vec::new(),
                });
            }
            Action::GroupGateway(folder) => {
                self.dialog = Some(Dialog::GroupGateway {
                    folder,
                    gateway: String::new(),
                });
            }
            Action::GroupLogin(folder) => {
                self.dialog = Some(Dialog::GroupLogin {
                    folder,
                    entry: String::new(),
                    search: String::new(),
                    script: "keep".into(),
                    clear_user: true,
                });
            }
            Action::DeleteFolder(folder) => {
                if self.store.folder_is_empty(&folder) {
                    self.store.remove_folder(&folder);
                    self.save();
                } else {
                    self.dialog = Some(Dialog::Message(
                        "The folder still has sessions. Delete or move them first.".into(),
                    ));
                }
            }
            Action::Lock => self.lock_screen(),
            Action::LocalTerminal => self.connect(local_session(), ctx),
            Action::Pane(cmd) => self.pane_command(cmd, ctx),
            Action::Dashboard => self.open_dashboard(),
            Action::Status => {
                if let Some(id) = self.tabs.get(self.active).map(|t| t.id) {
                    self.status.toggle(&mut self.settings.status, id);
                    self.save_settings();
                }
            }
            Action::StatusSaved => self.save_settings(),
            Action::StatusRefresh => self.status.restart(),
            Action::Hub => {
                if self.settings.hub.enabled {
                    let open = self
                        .tabs
                        .get(self.active)
                        .map(|t| (t.id, matches!(t.content, Content::Hub)));
                    match open {
                        Some((id, true)) => self.close_tab(id),
                        _ => self.open_hub(),
                    }
                }
            }
            Action::QuickConnect => {
                self.dialog = Some(Dialog::QuickConnect {
                    target: String::new(),
                    error: false,
                });
            }
            Action::Import => {
                let message = match putty::import(&mut self.store) {
                    Ok(r) => {
                        self.clear_selection();
                        self.save();
                        let mut text = format!(
                            "Imported {} PuTTY session(s), skipped {}.",
                            r.added, r.skipped
                        );
                        if r.ppk > 0 {
                            text += &format!(
                                "\n\n{} session(s) used a .ppk key. Convert it with PuTTYgen \
                                 (Conversions > Export OpenSSH key) and set it in the session.",
                                r.ppk
                            );
                        }
                        text
                    }
                    Err(e) => format!("No PuTTY sessions imported: {e:#}"),
                };
                self.dialog = Some(Dialog::Message(message));
            }
            Action::ImportOld => {
                let new_dir = self.path.parent().unwrap_or(std::path::Path::new("."));
                self.dialog = Some(match crate::oldimport::old_dir(&self.path) {
                    Some(old) => Dialog::ImportOld(crate::oldimport::plan(&old, new_dir)),
                    None => Dialog::Message(crate::lang::tr(
                        "No old tabterm folder found on this computer.",
                    )),
                });
            }
            Action::ImportSshConfig => {
                // Start at the default ~/.ssh/config, but let the user browse for another file.
                let mut dialog = rfd::FileDialog::new()
                    .set_title(crate::lang::tr("Choose an OpenSSH config file"));
                if let Some(default) = crate::sshconfig::default_path() {
                    if let Some(dir) = default.parent().filter(|d| d.is_dir()) {
                        dialog = dialog.set_directory(dir);
                    }
                    if default.is_file() {
                        dialog = dialog.set_file_name("config");
                    }
                }
                if let Some(path) = dialog.pick_file() {
                    let message = match crate::sshconfig::import(&mut self.store, &path) {
                        Ok(r) => {
                            self.clear_selection();
                            self.save();
                            format!(
                                "Imported {} host(s) from {}, skipped {}.",
                                r.added,
                                path.display(),
                                r.skipped
                            )
                        }
                        Err(e) => format!("No hosts imported: {e:#}"),
                    };
                    self.dialog = Some(Dialog::Message(message));
                }
            }
            Action::SendSnippet(snippet) => self.send_snippet(&snippet),
            Action::EditSnippet(origin) => self.open_snippet_edit(origin),
            Action::DeleteSnippet(origin, i) => self.delete_snippet(origin, i),
            Action::SnippetToGlobal(i) => self.snippet_to_global(i),
            Action::ToggleSnippets => {
                self.settings.snippets_open = !self.settings.snippets_open;
                self.save_settings();
            }
            Action::SaveRdp(session, profile) => {
                if let Some(i) = self.saved_index(&session) {
                    self.store.sessions[i].rdp = profile.clone();
                    self.save();
                }
                // Tabs of the same host reconnect with it too.
                for tab in &mut self.tabs {
                    if tab.session.name == session.name && tab.session.host == session.host {
                        tab.session.rdp = profile.clone();
                    }
                }
            }
            Action::CloseTab(id) => {
                if self.tabs.iter().any(|t| t.id == id && t.needs_confirm()) {
                    self.dialog = Some(Dialog::CloseTab(id));
                } else {
                    self.close_tab(id);
                }
            }
            Action::CloseTabs(ids) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| ids.contains(&t.id) && t.needs_confirm())
                {
                    self.dialog = Some(Dialog::CloseTabs(ids));
                } else {
                    for id in ids {
                        self.close_tab(id);
                    }
                }
            }
            Action::SetColor(target) => {
                let found = match &target {
                    ColorTarget::Tab(id) => self.tabs.iter().find(|t| t.id == *id).map(|t| {
                        (
                            t.session.style.clone(),
                            self.store.group_style(&t.session.folder),
                        )
                    }),
                    ColorTarget::Session(i) => self
                        .store
                        .sessions
                        .get(*i)
                        .map(|s| (s.style.clone(), self.store.group_style(&s.folder))),
                    ColorTarget::Group(folder) => {
                        let parent = folder.rsplit_once('/').map_or("", |(up, _)| up);
                        Some((
                            self.store
                                .group_styles
                                .get(folder)
                                .cloned()
                                .unwrap_or_default(),
                            self.store.group_style(parent),
                        ))
                    }
                };
                if let Some((style, inherited)) = found {
                    self.dialog = Some(Dialog::Color {
                        target,
                        style,
                        inherited,
                    });
                }
            }
            Action::QuickColor(id, color) => {
                if let Some(t) = self.tabs.iter().find(|t| t.id == id) {
                    let mut style = t.session.style.clone();
                    style.tab = color.map(crate::tabcolor::hex).unwrap_or_default();
                    // The terminal of the session takes a dark tint of the
                    // color too, so that its tab and its screen belong together.
                    style.background = match color {
                        Some(c) => {
                            let mut own = self.store.style_of(&t.session);
                            own.background.clear();
                            let base =
                                crate::tabcolor::scheme(&own, &self.settings.scheme).background;
                            crate::tabcolor::hex(crate::tabcolor::tint(base, c))
                        }
                        None => String::new(),
                    };
                    self.set_style(&ColorTarget::Tab(id), style);
                }
            }
            Action::MoveTab(tab, before) => self.move_tab(tab, before),
            Action::TogglePin(id) => self.toggle_pin(id),
            Action::DuplicateTab(id) => {
                if let Some(action) = self.duplicate_tab(id) {
                    self.run(action, ctx);
                }
            }
            Action::ReopenTab => {
                if let Some(action) = self.reopen_action() {
                    self.run(action, ctx);
                }
            }
            Action::InstallKey(i) => {
                let Some(session) = self.store.sessions.get(i).cloned() else {
                    return;
                };
                if !session.is_ssh() || self.key_job.is_some() {
                    return;
                }
                let routed = self.routed(&session);
                let offer = self.offer(&routed);
                let effective = match self.effective(&routed) {
                    Ok(s) => s,
                    Err(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                };
                let envs = offer
                    .as_ref()
                    .map_or_else(crate::offer::window_prompts, |o| o.envs().to_vec());
                let (tx, rx) = std::sync::mpsc::channel();
                self.key_job = Some((i, rx));
                crate::audit::log("install ssh key", &session.name);
                std::thread::spawn(move || {
                    let result = crate::keyinstall::install(&effective, &envs);
                    drop(offer);
                    let _ = tx.send(result.map_err(|e| format!("{e:#}")));
                });
                self.dialog = Some(Dialog::Message(
                    "Making the key and putting it on the server. A window may ask for the \
                     login password."
                        .into(),
                ));
            }
            Action::Bookmarks(key, list) => {
                if list.is_empty() {
                    self.settings.sftp_bookmarks.remove(&key);
                } else {
                    self.settings.sftp_bookmarks.insert(key, list);
                }
                self.save_settings();
            }
            Action::SpeedLimit(kbps) => {
                self.settings.sftp_limit_kbps = kbps;
                self.save_settings();
            }
            Action::AllowLegacy(id) => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                let failure = tab
                    .content
                    .terminal()
                    .and_then(|t| ssh::negotiation_failure(&t.connection_log()));
                tab.session.legacy_algorithms = Legacy::On;
                if let Some((option, names)) = failure {
                    let list = ssh::usable_offer(option, &names);
                    match option {
                        "KexAlgorithms" => tab.session.legacy_kex = list,
                        "HostKeyAlgorithms" => tab.session.legacy_hostkeys = list,
                        "Ciphers" => tab.session.legacy_ciphers = list,
                        _ => tab.session.legacy_macs = list,
                    }
                }
                let s = tab.session.clone();
                if let Some(stored) = self
                    .store
                    .sessions
                    .iter_mut()
                    .find(|x| x.name == s.name && x.folder == s.folder)
                {
                    stored.legacy_algorithms = Legacy::On;
                    stored.legacy_kex = s.legacy_kex;
                    stored.legacy_hostkeys = s.legacy_hostkeys;
                    stored.legacy_ciphers = s.legacy_ciphers;
                    stored.legacy_macs = s.legacy_macs;
                    self.save();
                }
                self.run_now(Action::Reconnect, ctx);
            }
            Action::SetCipher(key) => {
                let Some(tab) = self.tabs.get_mut(self.active) else {
                    return;
                };
                tab.session.cipher = key.clone();
                let (name, folder) = (tab.session.name.clone(), tab.session.folder.clone());
                if let Some(s) = self
                    .store
                    .sessions
                    .iter_mut()
                    .find(|s| s.name == name && s.folder == folder)
                {
                    s.cipher = key;
                    self.save();
                }
            }
            Action::SetTerm(term) => {
                let Some(tab) = self.tabs.get_mut(self.active) else {
                    return;
                };
                tab.session.term_type = term.clone();
                let (name, folder) = (tab.session.name.clone(), tab.session.folder.clone());
                if let Some(s) = self
                    .store
                    .sessions
                    .iter_mut()
                    .find(|s| s.name == name && s.folder == folder)
                {
                    s.term_type = term;
                    self.save();
                }
            }
            Action::GraphMinutes(m) => {
                self.settings.sftp_graph_minutes = m.clamp(1, 720);
                crate::files::session::set_graph_minutes(self.settings.sftp_graph_minutes);
                self.save_settings();
            }
            Action::StartAt(time) => {
                self.settings.sftp_start_at = time;
                self.save_settings();
            }
            Action::SftpColumns(kind, owner) => {
                self.settings.sftp_col_type = kind;
                self.settings.sftp_col_owner = owner;
                self.save_settings();
            }
            Action::QueuePanel(on) => {
                self.settings.sftp_queue_panel = on;
                self.save_settings();
            }
            Action::SkipIdentical(on) => {
                self.settings.sftp_skip_identical = on;
                self.save_settings();
            }
            Action::TabBar(side) => {
                self.settings.tab_bar = side;
                self.save_settings();
            }
            Action::ScriptOnHosts(sessions) => self.open_host_run(&sessions),
            Action::RunOnHosts(sessions) => self.start_host_run(sessions),
            Action::ShowLog(id) => {
                let found = self.tabs.iter().find(|t| t.id == id).map(|t| {
                    let text = match t.content.terminal() {
                        Some(terminal) => terminal.connection_log(),
                        None => "This tab has no connection log.".to_string(),
                    };
                    (t.title(), text)
                });
                if let Some((title, text)) = found {
                    self.dialog = Some(Dialog::Log { title, text });
                }
            }
            Action::CopyLog(id) => {
                if let Some(t) = self.tabs.iter().find(|t| t.id == id)
                    && let Some(terminal) = t.content.terminal()
                {
                    ctx.copy_text(terminal.connection_log());
                }
            }
            Action::SendSudo => self.send_sudo(),
            Action::WakeTab(id) => self.wake_tab(id, ctx),
            Action::Reconnect => {
                let Some(tab) = self.tabs.get(self.active) else {
                    return;
                };
                if matches!(tab.content, Content::Asleep { .. }) {
                    self.wake_tab(tab.id, ctx);
                    return;
                }
                let (id, session) = (tab.id, tab.session.clone());
                // The file window keeps both folders (and what is marked).
                if matches!(tab.content, Content::Files(_)) {
                    if !(session.is_ssh() || session.is_ftp()) || self.gateway_missing(&session) {
                        return;
                    }
                    let routed = self.routed_files(&session);
                    let offer = self.offer(&routed);
                    match self.effective(&routed) {
                        Ok(effective) => {
                            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                                && let Content::Files(files) = &mut tab.content
                            {
                                ssh::probe_cipher(&effective, true, ctx.clone());
                                files.restart(&effective, offer, ctx, None, Vec::new());
                            }
                        }
                        Err(e) => self.dialog = Some(Dialog::Message(e)),
                    }
                    return;
                }
                let content = match tab.content {
                    Content::Shell { .. } | Content::Split(_) => Some(self.shell(&session, ctx)),
                    Content::Files(_)
                    | Content::Dashboard
                    | Content::Hub
                    | Content::Asleep { .. } => None,
                };
                if let Some(content) = content
                    && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                {
                    match (&mut tab.content, content) {
                        // Only the focused pane is connected again.
                        (
                            Content::Split(panes),
                            Content::Shell {
                                terminal,
                                view,
                                _offer,
                            },
                        ) => {
                            if let Some(pane) = panes.focused_mut() {
                                pane.terminal = terminal;
                                pane.view = view;
                                pane.offer = _offer;
                            }
                        }
                        (slot, content) => *slot = content,
                    }
                    self.focus_terminal = true;
                }
            }
            Action::DisconnectTab(id) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    kill_content(&mut tab.content);
                }
            }
            Action::DisconnectSessions(list) => {
                let keys: Vec<(String, String)> = list
                    .iter()
                    .filter_map(|&i| self.store.sessions.get(i))
                    .map(|s| (s.name.clone(), s.host.clone()))
                    .collect();
                for tab in &mut self.tabs {
                    if keys.contains(&(tab.session.name.clone(), tab.session.host.clone())) {
                        kill_content(&mut tab.content);
                    }
                }
            }
            Action::AddTag(i) => {
                if self.store.sessions.get(i).is_some() {
                    self.dialog = Some(Dialog::AddTag {
                        index: i,
                        tag: String::new(),
                    });
                }
            }
            Action::Disconnect => match self.tabs.get_mut(self.active).map(|t| &mut t.content) {
                Some(Content::Shell {
                    terminal: Ok(t), ..
                }) => t.kill(),
                Some(Content::Split(p)) => {
                    if let Some(Pane {
                        terminal: Ok(t), ..
                    }) = p.focused_mut()
                    {
                        t.kill();
                    }
                }
                Some(Content::Files(files)) => files.disconnect(),
                _ => {}
            },
            Action::Options(page) => {
                let state = OptionsState::new(page, self);
                self.dialog = Some(Dialog::Options(Box::new(state)));
            }
            Action::LockKeePass => self.lock_keepass(),
            Action::ToggleToolbar => {
                self.settings.toolbar_visible = !self.settings.toolbar_visible;
                self.save_settings();
            }
            Action::ToggleManager => self.show_manager = !self.show_manager,
            Action::PinManager => {
                self.settings.sidebar_pinned = !self.settings.sidebar_pinned;
                self.save_settings();
            }
            Action::About => self.dialog = Some(Dialog::About),
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::MenuBar::new().ui(ui, |ui| {
            // Room around each title, so the menus are easy to tell apart.
            ui.spacing_mut().button_padding.x = 7.0;
            crate::menu::bar(ui, &crate::lang::tr("File"), |ui| {
                crate::menu::section(ui, "New");
                if crate::menu::Item::new(
                    "New Local Terminal",
                    crate::lang::tr("New Local Terminal"),
                )
                .keys(&self.shortcut_text("new_local"))
                .show(ui)
                .clicked()
                {
                    actions.push(Action::LocalTerminal);
                }
                if crate::iconset::button(ui, "Quick Connect…", "Quick Connect…", true).clicked()
                {
                    actions.push(Action::QuickConnect);
                }
                if crate::iconset::button(ui, "New Session…", "New Session…", true).clicked() {
                    actions.push(Action::New(String::new()));
                }
                let files_session = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.session.clone())
                    .or_else(|| {
                        self.selected
                            .first()
                            .and_then(|&i| self.store.sessions.get(i).cloned())
                    })
                    .filter(|s| s.is_ssh() || s.is_ftp());
                if crate::iconset::button(
                    ui,
                    "Open SFTP",
                    "New SFTP / FTP tab",
                    files_session.is_some(),
                )
                .clicked()
                    && let Some(session) = files_session
                {
                    actions.push(Action::Files(session));
                    ui.close();
                }
                if crate::iconset::button(ui, "New Group…", "New Group…", true).clicked() {
                    actions.push(Action::NewFolder(String::new(), Vec::new()));
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Import");
                if crate::iconset::button(
                    ui,
                    "Import PuTTY Sessions",
                    "Import PuTTY Sessions",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::Import);
                }
                if crate::iconset::button(
                    ui,
                    "Import from ~/.ssh/config",
                    "Import from ~/.ssh/config",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::ImportSshConfig);
                }
                if crate::iconset::button(
                    ui,
                    "Import from ~/.ssh/config",
                    "Import from old tabterm…",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::ImportOld);
                    ui.close();
                }
                crate::menu::separator(ui);
                if crate::iconset::danger(ui, "Exit", "Exit", true).clicked() {
                    actions.push(Action::Quit);
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("View"), |ui| {
                if crate::iconset::button(ui, "View", "Dashboard", true).clicked() {
                    actions.push(Action::Dashboard);
                    ui.close();
                }
                crate::menu::separator(ui);
                if crate::iconset::button(
                    ui,
                    "Connection Log",
                    "Connection Log…",
                    !self.tabs.is_empty(),
                )
                .clicked()
                {
                    if let Some(tab) = self.tabs.get(self.active) {
                        actions.push(Action::ShowLog(tab.id));
                    }
                    ui.close();
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Panels");
                if crate::iconset::toggle(
                    ui,
                    "Tab Bar Position",
                    "Toolbar",
                    &mut self.settings.toolbar_visible,
                )
                .changed()
                {
                    self.save_settings();
                }
                crate::iconset::toggle(
                    ui,
                    "Session Manager",
                    "Session Manager",
                    &mut self.show_manager,
                );
                if crate::iconset::toggle(
                    ui,
                    "Pin Session Manager",
                    "Pin Session Manager",
                    &mut self.settings.sidebar_pinned,
                )
                .changed()
                {
                    self.save_settings();
                }
                self.tab_bar_menu(ui, actions);
                crate::menu::separator(ui);
                crate::menu::section(ui, "Panes");
                for (text, cmd) in [
                    ("Split Left | Right", PaneCmd::Split(true)),
                    ("Split Top / Bottom", PaneCmd::Split(false)),
                    ("Next Pane", PaneCmd::Next),
                    ("Zoom Pane", PaneCmd::Zoom),
                    ("Close Pane", PaneCmd::Close),
                ] {
                    if crate::iconset::button(ui, text, text, true).clicked() {
                        actions.push(Action::Pane(cmd));
                    }
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Font");
                let size = format!("{:.0} pt", self.settings.font_size);
                let cells = [
                    crate::menu::Cell::new(crate::lang::tr("Smaller")).icon("Smaller Font", false),
                    crate::menu::Cell::new(size).label_only(),
                    crate::menu::Cell::new(crate::lang::tr("Larger")).icon("Larger Font", true),
                ];
                let step = match crate::menu::segmented(ui, &cells, None) {
                    Some(0) => -1.0,
                    Some(2) => 1.0,
                    _ => 0.0,
                };
                if step != 0.0 {
                    self.settings.font_size = (self.settings.font_size + step).clamp(8.0, 32.0);
                    self.save_settings();
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Tools"), |ui| {
                if crate::iconset::button(ui, "Global Options…", "Key generator…", true).clicked()
                {
                    actions.push(Action::Options(Page::Tools));
                    ui.close();
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Options"), |ui| {
                if crate::iconset::button(ui, "Global Options…", "Global Options…", true).clicked()
                {
                    actions.push(Action::Options(Page::Credentials));
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Connections");
                if crate::iconset::button(ui, "Font and Colors…", "Font and Colors…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::Appearance));
                }
                if crate::iconset::button(ui, "SSH Options…", "SSH Options…", true).clicked() {
                    actions.push(Action::Options(Page::SshOptions));
                }
                if crate::iconset::button(ui, "Proxies…", "Proxies…", true).clicked() {
                    actions.push(Action::Options(Page::Proxies));
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Security");
                if crate::menu::Item::new("Lock xTemir", crate::lang::tr("Lock xTemir"))
                    .keys(&self.shortcut_text("lock"))
                    .show(ui)
                    .clicked()
                {
                    actions.push(Action::Lock);
                }
                if crate::iconset::button(ui, "Master Password…", "Master Password…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::MasterPassword));
                }
                if crate::iconset::button(ui, "KeePass Database…", "KeePass Database…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::Credentials));
                }
                let unlocked = self.keepass.is_some();
                if crate::iconset::button(ui, "Lock KeePass", "Lock KeePass", unlocked).clicked() {
                    actions.push(Action::LockKeePass);
                }
                crate::menu::separator(ui);
                if crate::iconset::button(
                    ui,
                    "Export / Import Settings…",
                    "Export / Import Settings…",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::Options(Page::Backup));
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Snippets"), |ui| {
                let can_send = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| t.content.terminal().is_some());
                let session = self.tabs.get(self.active).map(|t| &t.session);
                let resolved = crate::snippets::resolve(&self.settings.snippets, session);
                // "Group/Name" goes into a submenu called Group.
                let mut groups: Vec<&str> = Vec::new();
                for r in &resolved {
                    if let Some((group, _)) = r.snippet.name.split_once('/')
                        && !group.is_empty()
                        && !groups.contains(&group)
                    {
                        groups.push(group);
                    }
                }
                let mut send =
                    |ui: &mut egui::Ui, snippet: &crate::settings::Snippet, label: &str| {
                        let mut tip = snippet.text.clone();
                        if tip.chars().count() > 300 {
                            tip = tip.chars().take(300).collect::<String>() + "…";
                        }
                        if crate::menu::Item::new("Snippet", label)
                            .enabled(can_send)
                            .show(ui)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            actions.push(Action::SendSnippet(snippet.clone()));
                            ui.close();
                        }
                    };
                for group in groups {
                    crate::iconset::submenu(ui, "Snippet Group", group, |ui| {
                        for r in &resolved {
                            if let Some((g, name)) = r.snippet.name.split_once('/')
                                && g == group
                            {
                                send(ui, &r.snippet, name.trim());
                            }
                        }
                    });
                }
                for r in &resolved {
                    let grouped = r
                        .snippet
                        .name
                        .split_once('/')
                        .is_some_and(|(g, _)| !g.is_empty());
                    if !grouped {
                        let label = if r.snippet.name.trim().is_empty() {
                            "(no name)"
                        } else {
                            r.snippet.name.as_str()
                        };
                        send(ui, &r.snippet, label);
                    }
                }
                if resolved.is_empty() {
                    ui.weak(crate::lang::tr("No snippets yet."));
                }
                crate::menu::separator(ui);
                let label = if self.settings.snippets_open {
                    "Hide Snippets Panel"
                } else {
                    "Show Snippets Panel"
                };
                if crate::iconset::button(ui, "Snippets Panel", label, true).clicked() {
                    actions.push(Action::ToggleSnippets);
                    ui.close();
                }
                if crate::iconset::button(ui, "Snippet", "Run on Hosts…", true).clicked() {
                    actions.push(Action::ScriptOnHosts(Vec::new()));
                    ui.close();
                }
                if crate::iconset::button(ui, "Edit Snippets…", "Edit Snippets…", true).clicked()
                {
                    actions.push(Action::Options(Page::Snippets));
                    ui.close();
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Help"), |ui| {
                if crate::iconset::button(ui, "About xTemir", "About xTemir", true).clicked() {
                    actions.push(Action::About);
                }
            });
            if !self.settings.toolbar_visible {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fold_button(ui, false, "Show the toolbar") {
                        actions.push(Action::ToggleToolbar);
                    }
                    // Small enough not to make the menu bar taller.
                    self.end_buttons(ui, 14.0, actions);
                });
            }
        });
    }

    /// Remembers a Quick Connect target: in the history list, and (when on)
    /// as a session in the History group, named by its host or IP address.
    pub fn quick_used(&mut self, target: &str, session: &Session) {
        let mut changed = false;
        if self.settings.quick_history_on {
            let t = target.trim().to_string();
            let h = &mut self.settings.quick_history;
            h.retain(|e| *e != t);
            h.insert(0, t);
            h.truncate(50);
            self.save_settings();
        }
        if self.settings.quick_history_group && session.is_ssh() {
            let known = self.store.sessions.iter().any(|s| {
                s.is_ssh()
                    && s.host.eq_ignore_ascii_case(&session.host)
                    && s.port == session.port
                    && s.user == session.user
            });
            if !known {
                let mut saved = Session {
                    name: session.host.clone(),
                    folder: "History".into(),
                    host: session.host.clone(),
                    port: session.port,
                    user: session.user.clone(),
                    ..Default::default()
                };
                if self.store.sessions.iter().any(|s| s.name == saved.name)
                    && !saved.user.is_empty()
                {
                    saved.name = format!("{}@{}", saved.user, saved.host);
                }
                self.store.sessions.push(saved);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    /// The TERM value sent to programs for a session: its own choice, else
    /// the global one; a safe default if the text is odd.
    fn term_type_of(&self, session: Option<&Session>) -> String {
        let own = session.map_or("", |s| s.term_type.trim());
        let t = if own.is_empty() {
            self.settings.term_type.trim()
        } else {
            own
        };
        if t.is_empty()
            || !t
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
        {
            "xterm-256color".into()
        } else {
            t.to_string()
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // In a narrow window the labels would run under the icons at the right
        // end, so only the icons are shown there.
        let labels = self.settings.toolbar_labels && {
            let font = egui::FontId::proportional(13.0);
            let words: f32 = [
                "Terminal", "Quick", "Play", "Refresh", "Stop", "Folder", "Key", "Settings",
            ]
            .iter()
            .map(|word| {
                let word = crate::lang::tr(word).to_string();
                let galley = ui
                    .painter()
                    .layout_no_wrap(word, font.clone(), Color32::WHITE);
                galley.size().x + 45.0
            })
            .sum();
            words + 140.0 <= ui.available_width()
        };
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::NULL.with("toolbar labels"), labels));
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::NULL.with("toolbar own icons"),
                self.settings.toolbar_own_icons,
            )
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let selected: Vec<Session> = self
                .selected
                .iter()
                .filter_map(|&i| self.store.sessions.get(i).cloned())
                .collect();
            let tab = self.tabs.get(self.active);
            // Only for a dropped session, so a live one is not killed by accident.
            let dropped = tab.is_some_and(Tab::is_dropped);
            let alive = tab.is_some_and(|t| !t.is_dropped());
            // The active tab wins over the selection in the tree.
            let target = tab
                .map(|t| t.session.clone())
                .or_else(|| selected.first().cloned());

            let icons = crate::iconset::current(ui);
            let size = icons.tool_size();
            let amber = theme::warn();
            let green = theme::ok();
            let sky = crate::menu::accent();
            let gray = theme::current().weak_text;
            if tool(ui, "🖳", green, size, "New Local Terminal", true) {
                actions.push(Action::LocalTerminal);
            }
            if tool(ui, "⚡", amber, size, "Quick Connect…", true) {
                actions.push(Action::QuickConnect);
            }
            if tool(
                ui,
                "▶",
                green,
                size,
                "Connect selected session",
                !selected.is_empty(),
            ) {
                actions.push(Action::Connect(selected.clone()));
            }
            if tool(ui, "⟳", sky, size, "Reconnect", dropped) {
                actions.push(Action::Reconnect);
            }
            if tool(ui, "⏹", theme::error(), size, "Disconnect", alive) {
                actions.push(Action::Disconnect);
            }
            ui.separator();
            if tool(
                ui,
                "📁",
                amber,
                size,
                "Open SFTP",
                target.as_ref().is_some_and(|s| s.is_ssh() || s.is_ftp()),
            ) && let Some(session) = target
            {
                actions.push(Action::Files(session));
            }
            if tool(ui, "🔑", gray, size, "Key generator", true) {
                actions.push(Action::Options(Page::Tools));
            }
            if tool(ui, "⚙", gray, size, "Global Options", true) {
                actions.push(Action::Options(Page::Credentials));
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if fold_button(ui, true, "Hide the toolbar") {
                    actions.push(Action::ToggleToolbar);
                }
                self.end_buttons(ui, size * 0.8 + 4.0, actions);
            });
        });
    }

    /// The Sessions Hub, the server status and the lock: at the right end of
    /// the toolbar, or of the menu bar when the toolbar is hidden. Added in a
    /// right-to-left layout, so the lock comes first.
    fn end_buttons(&self, ui: &mut egui::Ui, size: f32, actions: &mut Vec<Action>) {
        let icons = crate::iconset::current(ui);
        let amber = theme::warn();
        let hub_open = self
            .tabs
            .get(self.active)
            .is_some_and(|t| matches!(t.content, Content::Hub));
        // The drawn padlock is the line icon; other styles have a picture.
        let lock_tip = "Lock (Ctrl+Shift+L)";
        let shown = self.settings.toolbar_visible;
        let locked = if shown
            && (!crate::iconset::is_plain(&icons.style) || icons.map.contains_key("Lock xTemir"))
        {
            let size = icons.tool_size();
            tool(ui, "🔒", amber, size, lock_tip, self.vault.is_some())
        } else {
            lock_button(ui, size, amber, lock_tip, self.vault.is_some())
        };
        if locked {
            actions.push(Action::Lock);
        }
        if self.settings.status.enabled {
            let id = self.tabs.get(self.active).map(|t| t.id);
            let on = id.is_some_and(|id| self.status.visible(&self.settings.status, id));
            if crate::status::button(ui, size, theme::ok(), "Server status", on) {
                actions.push(Action::Status);
            }
        }
        if self.settings.hub.enabled
            && hub_button(
                ui,
                size,
                crate::menu::accent(),
                "Modern Hub",
                true,
                hub_open,
            )
        {
            actions.push(Action::Hub);
        }
    }

    /// The saved session a tab was opened from.
    fn saved_index(&self, session: &Session) -> Option<usize> {
        self.store
            .sessions
            .iter()
            .position(|s| s.name == session.name && s.host == session.host)
    }

    /// Gives new colours to a tab's session (or a saved session) and to every
    /// open tab of it. Saved sessions keep them.
    pub fn set_style(&mut self, target: &ColorTarget, style: TabStyle) {
        let key = match target {
            ColorTarget::Tab(id) => self
                .tabs
                .iter()
                .find(|t| t.id == *id)
                .map(|t| (t.session.name.clone(), t.session.host.clone())),
            ColorTarget::Session(i) => self
                .store
                .sessions
                .get(*i)
                .map(|s| (s.name.clone(), s.host.clone())),
            ColorTarget::Group(folder) => {
                self.store.set_group_style(folder, style);
                self.save();
                return;
            }
        };
        let Some((name, host)) = key else {
            return;
        };
        for tab in &mut self.tabs {
            if tab.session.name == name && tab.session.host == host {
                tab.session.style = style.clone();
            }
        }
        if let Some(saved) = self
            .store
            .sessions
            .iter_mut()
            .find(|s| s.name == name && s.host == host)
        {
            saved.style = style;
            self.save();
        }
    }

    /// After a session was changed in its properties, its open tabs take the
    /// new colours and group.
    pub fn session_changed(&mut self, old: &Session, new: &Session) {
        for tab in &mut self.tabs {
            if tab.session.name == old.name && tab.session.host == old.host {
                tab.session.style = new.style.clone();
                tab.session.highlight = new.highlight;
                tab.session.folder = new.folder.clone();
            }
        }
    }

    /// Groups as submenus and the sessions in them as entries.
    pub(crate) fn quick_menu(
        &self,
        ui: &mut egui::Ui,
        parent: &str,
        folders: &[String],
        actions: &mut Vec<Action>,
    ) {
        for folder in folders {
            let (up, name) = match folder.rsplit_once('/') {
                Some((up, name)) => (up, name),
                None => ("", folder.as_str()),
            };
            if up != parent {
                continue;
            }
            ui.menu_button(name, |ui| {
                self.quick_menu(ui, folder, folders, actions);
            });
        }
        for session in self.store.sessions.iter().filter(|s| s.folder == parent) {
            if ui.button(&session.name).clicked() {
                actions.push(Action::Connect(vec![session.clone()]));
                ui.close();
            }
        }
    }

    /// The bottom bar has nothing to say without a session tab (and no
    /// pending prefix key), so it is not drawn at all then.
    fn status_bar_wanted(&self) -> bool {
        self.prefix_until
            .is_some_and(|t| t > std::time::Instant::now())
            || self
                .tabs
                .get(self.active)
                .is_some_and(|t| !matches!(t.content, Content::Dashboard | Content::Hub))
    }

    fn status_bar(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            if self.prefix_until.is_some_and(|t| t > std::time::Instant::now()) {
                ui.colored_label(
                    ui.visuals().selection.bg_fill,
                    crate::lang::tr("prefix:  %  split | \"  split -  arrows/o  move | x  close | z  zoom | c  new | n p  tabs"),
                );
                return;
            }
            if matches!(tab.content, Content::Dashboard | Content::Hub) {
                return;
            }
            let s = &tab.session;
            let at = if s.user.is_empty() { "" } else { "@" };
            if !s.is_local() {
                // Connection state: green connected, yellow connecting, red lost.
                let phase = tab.phase();
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, phase.dot_color());
                resp.on_hover_text(crate::lang::tr(phase.label()));
            }
            if s.is_local() {
                ui.label(crate::lang::tr("Local terminal"));
            } else if s.is_serial() {
                ui.label(format!(
                    "{} {} {}{}{}",
                    s.serial_port,
                    s.baud,
                    s.data_bits,
                    s.parity
                        .chars()
                        .next()
                        .map_or('n', |c| c.to_ascii_uppercase()),
                    s.stop_bits
                ));
            } else {
                ui.label(format!("{}{at}{}:{}", s.user, s.host, s.port));
            }
            if s.is_ssh() {
                ui.separator();
                let sftp = matches!(tab.content, Content::Files(_));
                let name = ssh::negotiated_cipher(s, sftp)
                    .map(|c| ssh::cipher_short(&c))
                    .unwrap_or_else(|| "…".into());
                let choice = ssh::cipher_label(&s.cipher);
                ui.label(format!(
                    "{}: {name}{}",
                    crate::lang::tr(if sftp { "SFTP cipher" } else { "SSH cipher" }),
                    if s.cipher.is_empty() {
                        String::new()
                    } else {
                        format!(" ({choice})")
                    }
                ))
                .on_hover_text(crate::lang::tr(
                    "The cipher the connection negotiates; change it next to Reconnect",
                ));
            }
            if !s.folder.is_empty() && !s.is_local() {
                ui.separator();
                ui.label(&s.folder);
            }
            if s.legacy_algorithms.resolve(self.settings.legacy_ssh) {
                ui.separator();
                ui.label(crate::lang::tr("legacy algorithms"));
            }
            if s.x11 {
                ui.separator();
                ui.label("X11");
            }
            if let Some(alert) = s.alert_tag() {
                ui.separator();
                let c = crate::config::def_color(&alert);
                ui.label(egui::RichText::new(alert.name.clone()).strong().color(c));
            }
            // A file transfer, of this tab or another one.
            let transfer = self.tabs.iter().find_map(|t| match &t.content {
                Content::Files(view) => view.transfer_status(),
                _ => None,
            });
            let terminal = tab.content.terminal().map(|t| t.size());
            if transfer.is_some() || terminal.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(size) = terminal {
                        let current = self.term_type_of(Some(&tab.session));
                        ui.menu_button(current.clone(), |ui| {
                            for t in crate::config::TERM_TYPES {
                                if ui.selectable_label(current == *t, *t).clicked() {
                                    actions.push(Action::SetTerm(t.to_string()));
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text(crate::lang::tr(
                            "Terminal type (TERM); applies on the next connect or Reconnect",
                        ));
                        ui.separator();
                        ui.label(crate::lang::msg(&format!("{} Rows, {} Cols", size.rows, size.cols)));
                    }
                    if let Some((upload, done, text)) = transfer {
                        if terminal.is_some() {
                            ui.separator();
                        }
                        ui.label(crate::lang::msg(&text));
                        ui.add(
                            egui::ProgressBar::new(done)
                                .desired_width(110.0)
                                .desired_height(6.0)
                                .fill(crate::menu::accent()),
                        );
                        ui.label(if upload {
                            format!("⬆ {}", crate::lang::tr("Uploading"))
                        } else {
                            format!("⬇ {}", crate::lang::tr("Downloading"))
                        });
                    }
                });
            }
        });
    }

    /// Paints a chevron pointing left or right.
    pub(crate) fn chevron(ui: &egui::Ui, center: egui::Pos2, left: bool, color: Color32) {
        let d = if left { -1.0 } else { 1.0 };
        let points = vec![
            center + egui::vec2(-2.0 * d, -4.0),
            center + egui::vec2(2.0 * d, 0.0),
            center + egui::vec2(-2.0 * d, 4.0),
        ];
        ui.painter()
            .add(egui::Shape::line(points, egui::Stroke::new(1.6, color)));
    }

    /// The narrow strip that stands for a folded Session Manager: a click
    /// opens it again.
    fn rail(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let rect = ui.max_rect();
        let response = ui
            .interact(rect, ui.scope_id().with("rail"), Sense::click())
            .on_hover_text(crate::lang::tr("Show the Session Manager"));
        let visuals = ui.visuals().clone();
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let color = if hovered {
            visuals.strong_text_color()
        } else {
            visuals.text_color()
        };
        // An arrow at the top, pointing to where it opens.
        let top = egui::pos2(rect.center().x, rect.top() + 16.0);
        ui.painter().circle_filled(
            top,
            9.0,
            if hovered {
                visuals.selection.bg_fill
            } else {
                visuals.widgets.inactive.weak_bg_fill
            },
        );
        Self::chevron(
            ui,
            top,
            self.settings.manager_right,
            if hovered {
                visuals.selection.stroke.color
            } else {
                color
            },
        );
        let galley = ui.painter().layout_no_wrap(
            crate::lang::tr("Sessions"),
            egui::FontId::proportional(13.0),
            color,
        );
        // Text reads from the bottom up.
        let pos = egui::pos2(
            rect.center().x - galley.size().y / 2.0,
            rect.top() + 40.0 + galley.size().x,
        );
        ui.painter().add(
            egui::epaint::TextShape::new(pos, galley, color)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        // New session, just under the words.
        let plus = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, pos.y + 22.0),
            egui::vec2(22.0, 22.0),
        );
        let add = ui
            .interact(plus, ui.scope_id().with("rail new"), Sense::click())
            .on_hover_text(crate::lang::tr("New Session…"));
        ui.painter().text(
            plus.center(),
            egui::Align2::CENTER_CENTER,
            "+",
            egui::FontId::proportional(18.0),
            if add.hovered() {
                visuals.selection.bg_fill
            } else {
                color
            },
        );
        if add.clicked() {
            actions.push(Action::New(String::new()));
        } else if response.clicked() {
            self.settings.sidebar_pinned = true;
            self.save_settings();
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // The header of the terminal's right-click menu: which tab it is.
        if let Some(i) = Some(self.active).filter(|&i| i < self.tabs.len()) {
            let labels = self.tab_labels();
            let tab = &self.tabs[i];
            let dot = crate::tabcolor::tab_color(&self.store.style_of(&tab.session))
                .unwrap_or(tab.status_color());
            let header = crate::view::MenuHeader {
                dot,
                name: labels.get(i).cloned().unwrap_or_default(),
                detail: menu_detail(&tab.session),
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::unique("terminal menu header"), header));
        }
        let blocked = self.dialog.is_some();
        let grab = !blocked && std::mem::take(&mut self.focus_terminal);
        // Each tab may have colours of its own (its session's or its group's).
        let style = self
            .tabs
            .get(self.active)
            .map(|t| self.store.style_of(&t.session))
            .unwrap_or_default();
        let mut scheme = crate::tabcolor::scheme(&style, &self.settings.scheme);
        scheme.background = scheme
            .background
            .gamma_multiply(f32::from(self.settings.terminal_opacity.clamp(20, 100)) / 100.0);
        let scheme = &scheme;
        let font_size = self.settings.font_size;
        // Everything except a terminal sits on the ordinary panel colour.
        let shell = matches!(
            self.tabs.get(self.active).map(|t| &t.content),
            Some(Content::Shell {
                terminal: Ok(_),
                ..
            }) | Some(Content::Split(_))
        );
        if !shell {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            // No session open: an empty page, Quick Connect is on the toolbar.
            return;
        };
        if matches!(tab.content, Content::Dashboard) {
            self.dashboard(ui, actions);
            return;
        }
        if matches!(tab.content, Content::Hub) {
            self.hub(ui, actions);
            return;
        }
        let id = tab.id;
        if matches!(tab.content, Content::Asleep { .. }) {
            crate::tabs::restore::asleep_page(ui, id, &tab.title(), actions);
            return;
        }
        let mut menu = None;
        // A band above the terminal of a coloured session: which one it is.
        let cfg = self.settings.tag_cfg.clone();
        let is_shell = matches!(
            &tab.content,
            Content::Shell {
                terminal: Ok(_),
                ..
            } | Content::Split(_)
        );
        let alert = if is_shell {
            tab.session.alert_tag()
        } else {
            None
        };
        let show_banner = alert.as_ref().is_some_and(|a| a.banner) && cfg.banner_on;
        let show_border = alert.as_ref().is_some_and(|a| a.border) && cfg.border_on_alert;
        let locked = cfg.confirm_typing && alert.is_some() && !tab.typing_ok;
        crate::view::set_copy_paste(&self.settings);
        crate::view::set_confirm_all_paste(cfg.alert_paste && alert.is_some());
        crate::view::set_highlight(tab.session.highlight.resolve(self.settings.highlight));
        let band = match &tab.content {
            Content::Shell {
                terminal: Ok(_), ..
            }
            | Content::Split(_)
                if tab.session.is_ssh()
                    && (show_banner || locked || crate::tabcolor::tab_color(&style).is_some()) =>
            {
                let color = if let Some(a) = alert.as_ref().filter(|_| show_banner || locked) {
                    crate::config::def_color(a)
                } else {
                    crate::tabcolor::tab_color(&style).unwrap_or(theme::current().weak_text)
                };
                Some((
                    color,
                    tab.phase().dot_color(),
                    tab.title(),
                    menu_detail(&tab.session),
                ))
            }
            _ => None,
        };
        let banner_text = alert
            .as_ref()
            .map(|a| {
                if a.banner_text.trim().is_empty() {
                    cfg.banner_text.clone()
                } else {
                    a.banner_text.clone()
                }
            })
            .unwrap_or_default();
        let mut unlock = false;
        let frame_top = ui.cursor().top();
        let info_line = band.clone().filter(|_| show_banner || locked);
        if let Some((color, dot, name, detail)) = band {
            let loud = show_banner || locked;
            let fill = if loud {
                color
            } else {
                color.gamma_multiply(0.22)
            };
            egui::Frame::new()
                .fill(fill)
                .corner_radius(egui::CornerRadius {
                    nw: 6,
                    ne: 6,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(egui::Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if loud {
                            if show_banner {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "⚠ {}",
                                        crate::lang::tr(&banner_text)
                                    ))
                                    .strong()
                                    .color(theme::on(color)),
                                );
                            }
                            if locked {
                                ui.label(
                                    egui::RichText::new(crate::lang::tr("Typing is locked"))
                                        .color(theme::on(color)),
                                );
                                if crate::ui::secondary(ui, crate::lang::tr("Unlock")).clicked() {
                                    unlock = true;
                                }
                            }
                        } else {
                            let (d, _) =
                                ui.allocate_exact_size(egui::vec2(10.0, 14.0), Sense::hover());
                            ui.painter().circle_filled(d.center(), 4.0, dot);
                            ui.strong(name);
                            ui.weak(detail);
                        }
                    });
                });
        }
        if let Some((_, _, name, detail)) = &info_line
            && cfg.banner_show_host
        {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .inner_margin(egui::Margin::symmetric(10, 2))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.weak(format!("SSH: {detail}   |   {name}"));
                });
        }
        if unlock {
            tab.typing_ok = true;
        }
        // Server status banner, above the terminal of a connected SSH tab.
        if is_shell
            && tab.session.is_ssh()
            && self.status.visible(&self.settings.status, id)
            && tab.session.gateway.is_empty()
        {
            let detail = menu_detail(&tab.session);
            let title = tab.title();
            let out = crate::status::banner(
                ui,
                &mut self.status,
                &mut self.settings.status,
                &title,
                &detail,
            );
            if out.close {
                self.status.close(id);
            }
            if out.changed {
                actions.push(Action::StatusSaved);
            }
            if out.refresh {
                actions.push(Action::StatusRefresh);
            }
            if out.options {
                actions.push(Action::Options(Page::Status));
            }
        }
        let blocked = blocked || locked && !unlock;
        match &mut tab.content {
            Content::Shell {
                terminal: Ok(terminal),
                view: state,
                ..
            } => {
                // A plugin window inside the tab instead of the text view.
                let embedded = terminal.pid().filter(|_| {
                    self.plugins
                        .iter()
                        .any(|p| p.manifest.protocol == tab.session.protocol && p.embeds())
                });
                if let Some(frames) = terminal.pid().and_then(crate::frames::get) {
                    // The remote screen is drawn here; the plugin has no window.
                    let mut place = self.settings.rdp_bar;
                    let shown = ui
                        .push_id(id, |ui| frames.show(ui, !blocked, &mut place))
                        .inner;
                    if place != self.settings.rdp_bar {
                        self.settings.rdp_bar = place;
                        self.rdp_bar_unsaved = true;
                    }
                    if let Some(profile) = shown.save {
                        actions.push(Action::SaveRdp(tab.session.clone(), profile));
                    }
                    if shown.reconnect {
                        actions.push(Action::Reconnect);
                    }
                    return;
                }
                if let Some(pid) = embedded {
                    let rect = ui.available_rect_before_wrap();
                    ui.allocate_rect(rect, Sense::hover());
                    if terminal.is_running() {
                        if !blocked {
                            crate::embed::place(pid, rect, ui.ctx().pixels_per_point());
                        }
                        // The window is adopted a moment after it opens.
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(100));
                    } else {
                        ui.label(crate::lang::tr("The session has ended."));
                    }
                    return;
                }
                // Separate widget ids keep keyboard focus per tab.
                let output = ui
                    .push_id(id, |ui| {
                        view::show(ui, terminal, state, font_size, scheme, grab, blocked)
                    })
                    .inner;
                if let Some(text) = output.confirm_paste {
                    self.dialog = Some(Dialog::Paste { tab: id, text });
                }
                menu = output.menu;
                if show_border && let Some(a) = &alert {
                    let mut r = ui.max_rect();
                    r.min.y = frame_top;
                    ui.painter().rect_stroke(
                        r.shrink(1.0),
                        4.0,
                        egui::Stroke::new(2.0, crate::config::def_color(a)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            Content::Shell {
                terminal: Err(error),
                ..
            } => {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                ui.label(crate::lang::tr(
                    "xTemir uses the system OpenSSH client (`ssh`).",
                ));
            }
            Content::Split(panes) => {
                let shown = panes.show(ui, font_size, scheme, grab, blocked);
                if let Some(text) = shown.confirm_paste {
                    self.dialog = Some(Dialog::Paste { tab: id, text });
                }
                menu = shown.menu;
                if show_border && let Some(a) = &alert {
                    let mut r = ui.max_rect();
                    r.min.y = frame_top;
                    ui.painter().rect_stroke(
                        r.shrink(1.0),
                        4.0,
                        egui::Stroke::new(2.0, crate::config::def_color(a)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            Content::Files(files) => {
                files.set_external(
                    &self.settings.sftp_editor,
                    &self.settings.sftp_editor_extensions,
                );
                files.set_resume_file(self.path.with_file_name("interrupted.json"));
                files.skip_identical = self.settings.sftp_skip_identical;
                files.queue_panel = self.settings.sftp_queue_panel;
                files.col_type = self.settings.sftp_col_type;
                files.col_owner = self.settings.sftp_col_owner;
                files.start_text = self.settings.sftp_start_at.clone();
                files.exists_rule = self.settings.sftp_exists.clone();
                files.temp_dir = self.settings.sftp_temp_dir.clone();
                files.apply_hidden_default(self.settings.sftp_show_hidden);
                files.start_at = parse_time(&self.settings.sftp_start_at);
                let key = format!(
                    "{}@{}:{}",
                    tab.session.user, tab.session.host, tab.session.port
                );
                if !files.bookmarks_changed {
                    files.bookmarks = self
                        .settings
                        .sftp_bookmarks
                        .get(&key)
                        .cloned()
                        .unwrap_or_default();
                }
                crate::files::session::set_limit(u64::from(self.settings.sftp_limit_kbps) * 1024);
                crate::files::session::set_graph_minutes(self.settings.sftp_graph_minutes);
                crate::files::session::set_options(crate::files::session::Options {
                    mtime: self.settings.sftp_mtime,
                    verify: self.settings.sftp_verify,
                    mode: self.settings.sftp_mode.clone(),
                    exclude: self
                        .settings
                        .sftp_exclude
                        .split([',', ';', ' '])
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_string)
                        .collect(),
                });
                files.confirm_delete = self.settings.sftp_confirm_delete;
                files.double_click = self.settings.sftp_dblclick.clone();
                files.cipher = tab.session.cipher.clone();
                let event = ui.push_id(id, |ui| files.show(ui, !blocked)).inner;
                if files.bookmarks_changed {
                    files.bookmarks_changed = false;
                    actions.push(Action::Bookmarks(key, files.bookmarks.clone()));
                }
                match event {
                    Some(ViewEvent::Terminal) => {
                        actions.push(Action::Connect(vec![tab.session.clone()]));
                    }
                    Some(ViewEvent::Reconnect) => actions.push(Action::Reconnect),
                    Some(ViewEvent::SpeedLimit(kbps)) => actions.push(Action::SpeedLimit(kbps)),
                    Some(ViewEvent::GraphMinutes(m)) => actions.push(Action::GraphMinutes(m)),
                    Some(ViewEvent::Cipher(key)) => actions.push(Action::SetCipher(key)),
                    Some(ViewEvent::StartAt(time)) => actions.push(Action::StartAt(time)),
                    Some(ViewEvent::SkipIdentical(on)) => actions.push(Action::SkipIdentical(on)),
                    Some(ViewEvent::QueuePanel(on)) => actions.push(Action::QueuePanel(on)),
                    Some(ViewEvent::Columns(kind, owner)) => {
                        actions.push(Action::SftpColumns(kind, owner));
                    }
                    Some(ViewEvent::AuditSettings) => actions.push(Action::Options(Page::Audit)),
                    Some(ViewEvent::Sudo { password, retry }) => {
                        actions.push(Action::SftpSudo(password, retry));
                    }
                    None => {}
                }
            }
            Content::Dashboard | Content::Hub | Content::Asleep { .. } => {}
        }
        // The colour of the session frames its terminal.
        if shell && let Some(color) = crate::tabcolor::tab_color(&style) {
            theme::paint_terminal_frame(ui, ui.max_rect(), color);
        }
        // A password prompt of sudo, su or doas: a banner offers the KeePass password.
        if let Some(t) = tab.content.terminal()
            && tab.session.is_ssh()
            && t.exit_code().is_none()
            && !tab.session.password_entry().is_empty()
            && crate::escalate::is_prompt(
                &tab.session.escalation,
                &tab.session.escalation_prompt,
                &t.prompt_line(),
            )
        {
            let key = egui::Id::unique(("escalation closed", id));
            let row = t.cursor_row();
            let closed = ui.data(|d| d.get_temp::<i64>(key)) == Some(row);
            if !closed {
                let area = ui.max_rect();
                let (mut ask, mut close) = (false, false);
                egui::Area::new(ui.make_persistent_id(("escalation banner", id)))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(area.left() + 14.0, area.top() + 8.0))
                    .show(ui.ctx(), |ui| {
                        let fill = ui.visuals().window_fill;
                        let full = (area.width() - 28.0 - 26.0).max(200.0);
                        theme::card(
                            ui,
                            Some(theme::warn()),
                            fill,
                            true,
                            egui::Margin::symmetric(12, 8),
                            |ui| {
                                ui.set_min_width(full);
                                ui.horizontal(|ui| {
                                    ui.label(crate::lang::tr(
                                        "A password is asked. Enter it from KeePass?",
                                    ));
                                    ask = crate::menu::tool_button(ui, "", "Enter", true, false)
                                        .clicked();
                                    close = crate::menu::tool_button(ui, "", "Close", true, false)
                                        .clicked();
                                });
                            },
                        );
                    });
                if ask {
                    actions.push(Action::SendSudo);
                }
                if close {
                    ui.data_mut(|d| d.insert_temp(key, row));
                }
            }
        }
        // A cut connection: a banner at the bottom of the terminal says so.
        let lost = matches!(&tab.content, Content::Shell { terminal: Ok(t), .. }
            if tab.session.is_ssh() && (t.exit_code().is_some() || t.ended_by_server()));
        // Nothing printed yet by a running ssh: it is still connecting.
        let connecting = match &tab.content {
            Content::Shell {
                terminal: Ok(t), ..
            } if tab.session.is_ssh()
                && !lost
                && t.exit_code().is_none()
                && t.age() < std::time::Duration::from_secs(30) =>
            {
                let term = t.screen();
                let c = term.grid().cursor.point;
                (c.line.0 == 0 && c.column.0 == 0).then(|| t.age().as_secs())
            }
            _ => None,
        };
        if let Some(secs) = connecting {
            let area = ui.max_rect();
            let color = theme::info();
            let mut cancel = false;
            egui::Area::new(ui.make_persistent_id(("connecting banner", id)))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(area.left() + 14.0, area.bottom() - 10.0))
                .show(ui.ctx(), |ui| {
                    let fill = ui.visuals().window_fill;
                    let full = (area.width() - 28.0 - 26.0).max(200.0);
                    theme::card(
                        ui,
                        Some(color),
                        fill,
                        true,
                        egui::Margin::symmetric(12, 8),
                        |ui| {
                            ui.set_min_width(full);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(format!("{}… {secs} s", crate::lang::tr("Connecting")));
                                cancel = crate::menu::tool_button(ui, "", "Cancel", true, false)
                                    .clicked();
                            });
                        },
                    );
                });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
            if cancel {
                actions.push(Action::CloseTab(id));
            }
        }
        if lost {
            let area = ui.max_rect();
            let waiting = tab.retry_at.map(|at| {
                at.saturating_duration_since(std::time::Instant::now())
                    .as_secs()
                    + 1
            });
            let (mut now, mut stop, mut again, mut log) = (false, false, false, false);
            let mut cipher_pick = None;
            let mut allow_legacy = false;
            let legacy_hint = if tab.session.is_ssh() && !tab.session.legacy_algorithms.is_on() {
                tab.content
                    .terminal()
                    .and_then(|t| ssh::negotiation_failure(&t.connection_log()))
            } else {
                None
            };
            let warn = theme::warn();
            egui::Area::new(ui.make_persistent_id(("connection banner", id)))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(area.left() + 14.0, area.bottom() - 10.0))
                .show(ui.ctx(), |ui| {
                    let fill = ui.visuals().window_fill;
                    let full = (area.width() - 28.0 - 26.0).max(200.0);
                    theme::card(
                        ui,
                        Some(warn),
                        fill,
                        true,
                        egui::Margin::symmetric(12, 8),
                        |ui| {
                            ui.set_min_width(full);
                            ui.horizontal(|ui| {
                                ui.colored_label(warn, "⚠");
                                if let Some(secs) = waiting {
                                    ui.label(format!(
                                        "{} {}/{AUTO_TRIES}, {secs} s",
                                        crate::lang::tr("Reconnecting"),
                                        tab.retries + 1
                                    ));
                                    now = crate::menu::tool_button(ui, "", "Now", true, false)
                                        .clicked();
                                    stop = crate::menu::tool_button(ui, "", "Stop", true, false)
                                        .clicked();
                                } else {
                                    ui.label(crate::lang::tr("Disconnected"));
                                    again =
                                        crate::menu::tool_button(ui, "", "Reconnect", true, false)
                                            .clicked();
                                    if tab.session.is_ssh() {
                                        cipher_pick = crate::menu::cipher_combo(
                                            ui,
                                            ("cipher", id),
                                            &tab.session.cipher,
                                        );
                                    }
                                    log = crate::menu::tool_button(ui, "", "Log", true, false)
                                        .clicked();
                                }
                            });
                            if let Some((option, names)) = &legacy_hint {
                                ui.horizontal(|ui| {
                                    ui.colored_label(warn, format!(
                                        "{} ({option}: {})",
                                        crate::lang::tr("The server only offers old algorithms"),
                                        names.join(", ")
                                    ));
                                });
                                ui.horizontal(|ui| {
                                    allow_legacy = crate::menu::tool_button(
                                        ui, "", "Allow legacy for this host", true, false)
                                        .on_hover_text(crate::lang::tr(
                                            "These algorithms are weak. Saved for this host only, then reconnects."))
                                        .clicked();
                                });
                            }
                        },
                    );
                });
            if now {
                tab.retry_at = Some(std::time::Instant::now());
            }
            if stop {
                tab.retry_at = None;
                tab.retries = AUTO_TRIES;
            }
            if let Some(key) = cipher_pick {
                actions.push(Action::SetCipher(key));
            }
            if again {
                actions.push(Action::Reconnect);
            }
            if allow_legacy {
                actions.push(Action::AllowLegacy(id));
            }
            if log {
                actions.push(Action::ShowLog(id));
            }
        }
        match menu {
            Some(view::Menu::Split(side)) => actions.push(Action::Pane(PaneCmd::Split(side))),
            Some(view::Menu::ClosePane) => actions.push(Action::Pane(PaneCmd::Close)),
            Some(view::Menu::Rename) => actions.push(Action::Rename(id)),
            Some(view::Menu::Settings) => actions.push(Action::SessionSettings(id)),
            Some(view::Menu::Paste) => {
                self.focus_terminal = true;
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            Some(view::Menu::Sudo) => actions.push(Action::SendSudo),
            Some(view::Menu::Reconnect) => actions.push(Action::Reconnect),
            Some(view::Menu::Log) => actions.push(Action::ShowLog(id)),
            Some(view::Menu::Color) => actions.push(Action::SetColor(ColorTarget::Tab(id))),
            Some(view::Menu::QuickColor(c)) => actions.push(Action::QuickColor(id, c)),
            None => {}
        }
    }

    /// Tray icon: its menu, and hiding the window into it.
    fn tray_tick(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() {
            return;
        }
        if crate::tray::take_lock() {
            self.lock_screen();
        }
        if crate::tray::take_quit() {
            self.quit_from_tray = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let (closing, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.close_requested(), v.minimized == Some(true))
        });
        if closing && self.settings.tray_close && !self.quit_from_tray {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            crate::tray::hide_window();
        } else if minimized && self.settings.tray_minimize {
            crate::tray::hide_window();
        }
        if closing {
            self.quit_from_tray = false;
        }
    }

    /// Locks the screen when it has been idle for the time set in Options.
    fn watch_idle(&mut self, ctx: &egui::Context) {
        let active = ctx.input(|i| {
            !i.events.is_empty()
                || i.pointer.delta() != egui::Vec2::ZERO
                || i.smooth_scroll_delta != egui::Vec2::ZERO
        });
        if active || self.screen_lock.is_some() {
            self.last_input = std::time::Instant::now();
        }
        let minutes = self.settings.lock_minutes;
        if minutes == 0 || self.vault.is_none() || self.screen_lock.is_some() {
            return;
        }
        let limit = std::time::Duration::from_secs(u64::from(minutes) * 60);
        let idle = self.last_input.elapsed();
        if idle >= limit {
            self.lock_screen();
        } else {
            ctx.request_repaint_after(limit - idle);
        }
    }

    /// Hides the tabs behind the master password. Connections keep running.
    pub fn lock_screen(&mut self) {
        if self.vault.is_none() {
            self.dialog = Some(Dialog::Message(
                "Set a master password first (Options > Session > Master Password): \
                 it is what unlocks xTemir again."
                    .into(),
            ));
            return;
        }
        self.dialog = None;
        crate::audit::log("screen locked", "");
        self.screen_lock = Some(ScreenLock::default());
    }

    fn lock_screen_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(lock), Some(vault)) = (&mut self.screen_lock, &self.vault) else {
            self.screen_lock = None;
            return;
        };
        let mut open = false;
        egui::CentralPanel::default().show(ui, |ui| {
            let submit = lock_card(
                ui,
                &crate::lang::tr("Your connections are still running. Enter the master password."),
                &mut lock.password,
                &mut lock.reveal,
                &lock.error,
            );
            if submit {
                if vault.matches(&lock.password) {
                    open = true;
                } else {
                    lock.error = crate::lang::tr("The password is wrong.");
                    lock.password = Zeroizing::default();
                }
            }
        });
        if open {
            crate::audit::log("screen unlocked", "");
            self.screen_lock = None;
            self.focus_terminal = true;
            ui.ctx().request_repaint();
        }
    }

    fn unlock_screen(&mut self, ui: &mut egui::Ui) {
        let Some(locked) = &mut self.locked else {
            return;
        };
        let mut unlocked = None;
        egui::CentralPanel::default().show(ui, |ui| {
            let submit = lock_card(
                ui,
                &crate::lang::tr("Enter the master password."),
                &mut locked.password,
                &mut locked.reveal,
                &locked.error,
            );
            if submit {
                match Store::unlock(&locked.envelope, &locked.password) {
                    Ok(result) => unlocked = Some(result),
                    Err(e) => {
                        locked.error = format!("{e}");
                        locked.password = Zeroizing::default();
                    }
                }
            }
        });
        if let Some((store, vault)) = unlocked {
            let password = std::mem::take(&mut self.locked.as_mut().unwrap().password);
            self.set_master(Some(&password));
            self.store = store;
            self.vault = Some(vault);
            self.locked = None;
            ui.ctx().request_repaint();
        }
    }

    /// tmux style: the prefix key, then one key.
    ///
    /// `%` and `"` split, arrows and `o` move, `x` closes, `z` zooms, `c` opens a
    /// local terminal, `n` and `p` change tab, the prefix again sends it on.
    fn pane_keys(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        use egui::Event;
        let Some((key, byte)) = (match self.settings.pane_prefix.as_str() {
            "ctrl+b" => Some((Key::B, 0x02u8)),
            "ctrl+a" => Some((Key::A, 0x01)),
            "ctrl+space" => Some((Key::Space, 0x00)),
            _ => None,
        }) else {
            self.prefix_until = None;
            return;
        };
        let has_terminal = self
            .tabs
            .get(self.active)
            .is_some_and(|t| !matches!(t.content, Content::Files(_)));
        if !has_terminal {
            self.prefix_until = None;
            return;
        }
        let now = std::time::Instant::now();
        let armed = self.prefix_until.is_some_and(|t| t > now);
        if !armed {
            self.prefix_until = None;
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key)) {
                self.prefix_until = Some(now + std::time::Duration::from_secs(3));
                ctx.request_repaint_after(std::time::Duration::from_secs(3));
            }
            return;
        }
        // Take the keys that come now, so that they do not reach the program.
        let events: Vec<Event> = ctx.input_mut(|i| {
            let (keys, rest) = std::mem::take(&mut i.events)
                .into_iter()
                .partition(|e| matches!(e, Event::Key { .. } | Event::Text(_)));
            i.events = rest;
            keys
        });
        for event in events {
            let command = match &event {
                Event::Key {
                    key: k,
                    pressed: true,
                    modifiers,
                    ..
                } => match k {
                    _ if *k == key && modifiers.ctrl => {
                        if let Some(t) = self
                            .tabs
                            .get(self.active)
                            .and_then(|t| t.content.terminal())
                        {
                            t.send(vec![byte]);
                        }
                        Some(None)
                    }
                    Key::ArrowLeft => Some(Some(PaneCmd::Go(Dir::Left))),
                    Key::ArrowRight => Some(Some(PaneCmd::Go(Dir::Right))),
                    Key::ArrowUp => Some(Some(PaneCmd::Go(Dir::Up))),
                    Key::ArrowDown => Some(Some(PaneCmd::Go(Dir::Down))),
                    Key::Escape => Some(None),
                    _ => None,
                },
                Event::Text(text) => match text.as_str() {
                    "%" => Some(Some(PaneCmd::Split(true))),
                    "\"" => Some(Some(PaneCmd::Split(false))),
                    "o" => Some(Some(PaneCmd::Next)),
                    "x" => Some(Some(PaneCmd::Close)),
                    "z" => Some(Some(PaneCmd::Zoom)),
                    "c" => {
                        actions.push(Action::LocalTerminal);
                        Some(None)
                    }
                    "n" | "p" => {
                        let n = self.tabs.len();
                        if n > 0 {
                            self.active = (self.active + if text == "n" { 1 } else { n - 1 }) % n;
                        }
                        Some(None)
                    }
                    d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                        let at = usize::from(d.as_bytes()[0] - b'0');
                        // Like tmux windows: 1 is the first tab.
                        if at >= 1 && at <= self.tabs.len() {
                            self.active = at - 1;
                        }
                        Some(None)
                    }
                    _ => Some(None),
                },
                _ => None,
            };
            if let Some(command) = command {
                self.prefix_until = None;
                if let Some(command) = command {
                    actions.push(Action::Pane(command));
                }
                self.focus_terminal = true;
                break;
            }
        }
    }

    /// Shortcuts that must not reach the remote shell.
    /// The shortcut of an action as shown in menus, like `Ctrl+Shift+W`;
    /// empty when it is switched off.
    pub fn shortcut_text(&self, id: &str) -> String {
        keybind::combo(&self.settings.keys, id).map_or_else(String::new, |c| c.label())
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.dialog.is_some() {
            return;
        }
        self.pane_keys(ctx, actions);
        let mut list: Vec<(&'static str, keybind::Combo)> = [
            "new_local",
            "lock",
            "close_tab",
            "next_tab",
            "prev_tab",
            "reopen_tab",
        ]
        .into_iter()
        .filter_map(|id| keybind::combo(&self.settings.keys, id).map(|c| (id, c)))
        .collect();
        keybind::by_weight(&mut list);
        let (mut previous, mut next, mut close) = (false, false, false);
        for (id, combo) in list {
            if ctx.input_mut(|i| i.consume_key(combo.modifiers(), combo.key)) {
                match id {
                    "new_local" => actions.push(Action::LocalTerminal),
                    "lock" => actions.push(Action::Lock),
                    "close_tab" => close = true,
                    "next_tab" => next = true,
                    "reopen_tab" => actions.push(Action::ReopenTab),
                    _ => previous = true,
                }
            }
        }
        self.tab_number_keys(ctx);
        let n = self.tabs.len();
        if n > 0 && (previous || next) {
            self.active = (self.active + if next { 1 } else { n - 1 }) % n;
            self.focus_terminal = true;
        }
        // A pinned tab is not closed by the keyboard, only from its menu.
        if close
            && let Some(tab) = self.tabs.get(self.active)
            && !tab.pinned
        {
            actions.push(Action::CloseTab(tab.id));
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_tabs();
        crate::audit::log("exit", "");
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // See-through only when the terminal is meant to be; otherwise the
        // window is as solid as any other.
        if self.settings.terminal_opacity < 100 {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.locked.is_some() {
            self.unlock_screen(ui);
            return;
        }
        // The terminal view reads its copy and paste keys from here.
        let view_keys = keybind::ViewKeys {
            copy: keybind::combo(&self.settings.keys, "copy"),
            paste: keybind::combo(&self.settings.keys, "paste"),
            right_paste: self.settings.right_click_paste,
            plain_paste: self.settings.plain_paste,
            paste_delay: self.settings.paste_delay_ms,
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, view_keys));
        let menu_icons = crate::iconset::MenuIcons {
            dir: crate::icons::dir_of(&self.path),
            style: self.settings.icon_style.clone(),
            map: self.settings.menu_icons.clone(),
            size: self.settings.icon_size.clone(),
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, menu_icons));
        crate::kindicon::set_tabler(self.settings.sessions_look.icon_set == 1);
        self.watch_idle(&ctx);
        if self.screen_lock.is_some() {
            // The connections go on behind the lock.
            self.anti_idle(&ctx);
            self.poll_files();
            self.host_run_tick(&ctx);
            self.lock_screen_ui(ui);
            crate::embed::finish();
            return;
        }
        let mut actions = Vec::new();
        self.open_keepass_with_master();
        self.poll_update();
        self.poll_key_job();
        self.save_typed_passwords();
        self.auto_reconnect(&ctx);
        self.anti_idle(&ctx);
        // A program left open for days looks again now and then.
        if self.settings.check_updates
            && self.update_rx.is_none()
            && self.update_last.elapsed() > std::time::Duration::from_secs(6 * 3600)
        {
            self.start_update_check(&ctx);
        }

        self.poll_files();
        let layout = match self.tabs.get(self.active) {
            Some(t) => self.settings.keyboard.with_session(
                &t.session.key_backspace,
                &t.session.key_home_end,
                &t.session.key_function,
            ),
            None => self.settings.keyboard,
        };
        crate::keys::set_layout(layout);
        crate::audit::configure(
            &self.settings_dir(),
            self.settings.audit_on,
            self.settings.audit_max_mb,
        );
        self.tray_tick(&ctx);
        self.status_tick(&ctx);
        self.host_run_tick(&ctx);
        self.backups_tick(&ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_confirmed
            && self.tabs.iter().any(Tab::is_running)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Quit);
        }
        self.shortcuts(&ctx, &mut actions);

        // "Full Screen" of a remote desktop: the window fills the screen and
        // only the picture (with its own bar) is shown.
        let rdp_full = crate::frames::take_full();
        if rdp_full != self.rdp_full {
            self.rdp_full = rdp_full;
            if rdp_full {
                self.was_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            }
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(rdp_full || self.was_fullscreen));
        }
        if !rdp_full {
            egui::Panel::top("menu").show(ui, |ui| {
                self.menu(ui, &mut actions);
            });
            if self.settings.toolbar_visible {
                egui::Panel::top("toolbar").show(ui, |ui| {
                    ui.add_space(1.0);
                    self.toolbar(ui, &mut actions);
                    ui.add_space(1.0);
                });
            }
            self.recover_banner(ui);
            self.update_banner(ui);
        }
        if !rdp_full && self.status_bar_wanted() {
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, &mut actions));
        }
        let right = self.settings.manager_right;
        let side_panel = |id: &str| {
            if right {
                egui::Panel::right(id)
            } else {
                egui::Panel::left(id)
            }
        };
        if rdp_full {
        } else if !self.settings.sessions_enabled {
        } else if self.show_manager
            && (self.settings.sidebar_pinned
                || (self.settings.hub.panel_open
                    && self
                        .tabs
                        .get(self.active)
                        .is_some_and(|t| matches!(t.content, Content::Hub))))
        {
            self.sessions_panel(ui, &mut actions);
        } else if self.show_manager {
            side_panel("rail")
                .exact_size(30.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(ui.visuals().faint_bg_color))
                .show(ui, |ui| self.rail(ui, &mut actions));
        }
        // After the sessions list: it lies under the terminal only.
        if !rdp_full && self.status_bar_wanted() && self.snippets_panel_wanted() {
            self.snippets_panel(ui, &mut actions);
        }
        self.watch_news();
        // Without tabs the bar stays while a closed one can be brought back.
        if !(self.tabs.is_empty() && self.closed_tabs.is_empty()) && !rdp_full {
            let side = self.settings.tab_bar;
            let fill = self.tab_theme.on(&theme::current()).bar;
            let frame = |left: i8, right: i8, top: i8, bottom: i8| {
                egui::Frame::new().fill(fill).inner_margin(egui::Margin {
                    left,
                    right,
                    top,
                    bottom,
                })
            };
            let panel = match side {
                Side::Top => egui::Panel::top("tabs").frame(frame(4, 4, 3, 0)),
                Side::Bottom => egui::Panel::bottom("tabs").frame(frame(4, 4, 0, 3)),
                Side::Left => egui::Panel::left("tab list").frame(frame(4, 3, 4, 4)),
                Side::Right => egui::Panel::right("tab list").frame(frame(3, 4, 4, 4)),
            };
            let panel = if side.is_vertical() {
                panel
                    .resizable(true)
                    .default_size(200.0)
                    .size_range(130.0..=420.0)
            } else {
                panel
            };
            panel.show(ui, |ui| self.tab_bar(ui, &mut actions));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.central(ui, &mut actions));
        self.host_run_window(&ctx, &mut actions);
        crate::embed::finish();
        // Not at every step of a drag of the remote desktop bar.
        if self.rdp_bar_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.rdp_bar_unsaved = false;
            self.save_settings();
        }

        for action in actions {
            self.run(action, &ctx);
        }
        self.dialogs(&ctx);
        if self.dialog.is_none() {
            // Opened, or given up in a question: the next tab is a new one.
            self.landing = None;
        }
        self.keep_tabs(&ctx);
    }
}

/// Closes the connection of a tab (or of every pane in it).
fn kill_content(content: &mut Content) {
    match content {
        Content::Shell {
            terminal: Ok(t), ..
        } => t.kill(),
        Content::Split(p) => p.kill(),
        Content::Files(files) => files.disconnect(),
        _ => {}
    }
}

/// What the header of a tab's right-click menu shows beside its name.
pub(crate) fn menu_detail(s: &Session) -> String {
    if s.is_local() {
        crate::lang::tr("Local terminal")
    } else if s.is_serial() {
        s.serial_port.clone()
    } else if s.user.is_empty() {
        s.host.clone()
    } else {
        format!("{}@{}", s.user, s.host)
    }
}

/// A thin one-color outline icon for the toolbar, drawn at `c`.
pub(crate) fn outline_icon(p: &egui::Painter, c: egui::Pos2, tip: &str, color: Color32) {
    outline_icon_scaled(p, c, tip, color, 1.0);
}

/// The same icon, `k` times as large.
pub(crate) fn outline_icon_scaled(
    p: &egui::Painter,
    c: egui::Pos2,
    tip: &str,
    color: Color32,
    k: f32,
) {
    let st = egui::Stroke::new(1.4 * k.max(0.8), color);
    let pt = |x: f32, y: f32| egui::pos2(c.x + x * k, c.y + y * k);
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    };
    let boxr = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(
            egui::Rect::from_min_max(pt(x0, y0), pt(x1, y1)),
            r * k,
            st,
            egui::StrokeKind::Middle,
        );
    };
    match tip {
        "New Local Terminal" => {
            boxr(-8.0, -7.0, 8.0, 7.0, 3.0);
            line((-5.0, -2.0), (-2.0, 0.5));
            line((-2.0, 0.5), (-5.0, 3.0));
            line((0.0, 3.0), (4.0, 3.0));
        }
        "Quick Connect…" => {
            p.add(egui::Shape::line(
                vec![
                    pt(2.0, -8.0),
                    pt(-5.0, 1.0),
                    pt(0.0, 1.0),
                    pt(-2.0, 8.0),
                    pt(5.0, -2.0),
                    pt(0.0, -2.0),
                    pt(2.0, -8.0),
                ],
                st,
            ));
        }
        "Connect selected session" => {
            p.add(egui::Shape::closed_line(
                vec![pt(-4.0, -7.0), pt(-4.0, 7.0), pt(7.0, 0.0)],
                st,
            ));
        }
        "Reconnect" => {
            let pts: Vec<egui::Pos2> = (0..=22)
                .map(|i| {
                    let a = (40.0 + i as f32 * 13.5).to_radians();
                    pt(7.0 * a.cos(), -7.0 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, st));
            line((6.0, -8.0), (6.5, -3.0));
            line((6.5, -3.0), (1.5, -3.5));
        }
        "Disconnect" => boxr(-6.0, -6.0, 6.0, 6.0, 2.0),
        "Open SFTP" => {
            boxr(-8.0, -5.0, 8.0, 7.0, 2.0);
            line((-8.0, -5.0), (-6.0, -8.0));
            line((-6.0, -8.0), (-2.0, -8.0));
            line((-2.0, -8.0), (0.0, -5.0));
        }
        "Lock (Ctrl+Shift+L)" => {
            boxr(-6.0, -1.0, 6.0, 7.0, 2.0);
            p.circle_stroke(pt(0.0, -3.5), 3.5 * k, st);
        }
        "Modern Hub" => {
            for (x, y) in [(-7.0, -7.0), (1.0, -7.0), (-7.0, 1.0), (1.0, 1.0)] {
                boxr(x, y, x + 6.0, y + 6.0, 1.5);
            }
        }
        "Key generator" => {
            p.circle_stroke(pt(-4.5, 2.5), 3.5 * k, st);
            line((-2.0, 0.0), (7.0, -7.0));
            line((3.0, -4.0), (5.5, -1.5));
        }
        _ => {
            p.circle_stroke(pt(0.0, 0.0), 6.5 * k, st);
            p.circle_filled(pt(0.0, 0.0), 2.0 * k, color);
        }
    }
}
