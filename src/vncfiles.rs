//! File transfer window of a VNC tab: browse the remote folder, download,
//! upload (button or drop files on the window), new folder.
//!
//! The work is done by the xtemir-vnc plugin (TightVNC 1.x file transfer
//! extension, on a second connection). Messages, as in `src/ft.rs` there:
//!
//! xTemir -> plugin: 30 list (path), 31 download (id u32, size u64, remote len
//! u16, remote, local), 32 upload (id u32, remote len u16, remote, local),
//! 33 cancel (id u32), 34 new folder (path). Numbers are little endian.
//!
//! plugin -> xTemir: 30 listing (path len u16, path, then per entry: folder u8,
//! size u64, modified u32, name len u16, name), 31 progress (id u32, done u64,
//! total u64), 32 result (id u32, ok u8, text; id 0 is a list or a folder).

use eframe::egui::{self, Align, Layout, RichText};

use crate::lang::tr;
use crate::files::view::size_text;

struct Entry {
    dir: bool,
    size: u64,
    mtime: u32,
    name: String,
}

#[derive(PartialEq)]
enum State {
    Running,
    Done,
    Failed(String),
}

struct Transfer {
    id: u32,
    name: String,
    upload: bool,
    done: u64,
    total: u64,
    state: State,
    /// The folder was listed again after this upload.
    listed: bool,
}

#[derive(Default)]
pub struct Files {
    pub open: bool,
    path: String,
    entries: Vec<Entry>,
    /// Waiting for a listing.
    loading: bool,
    error: Option<String>,
    selected: Option<usize>,
    transfers: Vec<Transfer>,
    next_id: u32,
    new_folder: String,
    asked: bool,
}

fn u16_at(b: &[u8], i: usize) -> usize {
    b.get(i..i + 2)
        .map_or(0, |v| u16::from_le_bytes([v[0], v[1]]) as usize)
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4)
        .map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8)
        .map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap_or([0; 8])))
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(dir: &str) -> String {
    let t = dir.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => t[..i].to_string(),
    }
}

fn date(seconds: u32) -> String {
    if seconds == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(i64::from(seconds), 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// A message to send to the plugin.
pub type Msg = (u8, Vec<u8>);

fn list_msg(path: &str) -> Msg {
    (30, path.as_bytes().to_vec())
}

impl Files {
    /// A file transfer message of the plugin (30 to 32).
    pub fn on_message(&mut self, kind: u8, b: &[u8]) {
        match kind {
            30 => {
                let n = u16_at(b, 0);
                self.path = String::from_utf8_lossy(b.get(2..2 + n).unwrap_or(&[])).into_owned();
                let mut i = 2 + n;
                let mut entries = Vec::new();
                while i + 15 <= b.len() {
                    let (dir, size, mtime, len) = (
                        b[i] != 0,
                        u64_at(b, i + 1),
                        u32_at(b, i + 9),
                        u16_at(b, i + 13),
                    );
                    i += 15;
                    let name =
                        String::from_utf8_lossy(b.get(i..i + len).unwrap_or(&[])).into_owned();
                    i += len;
                    entries.push(Entry {
                        dir,
                        size,
                        mtime,
                        name,
                    });
                }
                self.entries = entries;
                self.selected = None;
                self.loading = false;
                self.error = None;
            }
            31 => {
                let id = u32_at(b, 0);
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.done = u64_at(b, 4);
                    t.total = u64_at(b, 12);
                }
            }
            32 => {
                let id = u32_at(b, 0);
                let ok = b.get(4).is_some_and(|v| *v != 0);
                let text = String::from_utf8_lossy(b.get(5..).unwrap_or(&[])).into_owned();
                if id == 0 {
                    self.loading = false;
                    self.error = (!ok).then_some(text);
                } else if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.state = if ok { State::Done } else { State::Failed(text) };
                    if ok {
                        t.done = t.total.max(t.done);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    fn start(&mut self, name: String, upload: bool, total: u64) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.transfers.push(Transfer {
            id,
            name,
            upload,
            done: 0,
            total,
            state: State::Running,
            listed: false,
        });
        id
    }

    fn upload(&mut self, local: &std::path::Path, out: &mut Vec<Msg>) {
        let Some(name) = local.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return;
        };
        let total = std::fs::metadata(local).map_or(0, |m| m.len());
        let id = self.start(name.clone(), true, total);
        let remote = join(
            if self.path.is_empty() {
                "/"
            } else {
                &self.path
            },
            &name,
        );
        let mut p = id.to_le_bytes().to_vec();
        p.extend_from_slice(&(remote.len() as u16).to_le_bytes());
        p.extend_from_slice(remote.as_bytes());
        p.extend_from_slice(local.to_string_lossy().as_bytes());
        out.push((32, p));
    }

    fn download(&mut self, entry: usize, local: &std::path::Path, out: &mut Vec<Msg>) {
        let Some(e) = self.entries.get(entry) else {
            return;
        };
        let (name, size) = (e.name.clone(), e.size);
        let remote = join(
            if self.path.is_empty() {
                "/"
            } else {
                &self.path
            },
            &name,
        );
        let id = self.start(name, false, size);
        let mut p = id.to_le_bytes().to_vec();
        p.extend_from_slice(&size.to_le_bytes());
        p.extend_from_slice(&(remote.len() as u16).to_le_bytes());
        p.extend_from_slice(remote.as_bytes());
        p.extend_from_slice(local.to_string_lossy().as_bytes());
        out.push((31, p));
    }

    /// Draws the window when it is open. Returns the messages to send to the plugin.
    pub fn show(&mut self, ctx: &egui::Context, id: egui::Id) -> Vec<Msg> {
        let mut out = Vec::new();
        if !self.open {
            self.asked = false;
            return out;
        }
        if !self.asked {
            self.asked = true;
            self.loading = true;
            out.push(list_msg(&self.path));
        }
        // Files dropped on the window go to the folder shown.
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            let p = f.path().to_path_buf();
            if !p.as_os_str().is_empty() {
                self.upload(&p, &mut out);
            }
        }
        let mut open = true;
        let mut go: Option<String> = None;
        egui::Window::new(tr("File transfer"))
            .id(id.with("vnc files"))
            .open(&mut open)
            .default_size([520.0, 420.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("\u{2191}")
                        .on_hover_text(tr("Parent folder"))
                        .clicked()
                    {
                        go = Some(parent(&self.path));
                    }
                    if ui.button("\u{27f3}").on_hover_text(tr("Refresh")).clicked() {
                        go = Some(self.path.clone());
                    }
                    ui.label(
                        RichText::new(if self.path.is_empty() {
                            "/"
                        } else {
                            &self.path
                        })
                        .strong(),
                    );
                    if self.loading {
                        ui.spinner();
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 90, 90), e);
                }
                let mut enter: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("vnc files list")
                    .max_height(240.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (i, e) in self.entries.iter().enumerate() {
                            let label = if e.dir {
                                format!("\u{1F4C1} {}", e.name)
                            } else {
                                format!("    {}", e.name)
                            };
                            let r = ui.horizontal(|ui| {
                                let r = ui.selectable_label(self.selected == Some(i), label);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(date(e.mtime)).weak());
                                    if !e.dir {
                                        ui.label(RichText::new(size_text(e.size)).weak());
                                    }
                                });
                                r
                            });
                            if r.inner.clicked() {
                                self.selected = Some(i);
                            }
                            if r.inner.double_clicked() && e.dir {
                                enter = Some(join(
                                    if self.path.is_empty() {
                                        "/"
                                    } else {
                                        &self.path
                                    },
                                    &e.name,
                                ));
                            }
                        }
                        if self.entries.is_empty() && !self.loading {
                            ui.label(RichText::new(tr("Empty folder")).weak());
                        }
                    });
                if enter.is_some() {
                    go = enter;
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let file = self
                        .selected
                        .filter(|i| self.entries.get(*i).is_some_and(|e| !e.dir));
                    if ui
                        .add_enabled(file.is_some(), egui::Button::new(tr("Download")))
                        .clicked()
                        && let Some(i) = file
                        && let Some(e) = self.entries.get(i)
                        && let Some(local) =
                            rfd::FileDialog::new().set_file_name(&e.name).save_file()
                    {
                        self.download(i, &local, &mut out);
                    }
                    if ui.button(tr("Upload...")).clicked()
                        && let Some(files) = rfd::FileDialog::new().pick_files()
                    {
                        for f in files {
                            self.upload(&f, &mut out);
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_folder)
                            .hint_text(tr("New folder"))
                            .desired_width(110.0),
                    );
                    let name = self.new_folder.trim().to_string();
                    let valid = !name.is_empty()
                        && !name.contains('/')
                        && !name.contains('\\')
                        && name != "."
                        && name != "..";
                    if ui
                        .add_enabled(valid, egui::Button::new("+"))
                        .on_hover_text(tr("Create the folder"))
                        .clicked()
                    {
                        out.push((
                            34,
                            join(
                                if self.path.is_empty() {
                                    "/"
                                } else {
                                    &self.path
                                },
                                &name,
                            )
                            .into_bytes(),
                        ));
                        self.new_folder.clear();
                        go = Some(self.path.clone());
                    }
                });
                ui.label(
                    RichText::new(tr("Drop files here to upload them to this folder."))
                        .weak()
                        .size(11.0),
                );
                if !self.transfers.is_empty() {
                    ui.separator();
                    let mut cancel = Vec::new();
                    egui::ScrollArea::vertical()
                        .id_salt("vnc files transfers")
                        .max_height(120.0)
                        .show(ui, |ui| {
                            for t in &self.transfers {
                                ui.horizontal(|ui| {
                                    ui.label(if t.upload { "\u{2191}" } else { "\u{2193}" });
                                    ui.label(&t.name);
                                    match &t.state {
                                        State::Running => {
                                            let f = if t.total == 0 {
                                                0.0
                                            } else {
                                                (t.done as f32 / t.total as f32).min(1.0)
                                            };
                                            ui.add(
                                                egui::ProgressBar::new(f)
                                                    .desired_width(110.0)
                                                    .text(size_text(t.done)),
                                            );
                                            if ui
                                                .small_button("\u{00d7}")
                                                .on_hover_text(tr("Cancel"))
                                                .clicked()
                                            {
                                                cancel.push(t.id);
                                            }
                                        }
                                        State::Done => {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(90, 190, 110),
                                                tr("Done"),
                                            );
                                        }
                                        State::Failed(e) => {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(230, 90, 90),
                                                e,
                                            );
                                        }
                                    }
                                });
                            }
                        });
                    for id in cancel {
                        out.push((33, id.to_le_bytes().to_vec()));
                    }
                    if self.transfers.iter().any(|t| t.state != State::Running)
                        && ui.small_button(tr("Clear finished")).clicked()
                    {
                        self.transfers.retain(|t| t.state == State::Running);
                    }
                }
            });
        if !open {
            self.open = false;
        }
        // A finished upload changes the folder shown.
        for t in &mut self.transfers {
            if t.upload && t.state == State::Done && !t.listed {
                t.listed = true;
                go = Some(self.path.clone());
            }
        }
        if let Some(path) = go {
            self.loading = true;
            out.push(list_msg(&path));
        }
        out
    }
}
