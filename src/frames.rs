//! The picture of a remote desktop (RDP plugin) drawn inside the tab.
//!
//! A plugin with `frames = true` is started with `XTEMIR_FRAMES=ADDR/TOKEN`
//! in its environment. xTemir listens on `127.0.0.1` (one connection, checked
//! with the token); the plugin sends the changed rectangles of the screen and
//! xTemir sends the keyboard and mouse back. Messages are
//! `kind: u8, length: u32 (little endian), payload`.
//!
//! plugin -> xTemir: 0 token, 1 size (w u16, h u16), 2 rectangle (x, y, w, h
//! u16, then RGBA bytes), 3 status text, 4 ended (text), 5 needs a password,
//! 6 the server certificate changed (old and new fingerprint on two lines; VNC:
//! new is "none" when the server had TLS before and does not offer it any more),
//! 7 why it ends (u8, see `End`; before 4), 8 remote cursor (u8: 0 arrow,
//! 1 none, 2 picture: w, h, hot x, hot y u16, RGBA), 9 link (ping ms, bytes
//! down, bytes up in the last second; u32), 10 encrypted (VNC: u8, 1 TLS).
//!
//! xTemir -> plugin: 10 key (pressed u8, key name), 11 modifiers (bit 1 ctrl,
//! 2 alt, 4 shift), 12 mouse move (x, y u16 in remote pixels), 13 mouse button
//! (pressed u8, button u8: 0 left, 1 right, 2 middle, 3 and 4 extra), 14 wheel
//! (vertical u8, units i16), 15 Ctrl+Alt+Del, 16 password (text), 17 close,
//! 18 release all keys, 26 size of the tab (w, h, screen scale in percent;
//! u16), 29 trust the new certificate, 19 speed profile (0 low, 1 medium, 2 quality, 3 custom;
//! sent last: the plugin connects again, once, when it or the switches before
//! it differ from what it uses), 20 tap (key name), 28 typed text (UTF-8, for any keyboard layout), 21 switches that are on
//! (1 wallpaper, 2 animations, 4 shadows, 8 smoothing, 16 32-bit colour,
//! 32 themes), 23 clipboard in the connection (u8), 24 special keys (see `SpecialKey::code`), 25 folder to share
//! (text, empty = none).
//!
//! What happens is written to `xtemir-frames.log` in the temp folder.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Event, EventFilter, PointerButton, Sense, TextureOptions, vec2};

use crate::rdpbar::{BarEvent, BarPlace, Env, Link, RdpBar, RdpProfile, Scale, SpecialKey};

const MAX_PAYLOAD: usize = 64 << 20;

/// Set by the picture that is shown while it is in "Full Screen": the window
/// then gives the whole tab area to it (no session list, tab strip or status
/// bar), but keeps the menu and the tool bar of xTemir.
static FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True when the picture shown in the last frame is in full screen. Read once
/// per frame, before the panels are laid out (the picture sets it again).
pub fn take_full() -> bool {
    FULL.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Above this size a log file becomes `<name>.old` and a new one starts.
const LOG_MAX: u64 = 4 << 20;

/// Opens the log `name` in the temp folder for writing at its end.
fn open_log(name: &str) -> std::io::Result<std::fs::File> {
    let path = std::env::temp_dir().join(name);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

pub fn log(text: &str) {
    if let Ok(mut f) = open_log("xtemir-frames.log") {
        let _ = writeln!(f, "{text}");
    }
}

/// Environment for the plugin at start, so that it connects once with the
/// profile of the host: `XTEMIR_RDP_SPEED` and `XTEMIR_RDP_FX` (see the
/// messages 19 and 21), `XTEMIR_RDP_CLIP` (0 or 1) and `XTEMIR_RDP_DRIVE`
/// (the folder to share, or nothing).
pub fn profile_env(profile: &RdpProfile) -> Vec<(String, String)> {
    let spec = profile.spec();
    vec![
        ("XTEMIR_RDP_SPEED".into(), spec.speed.to_string()),
        ("XTEMIR_RDP_FX".into(), spec.bits.to_string()),
        (
            "XTEMIR_RDP_CLIP".into(),
            u8::from(profile.clipboard).to_string(),
        ),
        (
            "XTEMIR_RDP_DRIVE".into(),
            profile.shared_folder().unwrap_or_default(),
        ),
        (
            "XTEMIR_RDP_PRINTER".into(),
            u8::from(profile.printer).to_string(),
        ),
    ]
}

/// Numbers for the diagnostic line written once a second (`xtemir-frames.log`).
#[derive(Default)]
struct Inner {
    rx_msgs: u64,
    rx_bytes: u64,
    rx_px: u64,
    apply_us: u64,
    apply_max: u64,
    lock_wait_max: u64,
    frames: u64,
    show_us: u64,
    show_max: u64,
    gap_max: u64,
    up_us: u64,
    up_max: u64,
    up_px: u64,
    up_rects: u64,
    mouse_tx: u64,
    tx_max: u64,
    /// When the oldest input not yet followed by a picture was sent.
    pending_input: Option<Instant>,
    lat_n: u64,
    lat_sum: u64,
    lat_max: u64,
    last_show: Option<Instant>,
}

#[derive(Default)]
struct Stats(Mutex<Inner>);

impl Stats {
    fn with(&self, f: impl FnOnce(&mut Inner)) {
        f(&mut lock(&self.0));
    }

    /// The line for the last second, and a fresh start. None when idle.
    fn take_line(&self) -> Option<String> {
        let mut i = lock(&self.0);
        let n = std::mem::take(&mut *i);
        i.pending_input = n.pending_input;
        i.last_show = n.last_show;
        if n.rx_msgs == 0 && n.frames == 0 && n.mouse_tx == 0 {
            return None;
        }
        let avg = |sum: u64, n: u64| if n == 0 { 0 } else { sum / n };
        Some(format!(
            "stats/s: rx {} msgs {} KB {} kpx (apply avg {} max {} us, lock wait max {} us) | ui {} frames (show avg {} max {} us, gap max {} ms) | upload {} rects {} kpx avg {} max {} us | input tx {} (write max {} us) | input->picture {} samples avg {} max {} ms",
            n.rx_msgs,
            n.rx_bytes / 1024,
            n.rx_px / 1000,
            avg(n.apply_us, n.rx_msgs),
            n.apply_max,
            n.lock_wait_max,
            n.frames,
            avg(n.show_us, n.frames),
            n.show_max,
            n.gap_max / 1000,
            n.up_rects,
            n.up_px / 1000,
            avg(n.up_us, n.up_rects),
            n.up_max,
            n.mouse_tx,
            n.tx_max,
            n.lat_n,
            avg(n.lat_sum, n.lat_n) / 1000,
            n.lat_max / 1000,
        ))
    }
}

fn us(d: Duration) -> u64 {
    d.as_micros() as u64
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The changed parts of the screen not yet copied to the texture, as a few
/// rectangles (x0, y0, x1, y1). Far apart changes (a clock in one corner, a
/// caret in the other) stay separate: one big box would re-upload the whole
/// screen each time.
#[derive(Default)]
struct Dirty(Vec<(usize, usize, usize, usize)>);

impl Dirty {
    const MAX: usize = 12;

    fn clear(&mut self) {
        self.0.clear();
    }

    fn add(&mut self, mut r: (usize, usize, usize, usize)) {
        let area = |r: (usize, usize, usize, usize)| (r.2 - r.0) * (r.3 - r.1);
        loop {
            // Merge with a rectangle when the union is not much bigger than both.
            let found = self.0.iter().position(|&o| {
                let u = (r.0.min(o.0), r.1.min(o.1), r.2.max(o.2), r.3.max(o.3));
                area(u) <= (area(r) + area(o)) * 3 / 2
            });
            match found {
                Some(i) => {
                    let o = self.0.swap_remove(i);
                    r = (r.0.min(o.0), r.1.min(o.1), r.2.max(o.2), r.3.max(o.3));
                }
                None => break,
            }
        }
        self.0.push(r);
        if self.0.len() > Self::MAX {
            let u = self.0.iter().fold((usize::MAX, usize::MAX, 0, 0), |u, o| {
                (u.0.min(o.0), u.1.min(o.1), u.2.max(o.2), u.3.max(o.3))
            });
            self.0 = vec![u];
        }
    }
}

#[derive(Default)]
struct Shared {
    size: (usize, usize),
    /// The whole screen as RGBA.
    fb: Vec<u8>,
    /// Changed area not yet copied to the texture: x0, y0, x1, y1.
    dirty: Dirty,
    resized: bool,
    status: String,
    ended: Option<String>,
    need_password: bool,
    connected: bool,
    /// When the first picture came.
    connected_at: Option<Instant>,
    /// Why the session ended (message 7).
    end: Option<u8>,
    /// Old and new fingerprint of a changed certificate.
    cert: Option<(String, String)>,
    cursor: Cursor,
    /// A cursor picture that is not a texture yet.
    cursor_new: Option<(egui::ColorImage, [u16; 2])>,
    link: Option<Link>,
    /// VNC: whether the connection is encrypted (message 10).
    encrypted: Option<bool>,
    /// The user asked to disconnect: do not connect again by itself.
    user_closed: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Cursor {
    #[default]
    Arrow,
    Hidden,
    Picture,
}

/// The numbers of message 7.
const END_CLOSED: u8 = 0;
const END_UNREACHABLE: u8 = 1;
const END_LOST: u8 = 3;

/// What `show` asks of the caller.
#[derive(Default)]
pub struct Shown {
    /// Save this profile in the session.
    pub save: Option<RdpProfile>,
    /// Connect the tab again.
    pub reconnect: bool,
}

#[derive(Default)]
struct View {
    texture: Option<egui::TextureHandle>,
    password: String,
    mods: u8,
    had_focus: bool,
    bar: Option<RdpBar>,
    fullscreen: bool,
    /// Visible part of the picture, 0..1 (when it is shown larger than the tab).
    uv: Option<egui::Rect>,
    /// The size (pixels) the tab has had since `want_since`.
    want: (u16, u16),
    want_since: Option<Instant>,
    /// The size and screen scale last asked of the remote side.
    asked: (u16, u16, u16),
    /// The remote cursor as a texture, and its hot spot.
    cursor: Option<(egui::TextureHandle, [u16; 2])>,
    /// Wheel turns of a touchpad not yet sent (vertical, horizontal).
    wheel: [f32; 2],
    /// The press of V or Insert was passed on (as a paste or a key), so its
    /// release needs nothing more.
    pasted: bool,
}

/// What the bar shows: the host and the profile saved for it.
struct BarCfg {
    host: String,
    env: Option<Env>,
    profile: RdpProfile,
    /// RDP only: the TLS+NLA badge and file transfer. VNC has neither.
    rdp: bool,
}

pub struct Frames {
    shared: Mutex<Shared>,
    writer: Mutex<Option<TcpStream>>,
    view: Mutex<View>,
    ctx: egui::Context,
    token: String,
    addr: String,
    cfg: Mutex<Option<BarCfg>>,
    stats: Stats,
    /// The file transfer window of a VNC tab.
    files: Mutex<crate::vncfiles::Files>,
}

fn registry() -> &'static Mutex<HashMap<u32, Arc<Frames>>> {
    static R: OnceLock<Mutex<HashMap<u32, Arc<Frames>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// The picture of the plugin process `pid`, if it draws one.
pub fn get(pid: u32) -> Option<Arc<Frames>> {
    lock(registry()).get(&pid).cloned()
}

pub fn register(pid: u32, frames: Arc<Frames>) {
    log(&format!(
        "pid {pid}: registered, waiting for {}",
        frames.addr
    ));
    lock(registry()).insert(pid, frames);
}

fn token() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn read_message(s: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    s.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(std::io::Error::other("message too big"));
    }
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    Ok((head[0], body))
}

fn u16_at(b: &[u8], i: usize) -> usize {
    b.get(i..i + 2)
        .map_or(0, |v| u16::from_le_bytes([v[0], v[1]]) as usize)
}

impl Frames {
    /// Starts listening; the returned value for `XTEMIR_FRAMES` is `env()`.
    pub fn start(ctx: &egui::Context) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?.to_string();
        let frames = Arc::new(Self {
            shared: Mutex::new(Shared {
                status: "Starting".into(),
                ..Shared::default()
            }),
            writer: Mutex::new(None),
            view: Mutex::new(View::default()),
            ctx: ctx.clone(),
            token: token(),
            addr,
            cfg: Mutex::new(None),
            stats: Stats::default(),
            files: Mutex::new(Default::default()),
        });
        // One diagnostic line per second while the picture is alive.
        let weak = Arc::downgrade(&frames);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let Some(f) = weak.upgrade() else { return };
                if let Some(line) = f.stats.take_line() {
                    log(&line);
                }
            }
        });
        let me = frames.clone();
        std::thread::spawn(move || me.accept(&listener));
        Ok(frames)
    }

    /// The connection broke (not closed by the user or the server): it is
    /// worth connecting again.
    pub fn lost(&self) -> bool {
        let s = lock(&self.shared);
        s.ended.is_some() && !s.user_closed && matches!(s.end, Some(END_UNREACHABLE | END_LOST))
    }

    /// For how long the picture has been coming.
    pub fn connected_for(&self) -> Option<Duration> {
        let s = lock(&self.shared);
        if s.ended.is_some() {
            return None;
        }
        s.connected_at.map(|t| t.elapsed())
    }

    /// What the tool bar shows: the host label (`name (address)`), its
    /// environment tag and the speed profile saved for it.
    pub fn configure(&self, host: String, env: Option<Env>, profile: RdpProfile, rdp: bool) {
        *lock(&self.cfg) = Some(BarCfg {
            host,
            env,
            profile,
            rdp,
        });
    }

    pub fn env(&self) -> String {
        format!("{}/{}", self.addr, self.token)
    }

    fn accept(self: &Arc<Self>, listener: &TcpListener) {
        let _ = listener.set_nonblocking(true);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(120) {
            match listener.accept() {
                Ok((mut stream, peer)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let ok = matches!(read_message(&mut stream), Ok((0, t)) if t == self.token.as_bytes());
                    if !ok {
                        log(&format!("connection from {peer} refused (bad token)"));
                        continue;
                    }
                    let _ = stream.set_read_timeout(None);
                    log(&format!("plugin connected from {peer}"));
                    *lock(&self.writer) = stream.try_clone().ok();
                    self.read_loop(stream);
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    log(&format!("accept failed: {e}"));
                    return;
                }
            }
        }
        log("the plugin did not connect in 120 s");
        lock(&self.shared).status = "The plugin did not connect (is it the new version?)".into();
        self.ctx.request_repaint();
    }

    fn read_loop(&self, mut stream: TcpStream) {
        let mut rects = 0u64;
        loop {
            let (kind, body) = match read_message(&mut stream) {
                Ok(m) => m,
                Err(e) => {
                    log(&format!("connection closed: {e}"));
                    let mut s = lock(&self.shared);
                    if s.ended.is_none() {
                        s.ended = Some("The plugin closed the connection".into());
                    }
                    break;
                }
            };
            let t_lock = Instant::now();
            let mut s = lock(&self.shared);
            let waited = us(t_lock.elapsed());
            let t_apply = Instant::now();
            let mut px = 0usize;
            let is_rect = kind == 2;
            let msg_len = body.len();
            match kind {
                1 => {
                    let (w, h) = (u16_at(&body, 0), u16_at(&body, 2));
                    log(&format!("remote size {w}x{h}"));
                    s.size = (w, h);
                    s.fb = vec![0; w * h * 4];
                    s.resized = true;
                    s.dirty.clear();
                    s.dirty.add((0, 0, w, h));
                    s.connected = true;
                    s.connected_at.get_or_insert_with(Instant::now);
                }
                2 => {
                    let (x, y, w, h) = (
                        u16_at(&body, 0),
                        u16_at(&body, 2),
                        u16_at(&body, 4),
                        u16_at(&body, 6),
                    );
                    let data = body.get(8..).unwrap_or(&[]);
                    let (fw, fh) = s.size;
                    if w == 0 || h == 0 || x + w > fw || y + h > fh || data.len() < w * h * 4 {
                        log(&format!("bad rectangle {x},{y} {w}x{h} (screen {fw}x{fh})"));
                        continue;
                    }
                    for row in 0..h {
                        let dst = ((y + row) * fw + x) * 4;
                        s.fb[dst..dst + w * 4]
                            .copy_from_slice(&data[row * w * 4..(row + 1) * w * 4]);
                    }
                    s.dirty.add((x, y, x + w, y + h));
                    px = w * h;
                    rects += 1;
                    if rects == 1 {
                        log("first rectangle received");
                    }
                }
                3 => s.status = String::from_utf8_lossy(&body).into_owned(),
                4 => {
                    let text = String::from_utf8_lossy(&body).into_owned();
                    log(&format!("ended: {text}"));
                    s.ended = Some(text);
                    break;
                }
                // File transfer (VNC plugin): listing, progress, result.
                30..=32 => lock(&self.files).on_message(kind, &body),
                5 => {
                    s.need_password = true;
                }
                6 => {
                    let text = String::from_utf8_lossy(&body);
                    let (old, new) = text.split_once('\n').unwrap_or(("", &text));
                    s.cert = Some((old.to_string(), new.to_string()));
                }
                7 => s.end = body.first().copied(),
                10 => s.encrypted = body.first().map(|&v| v != 0),
                8 => match body.first() {
                    Some(0) => s.cursor = Cursor::Arrow,
                    Some(1) => s.cursor = Cursor::Hidden,
                    Some(2) => {
                        let (w, h) = (u16_at(&body, 1), u16_at(&body, 3));
                        let hot = [u16_at(&body, 5) as u16, u16_at(&body, 7) as u16];
                        let data = body.get(9..).unwrap_or(&[]);
                        if w > 0 && h > 0 && w <= 384 && h <= 384 && data.len() == w * h * 4 {
                            s.cursor = Cursor::Picture;
                            s.cursor_new =
                                Some((egui::ColorImage::from_rgba_unmultiplied([w, h], data), hot));
                        }
                    }
                    _ => {}
                },
                9 => {
                    let u32_at = |i: usize| (u16_at(&body, i) | u16_at(&body, i + 2) << 16) as u32;
                    s.link = Some(Link {
                        ping_ms: u32_at(0),
                        down: u32_at(4),
                        up: u32_at(8),
                    });
                }
                _ => {}
            }
            drop(s);
            let applied = us(t_apply.elapsed());
            self.stats.with(|i| {
                i.rx_msgs += 1;
                i.rx_bytes += msg_len as u64;
                i.rx_px += px as u64;
                i.apply_us += applied;
                i.apply_max = i.apply_max.max(applied);
                i.lock_wait_max = i.lock_wait_max.max(waited);
                if is_rect && let Some(t) = i.pending_input.take() {
                    let l = us(t.elapsed());
                    i.lat_n += 1;
                    i.lat_sum += l;
                    i.lat_max = i.lat_max.max(l);
                }
            });
            self.ctx.request_repaint();
        }
        self.ctx.request_repaint();
    }

    fn send(&self, kind: u8, payload: &[u8]) {
        let t = Instant::now();
        if matches!(kind, 10 | 12 | 13 | 14 | 20) {
            self.stats.with(|i| {
                i.mouse_tx += 1;
                i.pending_input.get_or_insert(t);
            });
        }
        let mut w = lock(&self.writer);
        if let Some(stream) = w.as_mut() {
            let mut msg = Vec::with_capacity(5 + payload.len());
            msg.push(kind);
            msg.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            msg.extend_from_slice(payload);
            if stream.write_all(&msg).is_err() {
                *w = None;
            }
        }
        drop(w);
        let took = us(t.elapsed());
        self.stats.with(|i| i.tx_max = i.tx_max.max(took));
    }

    fn send_key(&self, kind: u8, pressed: Option<bool>, name: &str) {
        let mut p = Vec::new();
        if let Some(down) = pressed {
            p.push(u8::from(down));
        }
        p.extend_from_slice(name.as_bytes());
        self.send(kind, &p);
    }

    /// Draws the toolbar and the remote screen in the free area of `ui`;
    /// `active` is false while a dialog covers the tab. `place` is where the
    /// bar was left; it is updated when the user moves it.
    pub fn show(&self, ui: &mut egui::Ui, active: bool, place: &mut BarPlace) -> Shown {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        let t_show = Instant::now();
        self.stats.with(|i| {
            if let Some(prev) = i.last_show {
                i.gap_max = i.gap_max.max(us(t_show.duration_since(prev)));
            }
            i.last_show = Some(t_show);
        });
        let r = self.show_inner(ui, active, place);
        let took = us(t_show.elapsed());
        self.stats.with(|i| {
            i.frames += 1;
            i.show_us += took;
            i.show_max = i.show_max.max(took);
        });
        r
    }

    fn show_inner(&self, ui: &mut egui::Ui, active: bool, place: &mut BarPlace) -> Shown {
        let mut view = lock(&self.view);
        let mut shown_result = Shown::default();
        let (status, ended, need_password, size, connected, cert, end, link, cursor) = {
            let mut s = lock(&self.shared);
            if let Some((img, hot)) = s.cursor_new.take() {
                let tex = ui
                    .ctx()
                    .load_texture("remote-cursor", img, TextureOptions::LINEAR);
                view.cursor = Some((tex, hot));
            }
            (
                s.status.clone(),
                s.ended.clone(),
                s.need_password,
                s.size,
                s.connected,
                s.cert.clone(),
                s.end,
                s.link,
                s.cursor,
            )
        };
        let waiting = ended.is_some() || !connected || need_password || cert.is_some();
        // Full Screen only lasts while the picture (with its tool bar, the way
        // out) is shown: after the connection ends the panels come back.
        if view.fullscreen && waiting {
            view.fullscreen = false;
            if let Some(bar) = &mut view.bar {
                bar.fullscreen = false;
            }
        }
        if view.fullscreen {
            FULL.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // Without a picture to work with, a card in the middle says what
        // happens and what can be done.
        if let Some(text) = &ended {
            let title = match end {
                Some(END_CLOSED) => "Disconnected",
                Some(END_UNREACHABLE) => "The server cannot be reached",
                Some(END_LOST) => "The connection was lost",
                _ => "The session has ended",
            };
            card(ui, |ui| {
                ui.heading(crate::lang::tr(title));
                ui.add_space(4.0);
                ui.weak(crate::lang::msg(text));
                ui.add_space(10.0);
                if ui.button(crate::lang::tr("Reconnect")).clicked() {
                    shown_result.reconnect = true;
                }
            });
            return shown_result;
        }
        if let Some((old, new)) = cert {
            let no_tls = new == "none";
            card(ui, |ui| {
                ui.heading(
                    egui::RichText::new(crate::lang::tr(if no_tls {
                        "The server no longer offers encryption"
                    } else {
                        "The server certificate has changed"
                    }))
                    .color(crate::theme::warn()),
                );
                ui.add_space(4.0);
                ui.label(crate::lang::tr(if no_tls {
                    "It had TLS before. Continue only if TLS was switched off on the server. Otherwise someone may be between you and the server."
                } else {
                    "Trust it only if the server was reinstalled or its certificate renewed. Otherwise someone may be between you and the server."
                }));
                ui.add_space(6.0);
                ui.weak(crate::lang::tr("Remembered:"));
                ui.label(egui::RichText::new(&old).monospace().size(10.5));
                if !no_tls {
                    ui.weak(crate::lang::tr("Now:"));
                    ui.label(egui::RichText::new(&new).monospace().size(10.5));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(crate::lang::tr(if no_tls {
                            "Continue without encryption"
                        } else {
                            "Trust the new certificate"
                        }))
                        .clicked()
                    {
                        lock(&self.shared).cert = None;
                        self.send(29, &[]);
                    }
                    if ui.button(crate::lang::tr("Disconnect")).clicked() {
                        self.close();
                        lock(&self.shared).cert = None;
                    }
                });
            });
            return shown_result;
        }
        if need_password {
            card(ui, |ui| {
                ui.heading(crate::lang::msg(if status.is_empty() {
                    "Password needed"
                } else {
                    &status
                }));
                ui.add_space(8.0);
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut view.password)
                        .password(true)
                        .hint_text(crate::lang::tr("Password")),
                );
                ui.add_space(6.0);
                let go = ui.button(crate::lang::tr("Connect")).clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if go && !view.password.is_empty() {
                    let pw = std::mem::take(&mut view.password);
                    self.send(16, pw.as_bytes());
                    lock(&self.shared).need_password = false;
                }
            });
            return shown_result;
        }
        if !connected {
            card(ui, |ui| {
                ui.spinner();
                ui.add_space(8.0);
                ui.label(crate::lang::msg(&status));
            });
            return shown_result;
        }
        // Copy what changed out of the shared screen (short lock), then upload.
        let t_up = Instant::now();
        let (full, parts) = {
            let mut s = lock(&self.shared);
            let (w, h) = s.size;
            let mut full = None;
            let mut parts = Vec::new();
            if w > 0 && h > 0 {
                if s.resized || view.texture.is_none() {
                    full = Some(egui::ColorImage::from_rgba_premultiplied([w, h], &s.fb));
                    s.resized = false;
                    s.dirty.clear();
                } else {
                    for (x0, y0, x1, y1) in std::mem::take(&mut s.dirty.0) {
                        let mut part = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
                        for row in y0..y1 {
                            part.extend_from_slice(&s.fb[(row * w + x0) * 4..(row * w + x1) * 4]);
                        }
                        parts.push((
                            [x0, y0],
                            egui::ColorImage::from_rgba_premultiplied([x1 - x0, y1 - y0], &part),
                        ));
                    }
                }
            }
            (full, parts)
        };
        let (mut up_px, up_rects) = (0usize, parts.len() + usize::from(full.is_some()));
        if let Some(img) = full {
            up_px += img.pixels().len();
            view.texture = Some(ui.ctx().load_texture(
                "remote-desktop",
                img,
                TextureOptions::LINEAR,
            ));
        }
        for (pos, img) in parts {
            up_px += img.pixels().len();
            if let Some(t) = &mut view.texture {
                t.set_partial(pos, img, TextureOptions::LINEAR);
            }
        }
        if up_rects > 0 {
            let took = us(t_up.elapsed());
            self.stats.with(|i| {
                i.up_rects += up_rects as u64;
                i.up_px += up_px as u64;
                i.up_us += took;
                i.up_max = i.up_max.max(took);
            });
        }
        let Some(tex) = view.texture.clone() else {
            ui.label(crate::lang::tr("Waiting for the first picture..."));
            return shown_result;
        };
        let avail = ui.available_rect_before_wrap();
        let (w, h) = (size.0 as f32, size.1 as f32);
        let ppp = ui.ctx().pixels_per_point();
        let bar = view.bar.get_or_insert_with(|| {
            let cfg = lock(&self.cfg);
            let (host, env, profile, rdp) = cfg.as_ref().map_or_else(
                || ("RDP".to_string(), None, RdpProfile::default(), true),
                |c| (c.host.clone(), c.env, c.profile.clone(), c.rdp),
            );
            let mut bar = RdpBar::new(ui.scope_id().with("rdp bar"), host, env, profile);
            bar.files = true;
            if !rdp {
                bar.set_vnc();
            }
            bar
        });
        // The settings say where the bar is and how the picture is scaled.
        bar.place = *place;
        bar.scale = Scale::from_code(place.scale);
        bar.link = link;
        bar.encrypted = lock(&self.shared).encrypted;
        let (bar_scale, keep_aspect) = (bar.scale, bar.keep_aspect);
        let fit = (avail.width() / w).min(avail.height() / h);
        let is_rdp = lock(&self.cfg).as_ref().is_none_or(|c| c.rdp);
        // A VNC picture larger than the tab (a fixed zoom, or the server kept
        // its size) is shrunk to fit instead of cropped to its middle: the
        // cursor must be able to reach every edge, the taskbar included.
        let scale = bar_scale
            .percent()
            .map_or(fit, |f| if is_rdp { f / ppp } else { (f / ppp).min(fit) });
        // Fit to Window without "Keep Aspect Ratio" fills the tab.
        let stretch = bar_scale == Scale::Fit && !keep_aspect;
        // The remote desktop follows the size of the tab (Fit and Full Screen):
        // asked once the size has stopped changing, so that dragging the window
        // edge does not flood the server.
        if bar_scale == Scale::MatchClient && avail.width() > 150.0 && avail.height() > 100.0 {
            let even = |v: f32| ((v * ppp).round() as i64).clamp(200, 8192) as u16 & !1;
            // The scale of the local screen, so that the remote text is not
            // tiny on a dense one.
            let native = ui
                .input(|i| i.viewport().native_pixels_per_point)
                .unwrap_or(1.0);
            let percent = ((native * 100.0).round() as u16).clamp(100, 500);
            let want = (even(avail.width()), even(avail.height()), percent);
            let now = Instant::now();
            if view.want != (want.0, want.1) {
                view.want = (want.0, want.1);
                view.want_since = Some(now);
            }
            if want != view.asked {
                let settled = view
                    .want_since
                    .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(350));
                if settled {
                    view.asked = want;
                    if (want.0, want.1) != (size.0 as u16, size.1 as u16) || want.2 != 100 {
                        log(&format!("resize request {}x{}", want.0, want.1));
                        let mut p = want.0.to_le_bytes().to_vec();
                        p.extend_from_slice(&want.1.to_le_bytes());
                        p.extend_from_slice(&want.2.to_le_bytes());
                        self.send(26, &p);
                    }
                } else {
                    ui.ctx().request_repaint_after(Duration::from_millis(120));
                }
            }
        }
        // A picture larger than the tab shows its middle part.
        let shown = if stretch {
            avail.size()
        } else {
            vec2(
                (w * scale).min(avail.width()),
                (h * scale).min(avail.height()),
            )
        };
        let rect = egui::Rect::from_center_size(avail.center(), shown);
        let uv = egui::Rect::from_center_size(
            egui::pos2(0.5, 0.5),
            if stretch {
                vec2(1.0, 1.0)
            } else {
                vec2(
                    (shown.x / (w * scale)).min(1.0),
                    (shown.y / (h * scale)).min(1.0),
                )
            },
        );
        view.uv = Some(uv);
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        ui.painter().rect_filled(avail, 0.0, Color32::BLACK);
        ui.painter().image(tex.id(), rect, uv, Color32::WHITE);

        let Some(bar) = view.bar.as_mut() else {
            return shown_result;
        };
        let events = bar.show(ui.ctx(), avail);
        *place = bar.place;
        place.scale = bar.scale.code();
        let mut shot = false;
        for event in events {
            match event {
                BarEvent::FullScreen(full) => {
                    // Not the window's full screen: the app hides its side
                    // panels (see `take_full`) and the picture grows.
                    if full != view.fullscreen {
                        view.fullscreen = full;
                        FULL.store(full, std::sync::atomic::Ordering::Relaxed);
                        ui.ctx().request_repaint();
                    }
                }
                BarEvent::Keys(SpecialKey::CtrlAltDel) => self.send(15, &[]),
                BarEvent::Keys(key) => self.send(24, &[key.code()]),
                BarEvent::Screenshot => shot = true,
                BarEvent::Disconnect => self.close(),
                BarEvent::Files => lock(&self.files).toggle(),
                BarEvent::Apply(p) => self.send_profile(&p),
                BarEvent::SaveProfile(p) => shown_result.save = Some(p),
            }
        }
        let file_msgs = lock(&self.files).show(ui.ctx(), ui.scope_id());
        for (kind, payload) in file_msgs {
            self.send(kind, &payload);
        }
        if shot {
            let text = match self.screenshot() {
                Ok(path) => format!("{} {path}", crate::lang::tr("Screenshot saved:")),
                Err(e) => format!("{} {e}", crate::lang::tr("Cannot save the screenshot:")),
            };
            if let Some(b) = &mut view.bar {
                b.toast(text);
            }
        }
        let covered = view.bar.as_ref().map(|b| b.clone_covers());
        // The remote cursor, where the local pointer is.
        if cursor != Cursor::Arrow
            && active
            && resp.hovered()
            && let Some(p) = ui.input(|i| i.pointer.hover_pos())
            && !covered.iter().flatten().any(|r| r.contains(p))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            if cursor == Cursor::Picture
                && let Some((tex, hot)) = &view.cursor
            {
                // As large as the remote pixels are shown.
                let zoom = vec2(
                    rect.width() / (uv.width() * w),
                    rect.height() / (uv.height() * h),
                );
                let min = p - vec2(f32::from(hot[0]), f32::from(hot[1])) * zoom;
                ui.painter().image(
                    tex.id(),
                    egui::Rect::from_min_size(min, tex.resolution_vec2() * zoom),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
        let focused = resp.has_focus() && active;
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            self.forward(
                ui,
                rect,
                uv,
                size,
                &mut view,
                covered.as_deref().unwrap_or(&[]),
            );
        } else if view.had_focus {
            self.send(18, &[]);
            view.mods = 0;
            view.pasted = false;
        }
        view.had_focus = focused;
        shown_result
    }

    /// The user disconnects.
    fn close(&self) {
        lock(&self.shared).user_closed = true;
        self.send(17, &[]);
    }

    /// Tells the plugin the profile. The speed goes last: it makes the
    /// plugin connect again (once) when anything differs.
    fn send_profile(&self, p: &RdpProfile) {
        let spec = p.spec();
        self.send(21, &[spec.bits]);
        self.send(23, &[u8::from(p.clipboard)]);
        self.send(25, p.shared_folder().unwrap_or_default().as_bytes());
        self.send(27, &[u8::from(p.printer)]);
        self.send(19, &[spec.speed]);
    }

    /// Saves the screen as a PNG in the pictures folder (or the temp folder).
    fn screenshot(&self) -> Result<String, String> {
        let (w, h, fb) = {
            let s = lock(&self.shared);
            (s.size.0 as u32, s.size.1 as u32, s.fb.clone())
        };
        let dir = directories::UserDirs::new()
            .and_then(|d| d.picture_dir().map(|p| p.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir);
        let name = format!(
            "xTemir-rdp-{}.png",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let path = dir.join(name);
        image::save_buffer(&path, &fb, w, h, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
        Ok(path.display().to_string())
    }

    fn forward(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        uv: egui::Rect,
        size: (usize, usize),
        view: &mut View,
        covered: &[egui::Rect],
    ) {
        let over = |p: egui::Pos2| covered.iter().any(|r| r.contains(p));
        let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
        let bits = u8::from(mods.ctrl) | u8::from(mods.alt) << 1 | u8::from(mods.shift) << 2;
        if bits != view.mods {
            view.mods = bits;
            self.send(11, &[bits]);
        }
        let remote = |p: egui::Pos2| {
            let u = uv.min.x + (p.x - rect.min.x) / rect.width() * uv.width();
            let v = uv.min.y + (p.y - rect.min.y) / rect.height() * uv.height();
            let x = (u * size.0 as f32).clamp(0.0, size.0 as f32 - 1.0);
            let y = (v * size.1 as f32).clamp(0.0, size.1 as f32 - 1.0);
            let mut b = (x as u16).to_le_bytes().to_vec();
            b.extend_from_slice(&(y as u16).to_le_bytes());
            b
        };
        // Characters typed this frame (any layout, IME). A plugin that understands
        // message 28 gets these instead of the physical keys that made them.
        let wants_text = lock(&self.cfg).as_ref().is_some_and(|c| !c.rdp);
        let typed: String = events
            .iter()
            .filter(|_| wants_text)
            .filter_map(|e| match e {
                Event::Text(t) => Some(t.as_str()),
                Event::Ime(egui::ImeEvent::Commit(t)) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let mut text_sent = false;
        // Many moves in one frame: only the last one matters.
        let last_move = events
            .iter()
            .rposition(|e| matches!(e, Event::PointerMoved(_)));
        for (n, ev) in events.into_iter().enumerate() {
            match ev {
                Event::PointerMoved(_) if Some(n) != last_move => {}
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    ..
                } => {
                    if repeat && !pressed {
                        continue;
                    }
                    // Ctrl+V (and Shift+Insert on Windows) with files on the
                    // clipboard gives no paste event, only the release of the
                    // key: press it then.
                    if matches!(key, egui::Key::V | egui::Key::Insert) {
                        let held = if key == egui::Key::V {
                            mods.command
                        } else {
                            mods.shift && cfg!(windows)
                        };
                        if !pressed && held && !view.pasted {
                            self.send_key(20, None, key.name());
                        }
                        view.pasted = pressed;
                    }
                    if pressed
                        && !typed.is_empty()
                        && !mods.command
                        && types_text(physical_key.unwrap_or(key))
                    {
                        // A character key: the text says what was typed.
                        if !text_sent {
                            text_sent = true;
                            self.send(28, typed.as_bytes());
                        }
                        continue;
                    }
                    self.send_key(10, Some(pressed), physical_key.unwrap_or(key).name());
                }
                Event::Copy => self.send_key(20, None, egui::Key::C.name()),
                // On Windows Shift+Delete and Shift+Insert come as these too.
                Event::Cut => {
                    let key = if mods.shift && !mods.command {
                        egui::Key::Delete
                    } else {
                        egui::Key::X
                    };
                    self.send_key(20, None, key.name());
                }
                Event::Paste(_) | Event::PasteImage(_) => {
                    view.pasted = true;
                    let key = if mods.shift && !mods.command {
                        egui::Key::Insert
                    } else {
                        egui::Key::V
                    };
                    self.send_key(20, None, key.name());
                }
                Event::PointerMoved(p) if rect.contains(p) && !over(p) => self.send(12, &remote(p)),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } if (rect.contains(pos) && !over(pos)) || !pressed => {
                    let b = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Secondary => 1,
                        PointerButton::Middle => 2,
                        PointerButton::Extra1 => 3,
                        PointerButton::Extra2 => 4,
                    };
                    self.send(12, &remote(pos));
                    self.send(13, &[u8::from(pressed), b]);
                }
                Event::MouseWheel { unit, delta, .. }
                    if !ui.input(|i| i.pointer.hover_pos()).is_some_and(over) =>
                {
                    for (axis, d) in [(0usize, delta.y), (1, delta.x)] {
                        let units = wheel_units(unit, d, &mut view.wheel[axis]);
                        if units != 0 {
                            let mut p = vec![u8::from(axis == 0)];
                            p.extend_from_slice(&units.to_le_bytes());
                            self.send(14, &p);
                        }
                    }
                }
                _ => {}
            }
        }
        if !typed.is_empty() && !text_sent {
            // Text without a key of its own (IME, AltGr on some systems).
            self.send(28, typed.as_bytes());
        }
    }
}

/// Keys that type a character (the others, such as Enter, give no text).
fn types_text(key: egui::Key) -> bool {
    use egui::Key::*;
    key.name().chars().count() == 1
        || matches!(
            key,
            Space
                | Colon
                | Comma
                | Backslash
                | Slash
                | Pipe
                | Questionmark
                | Exclamationmark
                | OpenBracket
                | CloseBracket
                | OpenCurlyBracket
                | CloseCurlyBracket
                | Backtick
                | Minus
                | Period
                | Plus
                | Equals
                | Semicolon
                | Quote
                | IntlBackslash
        )
}

/// RDP wheel units (120 is one notch). A mouse turns whole notches; a
/// touchpad gives points, which are collected so that it does not race.
fn wheel_units(unit: egui::MouseWheelUnit, delta: f32, rest: &mut f32) -> i16 {
    if delta == 0.0 {
        return 0;
    }
    if unit != egui::MouseWheelUnit::Point {
        return (delta.signum() * 120.0) as i16;
    }
    *rest += delta / 50.0 * 120.0;
    if rest.abs() < 12.0 {
        return 0;
    }
    let units = rest.clamp(-255.0, 255.0).trunc();
    *rest -= units;
    units as i16
}

/// A narrow column in the middle of the tab.
fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).max(12.0));
        ui.set_max_width(440.0_f32.min(ui.available_width()));
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touchpad_scrolls_slowly_and_a_mouse_by_notches() {
        let mut rest = 0.0;
        assert_eq!(
            wheel_units(egui::MouseWheelUnit::Line, -1.0, &mut rest),
            -120
        );
        assert_eq!(wheel_units(egui::MouseWheelUnit::Point, 2.0, &mut rest), 0);
        assert_eq!(wheel_units(egui::MouseWheelUnit::Point, 5.0, &mut rest), 16);
    }

    #[test]
    fn far_apart_changes_stay_separate() {
        let mut d = Dirty::default();
        d.add((0, 0, 60, 20));
        d.add((1000, 700, 1060, 720));
        assert_eq!(d.0.len(), 2);
        // Touching ones merge.
        d.add((60, 0, 120, 20));
        assert_eq!(d.0.len(), 2);
        assert!(d.0.contains(&(0, 0, 120, 20)));
        // Too many pieces collapse into one box.
        for i in 0..20 {
            d.add((i * 100, 300, i * 100 + 10, 310));
        }
        assert!(d.0.len() <= Dirty::MAX);
    }

    /// What the plugin gets when `steps` (modifiers and events of one frame
    /// each) happen in the picture: `kind:payload`.
    fn sent(rdp: bool, steps: Vec<(egui::Modifiers, Vec<Event>)>) -> Vec<String> {
        let ctx = egui::Context::default();
        let frames = Frames::start(&ctx).unwrap();
        frames.configure("host".into(), None, RdpProfile::default(), rdp);
        let env = frames.env();
        let (addr, token) = env.split_once('/').unwrap();
        let mut s = TcpStream::connect(addr).unwrap();
        put(&mut s, 0, token.as_bytes());
        while lock(&frames.writer).is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut view = View::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(100.0, 100.0));
        let uv = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1.0, 1.0));
        for (mods, events) in steps {
            let mut raw = egui::RawInput::default();
            raw.events = vec![Event::ModifiersChanged(mods)];
            raw.events.extend(events);
            let mut first = true;
            let mut out = ctx.run_ui(raw, |ui| {
                if std::mem::take(&mut first) {
                    frames.forward(ui, rect, uv, (100, 100), &mut view, &[]);
                }
            });
            out.textures_delta.clear();
        }
        frames.send(99, &[]);
        let mut got = Vec::new();
        loop {
            let (kind, b) = read_message(&mut s).unwrap();
            if kind == 99 {
                return got;
            }
            // The first byte of a key message is 1 (pressed) or 0.
            let text = match kind {
                10 => format!("{}{}", b[0], String::from_utf8_lossy(&b[1..])),
                11 => b[0].to_string(),
                _ => String::from_utf8_lossy(&b).into_owned(),
            };
            got.push(format!("{kind}:{text}"));
        }
    }

    fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn a_typed_sign_is_sent_once() {
        use egui::{Key, Modifiers as M};
        for (k, text) in [(Key::Minus, "-"), (Key::Comma, ","), (Key::A, "a")] {
            let down = vec![key(k, true, M::NONE), Event::Text(text.into())];
            let up = vec![key(k, false, M::NONE)];
            let got = sent(false, vec![(M::NONE, down), (M::NONE, up)]);
            // The plugin ignores the release of a key it did not press.
            assert_eq!(got, [format!("28:{text}"), format!("10:0{}", k.name())]);
        }
    }

    #[test]
    fn shift_delete_and_insert_stay_what_they_are() {
        use egui::{Key, Modifiers as M};
        let up = |k| (M::SHIFT, vec![key(k, false, M::SHIFT)]);
        let got = sent(true, vec![(M::SHIFT, vec![Event::Cut]), up(Key::Delete)]);
        assert_eq!(got, ["11:4", "20:Delete", "10:0Delete"]);
        let paste = Event::Paste("x".into());
        let got = sent(true, vec![(M::SHIFT, vec![paste]), up(Key::Insert)]);
        assert_eq!(got, ["11:4", "20:Insert", "10:0Insert"]);
        // Ctrl+X is still a cut.
        let ctrl = M::CTRL | M::COMMAND;
        assert_eq!(sent(true, vec![(ctrl, vec![Event::Cut])]), ["11:1", "20:X"]);
    }

    #[test]
    fn ctrl_v_is_sent_once() {
        use egui::{Key, Modifiers as M};
        let ctrl = M::CTRL | M::COMMAND;
        let both = ctrl | M::SHIFT;
        let up = |m| (m, vec![key(Key::V, false, m)]);
        // Ctrl+Shift+V comes as a key.
        let got = sent(true, vec![(both, vec![key(Key::V, true, both)]), up(both)]);
        assert_eq!(got, ["11:5", "10:1V", "10:0V"]);
        // Text on the clipboard, then files (no event for the press).
        let paste = Event::Paste("x".into());
        let got = sent(true, vec![(ctrl, vec![paste]), up(ctrl), up(ctrl)]);
        assert_eq!(got, ["11:1", "20:V", "10:0V", "20:V", "10:0V"]);
    }

    fn put(s: &mut TcpStream, kind: u8, body: &[u8]) {
        let mut m = vec![kind];
        m.extend_from_slice(&(body.len() as u32).to_le_bytes());
        m.extend_from_slice(body);
        s.write_all(&m).unwrap();
    }

    #[test]
    fn rectangles_reach_the_screen_and_input_goes_back() {
        let frames = Frames::start(&egui::Context::default()).unwrap();
        let env = frames.env();
        let (addr, token) = env.split_once('/').unwrap();
        // A wrong token is refused, the right one accepted afterwards.
        let mut bad = TcpStream::connect(addr).unwrap();
        put(&mut bad, 0, b"wrong");
        let mut s = TcpStream::connect(addr).unwrap();
        put(&mut s, 0, token.as_bytes());
        put(&mut s, 1, &[4, 0, 2, 0]);
        let mut rect = vec![1, 0, 0, 0, 2, 0, 2, 0];
        rect.extend_from_slice(&[255u8; 16]);
        put(&mut s, 2, &rect);
        put(&mut s, 3, b"Connected");
        for _ in 0..100 {
            if lock(&frames.shared).status == "Connected" {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let sh = lock(&frames.shared);
            assert_eq!(sh.size, (4, 2));
            assert_eq!(sh.dirty.0, vec![(0, 0, 4, 2)]);
            assert_eq!(&sh.fb[4..8], &[255, 255, 255, 255]);
            assert_eq!(&sh.fb[0..4], &[0, 0, 0, 0]);
        }
        frames.send(15, &[]);
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (kind, body) = read_message(&mut s).unwrap();
        assert_eq!((kind, body.len()), (15, 0));
    }
}
