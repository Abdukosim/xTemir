//! The picture of a remote desktop (RDP plugin) drawn inside the tab.
//!
//! A plugin with `frames = true` is started with `XTEMIR_FRAMES=ADDR/TOKEN`
//! in its environment. xTemir listens on `127.0.0.1` (one connection, checked
//! with the token); the plugin sends the changed rectangles of the screen and
//! xTemir sends the keyboard and mouse back. Messages are
//! `kind: u8, length: u32 (little endian), payload`.
//!
//! plugin -> xTemir: 0 token, 1 size (w u16, h u16), 2 rectangle (x, y, w, h
//! u16, then RGBA bytes), 3 status text, 4 ended (text), 5 needs a password.
//!
//! xTemir -> plugin: 10 key (pressed u8, key name), 11 modifiers (bit 1 ctrl,
//! 2 alt, 4 shift), 12 mouse move (x, y u16 in remote pixels), 13 mouse button
//! (pressed u8, button u8: 0 left, 1 right, 2 middle, 3 and 4 extra), 14 wheel
//! (vertical u8, units i16), 15 Ctrl+Alt+Del, 16 password (text), 17 close,
//! 18 release all keys, 19 speed (0 low, 1 medium, 2 quality), 20 tap (key name).
//!
//! What happens is written to `xtemir-frames.log` in the temp folder.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Event, EventFilter, PointerButton, Sense, TextureOptions, vec2};

const MAX_PAYLOAD: usize = 64 << 20;

pub fn log(text: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("xtemir-frames.log"))
    {
        let _ = writeln!(f, "{text}");
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Shared {
    size: (usize, usize),
    /// The whole screen as RGBA.
    fb: Vec<u8>,
    /// Changed area not yet copied to the texture: x0, y0, x1, y1.
    dirty: Option<(usize, usize, usize, usize)>,
    resized: bool,
    status: String,
    ended: Option<String>,
    need_password: bool,
    connected: bool,
}

#[derive(Default)]
struct View {
    texture: Option<egui::TextureHandle>,
    password: String,
    mods: u8,
    had_focus: bool,
    speed: u8,
}

pub struct Frames {
    shared: Mutex<Shared>,
    writer: Mutex<Option<TcpStream>>,
    view: Mutex<View>,
    ctx: egui::Context,
    token: String,
    addr: String,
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
    log(&format!("pid {pid}: registered, waiting for {}", frames.addr));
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
        });
        let me = frames.clone();
        std::thread::spawn(move || me.accept(&listener));
        Ok(frames)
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
            let mut s = lock(&self.shared);
            match kind {
                1 => {
                    let (w, h) = (u16_at(&body, 0), u16_at(&body, 2));
                    log(&format!("remote size {w}x{h}"));
                    s.size = (w, h);
                    s.fb = vec![0; w * h * 4];
                    s.resized = true;
                    s.dirty = Some((0, 0, w, h));
                    s.connected = true;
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
                        s.fb[dst..dst + w * 4].copy_from_slice(&data[row * w * 4..(row + 1) * w * 4]);
                    }
                    s.dirty = Some(match s.dirty {
                        Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x + w), d.max(y + h)),
                        None => (x, y, x + w, y + h),
                    });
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
                5 => {
                    s.need_password = true;
                    s.status = "Password needed".into();
                }
                _ => {}
            }
            drop(s);
            self.ctx.request_repaint();
        }
        self.ctx.request_repaint();
    }

    fn send(&self, kind: u8, payload: &[u8]) {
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
    /// `active` is false while a dialog covers the tab.
    pub fn show(&self, ui: &mut egui::Ui, active: bool) {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        let mut view = lock(&self.view);
        let (status, ended, need_password, size, connected) = {
            let s = lock(&self.shared);
            (s.status.clone(), s.ended.clone(), s.need_password, s.size, s.connected)
        };
        ui.horizontal(|ui| {
            ui.colored_label(Color32::from_rgb(90, 200, 120), "TLS+NLA");
            ui.label(if let Some(e) = &ended { e } else { &status });
            if ended.is_none() && connected {
                ui.separator();
                if ui.button("Ctrl+Alt+Del").clicked() {
                    self.send(15, &[]);
                }
                let label = ["Low", "Medium", "Quality"][usize::from(view.speed.min(2))];
                ui.menu_button(format!("Speed: {label}"), |ui| {
                    for (i, name) in ["Low", "Medium", "Quality"].iter().enumerate() {
                        if ui.selectable_label(usize::from(view.speed) == i, *name).clicked() {
                            view.speed = i as u8;
                            self.send(19, &[i as u8]);
                            ui.close();
                        }
                    }
                });
                if ui.button("Disconnect").clicked() {
                    self.send(17, &[]);
                }
            }
        });
        if ended.is_some() {
            return;
        }
        if need_password {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut view.password)
                        .password(true)
                        .hint_text("Password"),
                );
                let go = ui.button("Connect").clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if go && !view.password.is_empty() {
                    let pw = std::mem::take(&mut view.password);
                    self.send(16, pw.as_bytes());
                    lock(&self.shared).need_password = false;
                }
            });
            return;
        }
        // Copy what changed into the texture.
        {
            let mut s = lock(&self.shared);
            let (w, h) = s.size;
            if w > 0 && h > 0 {
                if s.resized || view.texture.is_none() {
                    let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &s.fb);
                    view.texture = Some(ui.ctx().load_texture("remote-desktop", img, TextureOptions::LINEAR));
                    s.resized = false;
                    s.dirty = None;
                } else if let Some((x0, y0, x1, y1)) = s.dirty.take() {
                    let mut part = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
                    for row in y0..y1 {
                        part.extend_from_slice(&s.fb[(row * w + x0) * 4..(row * w + x1) * 4]);
                    }
                    let img = egui::ColorImage::from_rgba_unmultiplied([x1 - x0, y1 - y0], &part);
                    if let Some(t) = &mut view.texture {
                        t.set_partial([x0, y0], img, TextureOptions::LINEAR);
                    }
                }
            }
        }
        let Some(tex) = view.texture.clone() else {
            ui.label("Waiting for the first picture...");
            return;
        };
        let avail = ui.available_rect_before_wrap();
        let (w, h) = (size.0 as f32, size.1 as f32);
        let scale = (avail.width() / w).min(avail.height() / h);
        let rect = egui::Rect::from_center_size(avail.center(), vec2(w * scale, h * scale));
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        ui.painter().rect_filled(avail, 0.0, Color32::BLACK);
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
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
            self.forward(ui, rect, size, &mut view);
        } else if view.had_focus {
            self.send(18, &[]);
            view.mods = 0;
        }
        view.had_focus = focused;
    }

    fn forward(&self, ui: &egui::Ui, rect: egui::Rect, size: (usize, usize), view: &mut View) {
        let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
        let bits = u8::from(mods.ctrl) | u8::from(mods.alt) << 1 | u8::from(mods.shift) << 2;
        if bits != view.mods {
            view.mods = bits;
            self.send(11, &[bits]);
        }
        let remote = |p: egui::Pos2| {
            let x = ((p.x - rect.min.x) / rect.width() * size.0 as f32).clamp(0.0, size.0 as f32 - 1.0);
            let y = ((p.y - rect.min.y) / rect.height() * size.1 as f32).clamp(0.0, size.1 as f32 - 1.0);
            let mut b = (x as u16).to_le_bytes().to_vec();
            b.extend_from_slice(&(y as u16).to_le_bytes());
            b
        };
        for ev in events {
            match ev {
                Event::Key { key, physical_key, pressed, repeat, .. } => {
                    if repeat && !pressed {
                        continue;
                    }
                    self.send_key(10, Some(pressed), physical_key.unwrap_or(key).name());
                }
                Event::Copy => self.send_key(20, None, egui::Key::C.name()),
                Event::Cut => self.send_key(20, None, egui::Key::X.name()),
                Event::Paste(_) => self.send_key(20, None, egui::Key::V.name()),
                Event::PointerMoved(p) if rect.contains(p) => self.send(12, &remote(p)),
                Event::PointerButton { pos, button, pressed, .. } if rect.contains(pos) || !pressed => {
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
                Event::MouseWheel { delta, .. } => {
                    for (vertical, d) in [(1u8, delta.y), (0u8, delta.x)] {
                        if d != 0.0 {
                            let units = (d.signum() * 120.0) as i16;
                            let mut p = vec![vertical];
                            p.extend_from_slice(&units.to_le_bytes());
                            self.send(14, &p);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert_eq!(sh.dirty, Some((0, 0, 4, 2)));
            assert_eq!(&sh.fb[4..8], &[255, 255, 255, 255]);
            assert_eq!(&sh.fb[0..4], &[0, 0, 0, 0]);
        }
        frames.send(15, &[]);
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (kind, body) = read_message(&mut s).unwrap();
        assert_eq!((kind, body.len()), (15, 0));
    }
}
