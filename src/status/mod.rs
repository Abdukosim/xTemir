//! Server status: a banner above the terminal of an SSH tab with CPU, memory,
//! disk, network, temperature, load and uptime. It reads over its own `ssh`
//! connection (a small shell loop that only reads /proc). What it shows and how it looks is in `status_theme.toml`.

use std::collections::{HashSet, VecDeque};

use eframe::egui::{self, Color32, RichText, Sense, Stroke};
use serde::{Deserialize, Serialize};

use crate::app::{App, Content, Phase};
use crate::lang::tr;
use crate::options::widgets::{card_begin, card_end, helper, row, switch};
use collect::{Collector, MountKind, Shared, Snapshot, lock};
use theme::{Level, StatusTheme};

pub mod collect;
pub mod theme;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusSettings {
    /// The module is on (toolbar button and banner).
    pub enabled: bool,
    /// Seconds between readings.
    pub interval: u32,
    /// The banner stays open on every SSH tab.
    pub pinned: bool,
}

impl Default for StatusSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval: 5,
            pinned: false,
        }
    }
}

pub const INTERVALS: [u32; 6] = [2, 5, 10, 30, 60, 300];

struct Run {
    tab: u64,
    col: Collector,
}

pub struct State {
    pub live: theme::Live,
    /// Tabs whose banner was opened with the toolbar button.
    pub open: HashSet<u64>,
    run: Option<Run>,
    /// Gateway tabs whose reader failed: the reason. They are not tried again
    /// (each try would ask for a new one time code) until the tab is closed.
    gw_failed: std::collections::HashMap<u64, String>,
    /// When the status of a gateway tab was first wanted.
    gw_since: std::collections::HashMap<u64, std::time::Instant>,
    /// "+N more" is open.
    more: bool,
    /// The whole disk list is open.
    disks_all: bool,
}

impl State {
    pub fn new(dir: &std::path::Path) -> Self {
        Self {
            live: theme::Live::load(dir),
            open: HashSet::new(),
            run: None,
            gw_failed: Default::default(),
            gw_since: Default::default(),
            more: false,
            disks_all: false,
        }
    }

    /// Whether the banner of this tab is shown.
    pub fn visible(&self, cfg: &StatusSettings, tab: u64) -> bool {
        cfg.enabled && (cfg.pinned || self.open.contains(&tab))
    }

    /// The toolbar button was pressed on this tab.
    pub fn toggle(&mut self, cfg: &mut StatusSettings, tab: u64) {
        if self.visible(cfg, tab) {
            cfg.pinned = false;
            self.open.remove(&tab);
        } else {
            self.open.insert(tab);
        }
    }
}

// ---- toolbar button --------------------------------------------------------

/// The Status button: three bars on a baseline, drawn (no font glyph needed).
pub fn button(ui: &mut egui::Ui, size: f32, color: Color32, tip: &str, active: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 6.0, size + 6.0), Sense::click());
    let response = response.on_hover_text(tr(tip));
    let color = if response.hovered() {
        ui.visuals().strong_text_color()
    } else {
        color
    };
    let p = ui.painter();
    if active || response.hovered() {
        let fill = ui.visuals().widgets.hovered.weak_bg_fill;
        p.rect_filled(
            rect,
            3.0,
            if active {
                fill
            } else {
                fill.gamma_multiply(0.6)
            },
        );
    }
    let c = rect.center();
    let s = size * 0.9;
    let w = s * 0.2;
    for (i, h) in [0.45, 0.85, 0.6].into_iter().enumerate() {
        let x = c.x + (i as f32 - 1.0) * s * 0.32;
        let bottom = c.y + s * 0.36;
        p.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x - w / 2.0, bottom - s * h * 0.8),
                egui::pos2(x + w / 2.0, bottom),
            ),
            w * 0.3,
            color,
        );
    }
    p.line_segment(
        [
            egui::pos2(c.x - s * 0.5, c.y + s * 0.46),
            egui::pos2(c.x + s * 0.5, c.y + s * 0.46),
        ],
        Stroke::new(1.4, color),
    );
    if active {
        p.circle_filled(
            egui::pos2(rect.right() - 4.0, rect.top() + 4.0),
            2.5,
            crate::theme::ok(),
        );
    }
    response.clicked()
}

/// A reader that runs nothing: it only holds a message (or "Reading…").
fn message_run(key: String, error: Option<String>) -> Collector {
    let shared = std::sync::Arc::new(std::sync::Mutex::new(Shared::default()));
    lock(&shared).error = error;
    let mut col = Collector::new(key, shared, None);
    col.gateway = true;
    col
}

// ---- running the readers ---------------------------------------------------

impl App {
    /// Starts, restarts or stops the reader so that it matches the active tab.
    /// Called every frame; cheap when nothing changed.
    pub fn status_tick(&mut self, ctx: &egui::Context) {
        if self.status.live.refresh() {
            ctx.request_repaint();
        }
        let cfg = self.settings.status.clone();
        // Only an SSH tab that is connected and goes straight to its host.
        let target = self
            .tabs
            .get(self.active)
            .filter(|t| {
                cfg.enabled
                    && matches!(
                        t.content,
                        Content::Shell {
                            terminal: Ok(_),
                            ..
                        } | Content::Split(_)
                    )
                    && t.session.is_ssh()
                    && t.phase() == Phase::Connected
                    && self.status.visible(&cfg, t.id)
            })
            .map(|t| (t.id, t.session.clone()));
        let Some((tab, session)) = target else {
            self.status.run = None;
            return;
        };
        let gateway = self.gateway_of(&session);
        if gateway.is_some() {
            // A failed reader stays failed: no new login, no new code.
            if let Some(run) = &self.status.run
                && run.tab == tab
                && run.col.gateway
            {
                let s = lock(&run.col.shared);
                if s.snap.is_none() && (s.error.is_some() || s.ended) {
                    let why = s.error.clone().unwrap_or_default();
                    drop(s);
                    self.status.gw_failed.insert(tab, why);
                }
            }
            if let Some(why) = self.status.gw_failed.get(&tab).cloned() {
                let key = format!("failed|{tab}");
                if self.status.run.as_ref().is_none_or(|r| r.col.key != key) {
                    self.status.run = Some(Run {
                        tab,
                        col: message_run(key, Some(why)),
                    });
                }
                return;
            }
        }
        if let Some((gw, _)) = &gateway {
            let routed = self.routed_files(&session);
            if gw.sftp_user.trim().is_empty() || routed.host.is_empty() {
                let key = format!("nologin|{tab}");
                if self.status.run.as_ref().is_none_or(|r| r.col.key != key) {
                    let why = crate::lang::tr(
                        "Through a gateway the status needs the login of the gateway's Files settings (Options > Servers), so that it reaches this server and not the gateway itself.",
                    );
                    self.status.run = Some(Run {
                        tab,
                        col: message_run(key, Some(why)),
                    });
                }
                return;
            }
            if gw.totp {
                // The terminal just used a one time code; a code is not
                // accepted twice, so wait for the next one.
                let since = *self
                    .status
                    .gw_since
                    .entry(tab)
                    .or_insert_with(std::time::Instant::now);
                if since.elapsed() < std::time::Duration::from_secs(32) {
                    let key = format!("wait|{tab}");
                    if self.status.run.as_ref().is_none_or(|r| r.col.key != key) {
                        self.status.run = Some(Run {
                            tab,
                            col: message_run(key, None),
                        });
                    }
                    ctx.request_repaint_after(std::time::Duration::from_secs(1));
                    return;
                }
            }
        }
        let theme = &self.status.live.theme;
        let custom: Vec<(String, String)> = theme
            .custom
            .iter()
            .map(|c| (c.label.clone(), c.command.clone()))
            .collect();
        let key = format!(
            "{tab}|{}|{}|{}|{:?}|{}|{}",
            cfg.interval,
            theme.general.history,
            session.host,
            custom,
            theme.general.virtual_disks,
            session.os_type
        );
        if let Some(run) = &self.status.run
            && run.tab == tab
            && run.col.key == key
        {
            return;
        }
        self.status.run = None;
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Shared::default()));
        let keep = theme.general.history;
        let virt = theme.general.virtual_disks;
        let interval = cfg.interval.clamp(2, 300);
        let is_gateway = gateway.is_some();
        let routed = if is_gateway {
            self.routed_files(&session)
        } else {
            self.routed(&session)
        };
        let Ok(eff) = self.effective(&routed) else {
            return;
        };
        // Through a gateway the one time code is given out once.
        let offer = self.offer_with_code_tries(&eff, if is_gateway { 1 } else { 3 });
        let envs = offer.as_ref().map_or(Vec::new(), |o| o.envs().to_vec());
        let mut col = Collector::new(key, shared, offer);
        col.gateway = is_gateway;
        col.start_ssh(&eff, envs, interval, custom, keep, virt, ctx.clone());
        self.status.run = Some(Run { tab, col });
    }
}

// ---- drawing ---------------------------------------------------------------

fn bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e12 {
        format!("{:.1} TB", b / 1e12)
    } else if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

/// A speed given in bytes per second, shown in bits like network cards do.
fn rate(bytes_per_sec: f64) -> String {
    let bits = bytes_per_sec * 8.0;
    if bits >= 1e9 {
        format!("{:.1} Gb/s", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mb/s", bits / 1e6)
    } else if bits >= 1e3 {
        format!("{:.0} Kb/s", bits / 1e3)
    } else {
        format!("{bits:.0} b/s")
    }
}

fn duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn small(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(10.5)
            .color(ui.visuals().weak_text_color()),
    );
}

fn value(ui: &mut egui::Ui, text: String, size: f32, color: Color32) {
    ui.label(RichText::new(text).size(size).strong().color(color));
}

fn bar(ui: &mut egui::Ui, w: f32, h: f32, pct: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let track = ui
        .visuals()
        .widgets
        .noninteractive
        .bg_stroke
        .color
        .gamma_multiply(0.7);
    ui.painter().rect_filled(r, h / 2.0, track);
    let fw = (w * pct.clamp(0.0, 100.0) / 100.0).max(h.min(w));
    ui.painter().rect_filled(
        egui::Rect::from_min_size(r.min, egui::vec2(fw, h)),
        h / 2.0,
        color,
    );
}

/// Lines of one or two series, each scaled to `max` (or the biggest value).
fn graph(ui: &mut egui::Ui, w: f32, h: f32, lines: &[(&VecDeque<f32>, Color32)], max: Option<f32>) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let bg = ui.visuals().extreme_bg_color.gamma_multiply(0.5);
    ui.painter().rect_filled(r, 4.0, bg);
    let top = max.unwrap_or_else(|| {
        lines
            .iter()
            .flat_map(|(d, _)| d.iter().copied())
            .fold(1.0, f32::max)
    });
    for (data, color) in lines {
        if data.len() < 2 {
            continue;
        }
        let pts: Vec<egui::Pos2> = data
            .iter()
            .enumerate()
            .map(|(i, v)| {
                egui::pos2(
                    r.left() + r.width() * i as f32 / (data.len() - 1) as f32,
                    r.bottom() - 2.0 - (r.height() - 4.0) * (v / top).clamp(0.0, 1.0),
                )
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(pts, Stroke::new(1.6, *color)));
    }
}

fn arrow(ui: &mut egui::Ui, down: bool, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 12.0), Sense::hover());
    let c = r.center();
    let (a, b) = if down { (-3.0, 3.0) } else { (3.0, -3.0) };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(c.x - 4.0, c.y + a),
            egui::pos2(c.x + 4.0, c.y + a),
            egui::pos2(c.x, c.y + b),
        ],
        color,
        Stroke::NONE,
    ));
}

/// One thin bar per core: 32+ cores get thinner bars, 64+ two rows.
fn core_bars(ui: &mut egui::Ui, w: f32, h: f32, cores: &[f32], t: &StatusTheme) {
    let (area, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let rows = if cores.len() >= 64 { 2 } else { 1 };
    let per_row = cores.len().div_ceil(rows);
    let gap = if per_row > 32 { 1.0 } else { 2.0 };
    let bw = ((w - gap * (per_row as f32 - 1.0)) / per_row as f32).clamp(1.5, 16.0);
    let rh = (h - 3.0 * (rows as f32 - 1.0)) / rows as f32;
    let track = ui.visuals().extreme_bg_color.gamma_multiply(0.6);
    for (i, load) in cores.iter().enumerate() {
        let (row, col) = (i / per_row, i % per_row);
        let x = area.left() + col as f32 * (bw + gap);
        let y = area.top() + row as f32 * (rh + 3.0);
        let r = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bw, rh));
        ui.painter().rect_filled(r, 2.0, track);
        let fh = (rh * load.clamp(0.0, 100.0) / 100.0).max(2.0);
        let fill = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - fh), r.max);
        ui.painter()
            .rect_filled(fill, 2.0, t.color("cpu", t.level(*load)));
        ui.interact(
            r,
            ui.make_persistent_id("cores").with(("core", i)),
            Sense::hover(),
        )
        .on_hover_text(format!("core {i}: {load:.0}%"));
    }
}

struct Data {
    snap: Option<Snapshot>,
    cpu: VecDeque<f32>,
    mem: VecDeque<f32>,
    rx: VecDeque<f32>,
    tx: VecDeque<f32>,
    error: Option<String>,
    ended: bool,
}

/// What the banner asks of the app.
#[derive(Default)]
pub struct Out {
    /// A setting changed: save.
    pub changed: bool,
    pub options: bool,
    /// Start the reader again.
    pub refresh: bool,
    /// The cross was pressed: hide the banner of this tab.
    pub close: bool,
}

fn metric(ui: &mut egui::Ui, key: &str, d: &Data, t: &StatusTheme, w: f32) {
    let Some(s) = &d.snap else { return };
    let vs = t.look.value_size;
    let bh = t.look.bar_height;
    let gh = t.look.graph_height;
    let weak = ui.visuals().weak_text_color();
    match key {
        "cpu" => {
            small(
                ui,
                &match s.cpus.or(Some(s.cores.len() as u32).filter(|n| *n > 0)) {
                    Some(n) => format!("CPU · {n} core"),
                    None => "CPU".into(),
                },
            );
            match s.cpu {
                Some(c) => {
                    value(ui, format!("{c:.0}%"), vs, t.color("cpu", t.level(c)));
                    if t.general.graphs {
                        if s.cores.len() > 1 {
                            core_bars(ui, w, gh, &s.cores, t);
                        } else {
                            graph(
                                ui,
                                w,
                                gh,
                                &[(&d.cpu, t.color("cpu", t.level(c)))],
                                Some(100.0),
                            );
                        }
                    }
                }
                None => {
                    value(ui, "–".into(), vs, weak);
                    if t.general.graphs {
                        graph(ui, w, gh, &[], Some(100.0));
                    }
                }
            }
        }
        "memory" => {
            small(ui, &tr("Memory"));
            if let Some((u, tot)) = s.mem {
                let p = u as f32 * 100.0 / tot.max(1) as f32;
                let col = t.color("mem", t.level(p));
                ui.horizontal(|ui| {
                    value(ui, format!("{p:.0}%"), vs, col);
                    ui.label(
                        RichText::new(format!("{} / {}", bytes(u), bytes(tot)))
                            .size(12.0)
                            .color(ui.visuals().text_color()),
                    );
                });
                if t.general.graphs {
                    graph(ui, w, gh, &[(&d.mem, col)], Some(100.0));
                } else {
                    bar(ui, w, bh, p, col);
                }
                if let Some((su, st)) = s.swap {
                    small(ui, &format!("Swap {} / {}", bytes(su), bytes(st)));
                }
            }
        }
        "disk" => {
            small(ui, &tr("Disk"));
            if let Some(m) = s.main_disk() {
                let p = m.pct();
                value(
                    ui,
                    format!("{} / {}", bytes(m.used), bytes(m.total)),
                    vs * 0.85,
                    ui.visuals().text_color(),
                );
                bar(ui, w, bh, p, t.color("disk", t.disk_level(p)));
                // The fullest disk is the one to watch.
                let disks = s.disks();
                let text = match disks.first() {
                    Some(f) if disks.len() > 1 => {
                        format!(
                            "{} {} · {} {:.0}%",
                            disks.len(),
                            tr("disks"),
                            f.path,
                            f.pct()
                        )
                    }
                    _ => format!("{} {p:.0}%", m.path),
                };
                let worst = disks.first().map_or(p, |f| f.pct());
                let col = if t.disk_level(worst) == Level::Ok {
                    ui.visuals().weak_text_color()
                } else {
                    t.color("disk", t.disk_level(worst))
                };
                ui.label(RichText::new(text).size(10.5).color(col));
            }
        }
        "net" => {
            small(ui, &tr("Network"));
            if let Some((rx, tx)) = s.net {
                ui.horizontal(|ui| {
                    arrow(ui, true, t.color("down", Level::Ok));
                    value(ui, rate(rx), vs * 0.75, t.color("down", Level::Ok));
                });
                ui.horizontal(|ui| {
                    arrow(ui, false, t.color("up", Level::Ok));
                    value(ui, rate(tx), vs * 0.75, t.color("up", Level::Ok));
                });
                if t.general.graphs {
                    graph(
                        ui,
                        w,
                        gh * 0.6,
                        &[
                            (&d.rx, t.color("down", Level::Ok)),
                            (&d.tx, t.color("up", Level::Ok)),
                        ],
                        None,
                    );
                }
            } else {
                value(ui, "–".into(), vs, weak);
            }
        }
        "temp" => {
            small(ui, &tr("Temperature"));
            if let Some(c) = s.temp {
                value(
                    ui,
                    format!("{c:.0} °C"),
                    vs,
                    t.color("temp", t.temp_level(c)),
                );
            }
        }
        "load" => {
            small(ui, &tr("Load 1 / 5 / 15"));
            if let Some(l) = s.load {
                let per = s.cpus.map_or(l[0] * 100.0, |n| l[0] * 100.0 / n as f32);
                value(
                    ui,
                    format!("{:.2} / {:.2} / {:.2}", l[0], l[1], l[2]),
                    vs * 0.8,
                    t.color("load", t.level(per)),
                );
            }
        }
        "uptime" => {
            small(ui, &tr("Uptime"));
            if let Some(u) = s.uptime {
                value(ui, duration(u), vs, ui.visuals().text_color());
            }
        }
        _ => {}
    }
}

/// Whether the reading has what a metric needs (the banner hides the rest).
fn has(s: &Snapshot, key: &str) -> bool {
    match key {
        "cpu" => true,
        "memory" => s.mem.is_some(),
        "disk" => s.main_disk().is_some(),
        "net" => true,
        "temp" => s.temp.is_some(),
        "load" => s.load.is_some(),
        "uptime" => s.uptime.is_some(),
        _ => false,
    }
}

fn card<R>(ui: &mut egui::Ui, w: f32, h: f32, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(w, h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(w);
            ui.set_min_height(h);
            ui.spacing_mut().item_spacing.y = 2.0;
            body(ui)
        },
    )
    .inner
}

/// A cross, drawn (a font may not have the glyph).
fn close_button(ui: &mut egui::Ui, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    let r = r.on_hover_text(tr(tip));
    let col = if r.hovered() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let c = rect.center();
    let st = Stroke::new(1.6, col);
    p.line_segment([c + egui::vec2(-4.5, -4.5), c + egui::vec2(4.5, 4.5)], st);
    p.line_segment([c + egui::vec2(-4.5, 4.5), c + egui::vec2(4.5, -4.5)], st);
    r.clicked()
}

/// A small text button with a drawn pin: `on` fills it.
fn pin_button(ui: &mut egui::Ui, on: bool, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    let r = r.on_hover_text(tr(tip));
    let col = if on {
        ui.visuals().selection.bg_fill
    } else {
        ui.visuals().weak_text_color()
    };
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let c = rect.center();
    let st = Stroke::new(1.6, col);
    // A drawing pin: head, body and needle.
    p.rect_filled(
        egui::Rect::from_center_size(c + egui::vec2(0.0, -3.5), egui::vec2(8.0, 3.0)),
        1.0,
        col,
    );
    p.add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-3.0, -2.0),
            c + egui::vec2(3.0, -2.0),
            c + egui::vec2(4.5, 2.0),
            c + egui::vec2(-4.5, 2.0),
        ],
        if on { col } else { Color32::TRANSPARENT },
        st,
    ));
    p.line_segment([c + egui::vec2(0.0, 2.0), c + egui::vec2(0.0, 8.0)], st);
    r.clicked()
}

/// Draws the banner at the top of the tab. `host` is the name of the tab.
pub fn banner(
    ui: &mut egui::Ui,
    st: &mut State,
    cfg: &mut StatusSettings,
    host: &str,
    detail: &str,
) -> Out {
    let mut out = Out::default();
    let t = st.live.theme.clone();
    let data = st.run.as_ref().map(|r| {
        let s = collect::lock(&r.col.shared);
        Data {
            snap: s.snap.clone(),
            cpu: s.cpu_hist.clone(),
            mem: s.mem_hist.clone(),
            rx: s.rx_hist.clone(),
            tx: s.tx_hist.clone(),
            error: s.error.clone(),
            ended: s.ended,
        }
    });
    let fill = theme::parse_hex(&t.look.fill).unwrap_or(ui.visuals().faint_bg_color);
    let edge = theme::parse_hex(&t.look.border)
        .unwrap_or(ui.visuals().widgets.noninteractive.bg_stroke.color);
    let weak = ui.visuals().weak_text_color();
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(t.look.radius)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .outer_margin(egui::Margin::symmetric(0, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Header.
            ui.horizontal(|ui| {
                let live = data
                    .as_ref()
                    .is_some_and(|d| d.snap.is_some() && d.error.is_none() && !d.ended);
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), Sense::hover());
                ui.painter().circle_filled(
                    dot.center(),
                    4.0,
                    if live { t.color("ok", Level::Ok) } else { weak },
                );
                ui.label(RichText::new(host).size(t.look.title_size).strong());
                ui.label(RichText::new(detail).size(11.0).color(weak));
                if let Some(d) = &data
                    && let Some(s) = &d.snap
                    && s.mounts.iter().any(|m| m.slow)
                {
                    ui.label(
                        RichText::new(tr("NFS slow"))
                            .size(11.0)
                            .strong()
                            .color(t.color("slow", Level::Ok)),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui, "Close") {
                        cfg.pinned = false;
                        out.changed = true;
                        out.close = true;
                    }
                    if pin_button(ui, cfg.pinned, "Keep it on top of every SSH tab") {
                        cfg.pinned = !cfg.pinned;
                        out.changed = true;
                    }
                    if ui
                        .small_button("⟳")
                        .on_hover_text(tr("Read again"))
                        .clicked()
                    {
                        out.refresh = true;
                    }
                    egui::ComboBox::from_id_salt("status interval")
                        .width(60.0)
                        .selected_text(format!("{}s", cfg.interval))
                        .show_ui(ui, |ui| {
                            for i in INTERVALS {
                                if ui
                                    .selectable_value(&mut cfg.interval, i, format!("{i}s"))
                                    .changed()
                                {
                                    out.changed = true;
                                }
                            }
                        });
                });
            });
            let Some(d) = data else {
                small(ui, &tr("Waiting for the connection…"));
                return;
            };
            if let Some(e) = &d.error {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(t.color("crit", Level::Crit), e);
                    if e.contains("Options") && ui.small_button(tr("Open Options")).clicked() {
                        out.options = true;
                    }
                });
            }
            if d.ended {
                ui.colored_label(
                    t.color("crit", Level::Crit),
                    tr("The status connection ended."),
                );
            }
            if d.snap.is_none() {
                if d.error.is_none() {
                    small(ui, &tr("Reading…"));
                }
                return;
            }
            let s = d.snap.clone().unwrap_or_default();
            let mut keys: Vec<String> = t
                .general
                .metrics
                .iter()
                .filter(|m| has(&s, m))
                // The Disks list below replaces the Disk card.
                .filter(|m| m.as_str() != "disk" || !t.general.disk_list)
                .cloned()
                .collect();
            keys.extend(s.custom.iter().map(|(l, _)| format!("custom:{l}")));
            let net_disks: Vec<_> = s
                .mounts
                .iter()
                .filter(|m| m.kind == MountKind::Network)
                .collect();
            let total = keys.len();
            let shown = if st.more {
                total
            } else {
                total.min(t.general.visible)
            };
            let hidden = total - shown;
            let show_net = st.more && t.general.network_disks && !net_disks.is_empty();
            let cpu_wide = keys.iter().take(shown).any(|k| k == "cpu") && !s.cores.is_empty();
            let n = (shown + usize::from(show_net) * 2).max(1);
            let units = n as f32 + if cpu_wide { 0.6 } else { 0.0 };
            let gap = 18.0;
            let w = ((ui.available_width() - gap * (n as f32 - 1.0) - 40.0) / units)
                .clamp(110.0, 260.0);
            // One height for every card, so the row is flat.
            let h = t.look.value_size * 1.3 + t.look.graph_height + 34.0;
            ui.add_space(6.0);
            ui.with_layout(
                egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true),
                |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(gap, 10.0);
                    for key in keys.iter().take(shown) {
                        let cw = if key == "cpu" && cpu_wide { w * 1.6 } else { w };
                        card(ui, cw, h, |ui| {
                            if let Some(label) = key.strip_prefix("custom:") {
                                small(ui, label);
                                let v = s
                                    .custom
                                    .iter()
                                    .find(|c| c.0 == label)
                                    .map_or("", |c| c.1.as_str());
                                value(
                                    ui,
                                    if v.is_empty() {
                                        "—".into()
                                    } else {
                                        v.to_string()
                                    },
                                    t.look.value_size * 0.8,
                                    ui.visuals().text_color(),
                                );
                            } else {
                                metric(ui, key, &d, &t, cw);
                            }
                        });
                    }
                    if st.more && t.general.network_disks && !net_disks.is_empty() {
                        card(ui, w * 2.0 + gap, h, |ui| {
                            small(ui, &tr("Network disks"));
                            for m in &net_disks {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&m.path).size(12.0));
                                    if m.slow {
                                        ui.label(
                                            RichText::new(tr("NFS slow"))
                                                .size(11.0)
                                                .strong()
                                                .color(t.color("slow", Level::Ok)),
                                        );
                                    } else {
                                        let p = m.pct();
                                        bar(
                                            ui,
                                            60.0,
                                            t.look.bar_height,
                                            p,
                                            t.color("disk", t.level(p)),
                                        );
                                        ui.label(
                                            RichText::new(format!("{p:.0}% · {}", bytes(m.total)))
                                                .size(11.0)
                                                .color(weak),
                                        );
                                    }
                                });
                            }
                        });
                    }
                    let slow_hidden = !st.more && t.general.network_disks && !net_disks.is_empty();
                    if hidden > 0 || slow_hidden || (st.more && total > t.general.visible) {
                        let label = if st.more {
                            "−".to_string()
                        } else {
                            format!("+{}", hidden + usize::from(slow_hidden))
                        };
                        if ui.button(label).on_hover_text(tr("More")).clicked() {
                            st.more = !st.more;
                        }
                    }
                },
            );
            // One row per disk: name, bar, used / total, percent.
            let disks = s.disks();
            if t.general.disk_list && !disks.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                let more = disks.len().saturating_sub(t.general.disks_visible);
                let rows = if st.disks_all {
                    disks.len()
                } else {
                    disks.len().min(t.general.disks_visible)
                };
                ui.horizontal(|ui| {
                    small(ui, &tr("Disks"));
                    if more > 0 {
                        let label = if st.disks_all {
                            tr("fewer")
                        } else {
                            format!("+{more} {}", tr("disks"))
                        };
                        if ui.small_button(label).clicked() {
                            st.disks_all = !st.disks_all;
                        }
                    }
                });
                egui::Grid::new("status disks")
                    .num_columns(4)
                    .spacing([16.0, 3.0])
                    .show(ui, |ui| {
                        for m in disks.iter().take(rows) {
                            let p = m.pct();
                            let col = t.color("disk", t.disk_level(p));
                            let name = if m.path.chars().count() > 38 {
                                let tail: String = m
                                    .path
                                    .chars()
                                    .rev()
                                    .take(37)
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .collect();
                                format!("…{tail}")
                            } else {
                                m.path.clone()
                            };
                            let r = ui.label(RichText::new(name).size(12.0));
                            if !m.fs.is_empty() {
                                r.on_hover_text(format!("{} · {}", m.path, m.fs));
                            }
                            bar(ui, 200.0, t.look.bar_height, p, col);
                            ui.label(
                                RichText::new(format!("{} / {}", bytes(m.used), bytes(m.total)))
                                    .size(12.0)
                                    .color(weak),
                            );
                            ui.label(
                                RichText::new(format!("{p:.0}%"))
                                    .size(12.0)
                                    .strong()
                                    .color(col),
                            );
                            ui.end_row();
                        }
                    });
            }
        });
    out
}

impl State {
    /// Stops the reader so that the next frame starts it again.
    pub fn restart(&mut self) {
        self.run = None;
    }

    pub fn close(&mut self, tab: u64) {
        self.open.remove(&tab);
    }
}

// ---- the settings page -----------------------------------------------------

/// Options > Window > Server status.
pub fn page(ui: &mut egui::Ui, cfg: &mut StatusSettings, live: &mut theme::Live) {
    crate::menu::check(
        ui,
        &mut cfg.enabled,
        tr("Switch the server status module on (also in Plugins)"),
    );
    if !cfg.enabled {
        ui.weak(tr("Off: no toolbar button and no banner."));
        return;
    }
    ui.add_space(6.0);
    let outer = ui;
    let mut card = card_begin(outer, "Reading");
    let ui = &mut card.content_ui;
    row(ui, &tr("Update every"), |ui| {
        egui::ComboBox::from_id_salt("status page interval")
            .selected_text(format!("{} s", cfg.interval))
            .show_ui(ui, |ui| {
                for i in INTERVALS {
                    ui.selectable_value(&mut cfg.interval, i, format!("{i} s"));
                }
            });
    });
    helper(
        ui,
        tr(
            "SSH: a second connection to the host reads /proc and the mounts. Saved passwords are used; without one only keys work.",
        ),
    );
    switch(
        ui,
        &mut cfg.pinned,
        tr("Keep the banner on top of every SSH tab"),
    );
    card_end(card, outer);
    let mut card = card_begin(outer, "What it shows and how it looks");
    let ui = &mut card.content_ui;
    helper(
        ui,
        tr(
            "Metrics, their order, your own commands, colours and warning levels are in status_theme.toml. Edit and save: the banner follows.",
        ),
    );
    ui.horizontal(|ui| {
        if ui.button(tr("Open theme file")).clicked() {
            let _ = crate::files::view::open_default(live.path());
        }
        if ui.button(tr("Reset theme")).clicked() {
            live.reset();
        }
    });
    helper(ui, live.path().display().to_string());
    if let Some(e) = &live.error {
        ui.colored_label(
            ui.visuals().error_fg_color,
            crate::lang::msg(&format!("status_theme.toml: {e}")),
        );
    }
    card_end(card, outer);
}
