//! The two pane file window in the style of WinSCP: this computer on the
//! left, the server on the right, with menus, function keys and drag and drop.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use eframe::egui::{self, Key, Modifiers, Sense};
use egui_extras::{Column, TableBuilder};

use crate::config::Session;
use crate::offer::Offer;
use crate::files::protocol::{self as sftp, Entry};
use crate::files::protocol::{Diff, SyncKind, SyncOp};
use crate::files::session::{Answer, Choice, Conflict, Connection, Reply, Request, Rule, Rules};
use crate::files::queue::{Row, Saved, State, Store, Transfer};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Side {
    Local,
    Remote,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Local => Self::Remote,
            Self::Remote => Self::Local,
        }
    }
}

/// The folders visited before and after this one (the ← and → buttons).
#[derive(Default)]
struct NavHist {
    back: Vec<String>,
    fwd: Vec<String>,
    /// The next change comes from ← or →: it is not a new visit.
    skip: bool,
}

impl NavHist {
    fn visit(&mut self, from: &str, to: &str) {
        if !from.is_empty() && from != to {
            if self.skip {
                self.skip = false;
            } else {
                self.back.push(from.to_string());
                self.fwd.clear();
            }
        } else {
            self.skip = false;
        }
    }
}

struct Item {
    name: String,
    is_dir: bool,
    size: u64,
    /// Seconds since 1970.
    modified: i64,
    /// Unix permission bits, only known for the server.
    mode: u32,
    uid: u32,
    gid: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortBy {
    Name,
    Size,
    Changed,
    Rights,
}

struct Pane {
    /// Editable path field.
    path: String,
    /// The folder that is actually shown.
    shown: String,
    items: Vec<Item>,
    selected: BTreeSet<String>,
    /// Start of a Shift range.
    anchor: Option<String>,
    /// The row that the arrow keys move.
    cursor: Option<String>,
    sort: (SortBy, bool),
    scroll: bool,
    /// Search box of this side: only names containing it are shown.
    filter: String,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            path: String::new(),
            shown: String::new(),
            items: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            cursor: None,
            sort: (SortBy::Name, false),
            scroll: false,
            filter: String::new(),
        }
    }
}

impl Pane {
    fn set(&mut self, path: String, items: Vec<Item>) {
        // A refresh keeps the selection, another folder drops it.
        if path == self.shown {
            let names: BTreeSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
            self.selected.retain(|n| names.contains(n.as_str()));
        } else {
            self.selected.clear();
            self.anchor = None;
            self.cursor = None;
            self.filter.clear();
        }
        self.path.clone_from(&path);
        self.shown = path;
        self.items = items;
    }

    /// Indices of the rows in display order. Folders always come first.
    fn order(&self, hidden: bool) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        let mut order: Vec<usize> = (0..self.items.len())
            .filter(|&i| hidden || !self.items[i].name.starts_with('.'))
            .filter(|&i| needle.is_empty() || self.items[i].name.to_lowercase().contains(&needle))
            .collect();
        let (by, descending) = self.sort;
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.items[a], &self.items[b]);
            let key = match by {
                SortBy::Name => std::cmp::Ordering::Equal,
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Changed => a.modified.cmp(&b.modified),
                SortBy::Rights => a.mode.cmp(&b.mode),
            };
            let key = key.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            b.is_dir
                .cmp(&a.is_dir)
                .then(if descending { key.reverse() } else { key })
        });
        order
    }

    fn chosen(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .filter(|i| self.selected.contains(&i.name))
    }

    fn select(&mut self, order: &[usize], row: usize, modifiers: Modifiers) {
        let name = self.items[order[row]].name.clone();
        let anchor = self
            .anchor
            .as_ref()
            .and_then(|a| order.iter().position(|&i| &self.items[i].name == a));
        match anchor {
            Some(a) if modifiers.shift => {
                self.selected = order[a.min(row)..=a.max(row)]
                    .iter()
                    .map(|&i| self.items[i].name.clone())
                    .collect();
            }
            _ if modifiers.command => {
                if !self.selected.remove(&name) {
                    self.selected.insert(name.clone());
                }
                self.anchor = Some(name.clone());
            }
            _ => {
                self.selected = [name.clone()].into();
                self.anchor = Some(name.clone());
            }
        }
        self.cursor = Some(name);
    }

    fn step(&mut self, order: &[usize], down: bool, modifiers: Modifiers) {
        if order.is_empty() {
            return;
        }
        let at = self
            .cursor
            .as_ref()
            .and_then(|c| order.iter().position(|&i| &self.items[i].name == c));
        let row = match at {
            Some(row) if down => (row + 1).min(order.len() - 1),
            Some(row) => row.saturating_sub(1),
            None => 0,
        };
        let shift = Modifiers {
            shift: modifiers.shift,
            ..Default::default()
        };
        self.select(order, row, shift);
        self.scroll = true;
    }

    fn summary(&self) -> String {
        let selected: Vec<&Item> = self.chosen().collect();
        if selected.is_empty() {
            return format!("{} item(s)", self.items.len());
        }
        let bytes = selected.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
        format!(
            "{} of {} selected, {}",
            selected.len(),
            self.items.len(),
            size_text(bytes)
        )
    }
}

enum Command {
    /// To the other side.
    Copy,
    /// To the other side, going on with a copy that was cut off.
    CopyResume,
    Rename,
    NewFolder,
    Delete,
    Properties,
    Refresh,
    Parent,
    Home,
    Open(String),
    /// The favorite folders of this server.
    Bookmarks,
    /// A file here, with the program the system has for it.
    OpenDefault(String),
    /// Show the file in the built-in viewer (read-only) or editor.
    View,
    Edit,
    /// A double-click on a file of the server: the option says what it does.
    DoubleClick,
    EditBuiltin,
    /// Serve the files through sudo, or stop doing so.
    Sudo,
    /// Ask for a program, then open the files with it.
    OpenWith,
    Go(String),
    SelectAll,
    Invert,
    Clear,
    Sort(SortBy),
    /// A shell to the same server.
    Terminal,
    /// Back and forward in the folders visited.
    Back,
    Forward,
}

/// Something only the application can do.
pub enum ViewEvent {
    /// Connect again.
    Reconnect,
    /// Open a shell to the same server.
    Terminal,
    /// The speed limit was chosen in the transfers panel (KB/s, 0 = none).
    SpeedLimit(u32),
    /// The graph time window was chosen (minutes).
    GraphMinutes(u32),
    /// A cipher was chosen next to Reconnect.
    Cipher(String),
    /// "Start transfers at" was changed (empty = at once).
    StartAt(String),
    /// "Skip identical files" was switched.
    SkipIdentical(bool),
    /// The Transfers & Queue panel was shown or hidden.
    QueuePanel(bool),
    /// The Type and Owner/Group columns were switched.
    Columns(bool, bool),
    /// Open the options page of the audit log.
    AuditSettings,
    /// Connect again with the files served by `sudo` (`Some` password), or
    /// without it (`None`); then send `retry`.
    Sudo {
        password: Option<Zeroizing<String>>,
        retry: Option<Request>,
    },
}

enum Prompt {
    NewFolder(Side, String),
    Rename {
        side: Side,
        from: String,
        name: String,
    },
    Delete(Side, Vec<String>),
    /// A file that is there already; the transfer waits for the answer.
    Exists {
        conflict: Conflict,
        rules: Rules,
        /// The answer holds for the other files of the same kind.
        all: bool,
    },
    Properties {
        paths: Vec<String>,
        mode: u32,
        octal: String,
        /// Type, size text and modified time of the first item.
        info: PropInfo,
    },
    /// The password of sudo, and the request that was refused.
    Sudo {
        password: Zeroizing<String>,
        retry: Option<Request>,
    },
}

/// What the Properties window shows about the chosen items.
#[derive(Clone, Default)]
struct PropInfo {
    folder: bool,
    path: String,
    modified: i64,
    /// Bytes, files and folders; `None` until the server has counted.
    usage: Option<(u64, u64, u64)>,
    uid: u32,
    gid: u32,
    new_uid: u32,
    new_gid: u32,
    users: Vec<(String, u32)>,
    groups: Vec<(String, u32)>,
    recursive: bool,
}

/// A text file open in the built-in viewer or editor.
struct Editor {
    side: Side,
    path: String,
    text: String,
    /// What is stored (to see unsaved changes).
    saved: String,
    /// The file used Windows line ends; they are put back when saving.
    crlf: bool,
    editable: bool,
    saving: bool,
    error: String,
    confirm_close: bool,
}

/// What was dragged from a pane.
struct Dragged(Side);

/// A file of the server that is open in another program; saving it there
/// uploads it again.
struct Watch {
    remote: String,
    local: PathBuf,
    name: String,
    stamp: (std::time::SystemTime, u64),
    /// When the file was seen to change; it is sent a moment later, when the
    /// program has finished writing.
    changed: Option<std::time::Instant>,
}

/// The files of a download that is going to open in a program.
struct EditWait {
    program: String,
    files: Vec<(String, PathBuf)>,
}

fn file_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Starts a program with some files, without waiting for it.
fn launch(program: &str, files: &[PathBuf]) -> Result<(), String> {
    let program = program.trim().trim_matches('"');
    std::process::Command::new(program)
        .args(files)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start {program}: {e}"))
}

/// The entries of the global SFTP menu that act on a file window.
#[derive(Clone, Copy, Debug)]
pub enum FilesMenu {
    Upload,
    Download,
    Transfers,
    ResumeAll,
    NotTransferred,
    Sync,
    Find,
    Bookmarks,
    AddBookmark,
}

struct FindState {
    pattern: String,
    recursive: bool,
    results: Option<Vec<(String, bool, u64)>>,
    cut: bool,
    busy: bool,
    focus: bool,
}

/// Which way a sync goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SyncDir {
    ToServer,
    ToLocal,
    Both,
}

struct SyncState {
    diffs: Option<Vec<Diff>>,
    dir: SyncDir,
    /// Files only on the target side are deleted.
    delete: bool,
    busy: bool,
    counted: u64,
    /// Show the files that are the same too.
    show_same: bool,
}

/// The steps that make the two sides alike, for a direction.
fn sync_plan(diffs: &[Diff], dir: SyncDir, delete: bool) -> Vec<SyncOp> {
    let mut ops = Vec::new();
    for d in diffs {
        let op = |kind, size| SyncOp {
            rel: d.rel.clone(),
            kind,
            size,
        };
        match (d.local, d.remote, dir) {
            (Some(l), None, SyncDir::ToServer | SyncDir::Both) => {
                ops.push(op(SyncKind::Upload, l.0));
            }
            (Some(_), None, SyncDir::ToLocal) if delete => {
                ops.push(op(SyncKind::DeleteLocal, 0));
            }
            (None, Some(r), SyncDir::ToLocal | SyncDir::Both) => {
                ops.push(op(SyncKind::Download, r.0));
            }
            (None, Some(_), SyncDir::ToServer) if delete => {
                ops.push(op(SyncKind::DeleteRemote, 0));
            }
            (Some(l), Some(r), _) if l.0 != r.0 => match dir {
                SyncDir::ToServer => ops.push(op(SyncKind::Upload, l.0)),
                SyncDir::ToLocal => ops.push(op(SyncKind::Download, r.0)),
                SyncDir::Both if l.1 > r.1 => ops.push(op(SyncKind::Upload, l.0)),
                SyncDir::Both if r.1 > l.1 => ops.push(op(SyncKind::Download, r.0)),
                SyncDir::Both => {}
            },
            _ => {}
        }
    }
    ops
}

/// Opens a file with the program the system has for its type.
pub(crate) fn open_default(path: &std::path::Path) -> Result<(), String> {
    let mut command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command = std::process::Command::new("rundll32");
        command
            .arg("url.dll,FileProtocolHandler")
            .arg(path)
            .creation_flags(0x0800_0000);
    }
    #[cfg(target_os = "macos")]
    {
        command = std::process::Command::new("open");
        command.arg(path);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        command = std::process::Command::new("xdg-open");
        command.arg(path);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open {}: {e}", path.display()))
}

/// The most that is sent back in one go.
const EXTERNAL_LIMIT: u64 = 100 * 1024 * 1024;

pub struct SftpView {
    connection: Option<Connection>,
    local_dir: PathBuf,
    local: Pane,
    remote_dir: String,
    remote: Pane,
    active: Side,
    hidden: bool,
    /// Requests that have not been answered yet.
    pending: usize,
    progress: Option<(String, u64, u64)>,
    rate: Rate,
    /// The program for editing files, from the options, and its file types.
    external: String,
    external_types: Vec<String>,
    /// The files are served by a root process (through sudo).
    sudo: bool,
    /// The session never offers sudo by itself (it stays in the Remote menu).
    never_ask_sudo: bool,
    /// The last request, to send again after sudo.
    last_request: Option<Request>,
    /// `user@host:port`, for the audit log.
    audit_host: String,
    /// An event for the application, from a prompt.
    event: Option<ViewEvent>,
    edit_wait: Option<EditWait>,
    watches: Vec<Watch>,
    watch_checked: std::time::Instant,
    /// Where the files of the other programs are (made when needed).
    edit_root: Option<PathBuf>,
    edit_count: u32,
    /// The upload or download going on (or the last one, until it is put away).
    transfer: Option<Transfer>,
    /// Files of this server that were cut off, to resume.
    saved: Vec<Saved>,
    /// Where the files that were cut off are kept (of all servers).
    resume_file: Option<PathBuf>,
    /// The next "already there" answer resumes cut-off copies by itself.
    resume_first: bool,
    /// Transfers wait for this time of day (from the SFTP menu), when set.
    pub start_at: Option<(u32, u32)>,
    /// Transfers that wait for their time, with the moment they start.
    scheduled: Vec<(chrono::DateTime<chrono::Local>, Request)>,
    releasing: bool,
    /// The Find window.
    find: Option<FindState>,
    /// Favorite folders on the server (the app keeps them in the settings).
    pub bookmarks: Vec<String>,
    pub bookmarks_changed: bool,
    show_bookmarks: bool,
    /// From the SFTP menu: identical files are skipped without asking.
    pub skip_identical: bool,
    /// The Transfers & Queue panel is shown (kept in the settings).
    pub queue_panel: bool,
    /// The tab of that panel: queued, in progress, completed, failed.
    queue_tab: u8,
    /// Files of earlier transfers, for the Completed and Failed tabs.
    archive: Vec<(bool, Row)>,
    /// Copies that wait for the running one to end.
    waiting: Vec<Request>,
    /// Folders of the server visited before and after this one (← →).
    nav: [NavHist; 2],
    /// The Type and Owner/Group columns (kept in the settings).
    pub col_type: bool,
    pub col_owner: bool,
    /// The Transfers panel shows the graph and the limits.
    details: bool,
    /// The path of the server is being typed (not shown as links).
    path_editing: bool,
    /// The last speed limit that was on, for the switch of the panel (KB/s).
    last_limit_kbps: u32,
    /// The "start transfers at" time as typed (`HH:MM`, empty = at once).
    pub start_text: String,
    /// The answer to a file that is there already, from the options.
    pub exists_rule: String,
    pub confirm_delete: bool,
    /// What a double-click on a file of the server does: `edit`, `view` or `download`.
    pub double_click: String,
    /// The cipher choice of the session (see `ssh::CIPHERS`).
    pub cipher: String,
    /// Folder for files opened from the server (empty: the temporary folder).
    pub temp_dir: String,
    hidden_default_set: bool,
    /// The Compare / Sync window.
    sync: Option<SyncState>,
    /// Requests that follow the sync that runs now (the other direction).
    sync_queue: Vec<Request>,
    /// Text for the clipboard at the next frame.
    to_copy: Option<String>,
    /// Rows ticked in the "Not transferred" list.
    saved_pick: std::collections::HashSet<usize>,
    /// The name of the server as shown: the session's name or its host.
    server: String,
    /// The small log is shown.
    show_history: bool,
    /// The window with the history of every file.
    show_log: bool,
    log_filter: u8,
    /// The log window: text to search, every server, one line per transfer.
    log_search: String,
    log_all: bool,
    log_grouped: bool,
    /// Files that ended, not written to disk yet.
    log_pending: Vec<crate::files::queue::Entry>,
    /// What is on disk, read when the window opens.
    log_view: Vec<crate::files::queue::Entry>,
    file_started: Option<std::time::Instant>,
    /// What happened, newest last, for the small log.
    history: Vec<String>,
    message: String,
    failed: bool,
    prompt: Option<Prompt>,
    editor: Option<Editor>,
    /// A file has been requested: (path, to edit).
    reading: Option<(String, bool)>,
}

/// The time of day, "14:05:09".
fn chrono_now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// Blue for this computer, amber for the server.
fn side_color(side: Side) -> egui::Color32 {
    match side {
        Side::Local => crate::menu::accent(),
        Side::Remote => egui::Color32::from_rgb(0xe0, 0x9a, 0x2c),
    }
}

/// A disk of this computer.
struct Drive {
    root: String,
    name: String,
    free: u64,
    total: u64,
}

fn drives() -> Vec<Drive> {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut found: Vec<Drive> = disks
        .iter()
        .filter_map(|d| {
            let root = d.mount_point().to_string_lossy().to_string();
            let fs = d.file_system().to_string_lossy().to_lowercase();
            let hidden = [
                "tmpfs", "overlay", "proc", "sysfs", "devtmpfs", "squashfs", "cgroup",
            ]
            .iter()
            .any(|f| fs.contains(f))
                || ["/proc", "/sys", "/dev", "/run", "/snap", "/boot"]
                    .iter()
                    .any(|p| root.starts_with(p));
            (d.total_space() > 0 && !hidden).then(|| Drive {
                // Only Windows names its disks (`D: Data`); elsewhere the name is a device.
                name: if cfg!(windows) {
                    d.name().to_string_lossy().to_string()
                } else {
                    String::new()
                },
                root,
                free: d.available_space(),
                total: d.total_space(),
            })
        })
        .collect();
    found.sort_by(|a, b| a.root.cmp(&b.root));
    found.dedup_by(|a, b| a.root == b.root);
    found
}

/// The disk the path is on, as a button; its menu lists the disks with
/// their free room, then a few usual folders.
fn drive_picker(ui: &mut egui::Ui, path: &str, out: &mut Vec<(Side, Command)>) {
    let disks = drives();
    let here = disks
        .iter()
        .filter(|d| std::path::Path::new(path).starts_with(&d.root))
        .max_by_key(|d| d.root.len());
    let label = match here {
        #[cfg(windows)]
        Some(d) => format!("{} {}", d.root.trim_end_matches('\\'), d.name),
        #[cfg(not(windows))]
        Some(d) => d.root.clone(),
        None => crate::lang::tr("Disks"),
    };
    let label = crate::menu::ellipsize(
        ui,
        &label,
        &egui::TextStyle::Button.resolve(ui.style()),
        120.0,
    );
    ui.menu_button(format!("{label} ▼"), |ui| {
        crate::menu::section(ui, "This computer");
        for d in &disks {
            let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
            let text = if d.name.is_empty() {
                d.root.clone()
            } else {
                format!("{} {}", d.root.trim_end_matches('\\'), d.name)
            };
            let response =
                crate::menu::Item::new("", format!("{text}   {} free", size_text(d.free)))
                    .dot(crate::menu::accent())
                    .show(ui);
            let bar = egui::Rect::from_min_size(
                response.rect.left_bottom() + egui::vec2(26.0, -4.0),
                egui::vec2((response.rect.width() - 36.0).max(10.0), 3.0),
            );
            ui.painter()
                .rect_filled(bar, 2.0, ui.visuals().widgets.inactive.bg_fill);
            let color = if used > 0.9 {
                egui::Color32::from_rgb(0xe5, 0x48, 0x4d)
            } else {
                egui::Color32::from_rgb(0x2f, 0xb8, 0x7a)
            };
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    bar.min,
                    egui::vec2(bar.width() * used.clamp(0.0, 1.0), 3.0),
                ),
                2.0,
                color,
            );
            if response.clicked() {
                out.push((Side::Local, Command::Go(d.root.clone())));
                ui.close();
            }
        }
        if let Some(dirs) = directories::UserDirs::new() {
            crate::menu::separator(ui);
            crate::menu::section(ui, "Quick");
            let folders = [
                ("Home Folder", Some(dirs.home_dir().to_path_buf())),
                ("Desktop", dirs.desktop_dir().map(|p| p.to_path_buf())),
                ("Downloads", dirs.download_dir().map(|p| p.to_path_buf())),
                ("Documents", dirs.document_dir().map(|p| p.to_path_buf())),
            ];
            for (name, dir) in folders {
                let Some(dir) = dir else { continue };
                if crate::menu::Item::new("Open", crate::lang::tr(name))
                    .show(ui)
                    .clicked()
                {
                    out.push((Side::Local, Command::Go(dir.to_string_lossy().to_string())));
                    ui.close();
                }
            }
        }
    });
}

pub fn size_text(size: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// "1:05" or "1:02:03".
fn duration_text(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Speed and time left of a transfer, measured from the progress reports.
struct Rate {
    started: std::time::Instant,
    name: String,
    last_done: u64,
    /// Bytes of the files that are finished.
    moved: u64,
    window_start: std::time::Instant,
    window_bytes: u64,
    /// Bytes per second, smoothed.
    speed: f64,
}

impl Default for Rate {
    fn default() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            name: String::new(),
            last_done: 0,
            moved: 0,
            window_start: now,
            window_bytes: 0,
            speed: 0.0,
        }
    }
}

impl Rate {
    fn report(&mut self, name: &str, done: u64) {
        let delta = if name == self.name {
            done.saturating_sub(self.last_done)
        } else {
            self.moved += self.last_done;
            done
        };
        name.clone_into(&mut self.name);
        self.last_done = done;
        self.window_bytes += delta;
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            let now = self.window_bytes as f64 / elapsed;
            self.speed = if self.speed == 0.0 {
                now
            } else {
                self.speed * 0.6 + now * 0.4
            };
            self.window_start = std::time::Instant::now();
            self.window_bytes = 0;
        }
    }

    /// "12.3 MB/s, 1:05 left" for a file with `left` bytes to go.
    fn text(&self, left: u64) -> String {
        if self.speed < 1.0 {
            return String::new();
        }
        format!(
            "{}/s, {} left",
            size_text(self.speed as u64),
            duration_text((left as f64 / self.speed).ceil() as u64)
        )
    }

    fn total(&self) -> u64 {
        self.moved + self.last_done
    }
}

fn date_text(seconds: i64) -> String {
    if seconds == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The kind of an entry as shown in the Type column.
fn type_text(name: &str, is_dir: bool) -> String {
    if is_dir {
        return crate::lang::tr("Folder");
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 6 => {
            ext.to_uppercase()
        }
        _ => crate::lang::tr("File"),
    }
}

fn rights_text(mode: u32) -> String {
    (0..9)
        .map(|i| {
            if mode & (0o400 >> i) != 0 {
                ['r', 'w', 'x'][i % 3]
            } else {
                '-'
            }
        })
        .collect()
}

/// A name typed by the user, which must stay inside the folder.
fn plain_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !(cfg!(windows) && name.contains('\\'))
}

/// The server refused for lack of rights.
fn denied(message: &str) -> bool {
    message.contains("SFTP status 3") || message.to_lowercase().contains("permission denied")
}

/// The size of the files in a local folder, when it is quick to find.
fn home() -> PathBuf {
    directories::UserDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| ".".into())
}

/// The path as links: `/ root › upload › incoming`. Gives the folder that was
/// clicked, and whether the path should be typed (double-click).
fn breadcrumb(ui: &mut egui::Ui, path: &str, width: f32) -> (Option<String>, bool) {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    // Keep the last parts that fit; the rest is "…".
    let mut fit = 0;
    let mut used = 24.0;
    for part in parts.iter().rev() {
        let w = 14.0 + 7.5 * part.chars().count() as f32;
        if used + w > width && fit > 0 {
            break;
        }
        used += w;
        fit += 1;
    }
    let first = parts.len() - fit;
    let mut goto = None;
    let mut edit = false;
    let rect = ui
        .allocate_ui_with_layout(
            egui::vec2(width, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.x = 5.0;
                let accent = crate::menu::accent();
                let link = |ui: &mut egui::Ui, text: &str, last: bool| -> bool {
                    let mut t = egui::RichText::new(text);
                    t = if last { t.strong() } else { t.color(accent) };
                    ui.add(egui::Label::new(t).sense(if last {
                        Sense::hover()
                    } else {
                        Sense::click()
                    }))
                    .on_hover_cursor(if last {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::PointingHand
                    })
                    .clicked()
                };
                let chevron = |ui: &mut egui::Ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(6.0, 10.0), Sense::hover());
                    let c = r.center();
                    let s = egui::Stroke::new(1.3, ui.visuals().weak_text_color());
                    ui.painter().line_segment([c + egui::vec2(-1.5, -3.5), c + egui::vec2(1.5, 0.0)], s);
                    ui.painter().line_segment([c + egui::vec2(1.5, 0.0), c + egui::vec2(-1.5, 3.5)], s);
                };
                if link(ui, "/", parts.is_empty()) {
                    goto = Some("/".to_string());
                }
                if first > 0 {
                    chevron(ui);
                    ui.weak("…");
                }
                let mut target = String::new();
                for (i, part) in parts.iter().enumerate() {
                    target.push('/');
                    target.push_str(part);
                    if i < first {
                        continue;
                    }
                    chevron(ui);
                    if link(ui, part, i + 1 == parts.len()) {
                        goto = Some(target.clone());
                    }
                }
            },
        )
        .response
        .rect;
    let area = ui.interact(rect, ui.next_auto_id().with("breadcrumb"), Sense::click());
    if area.double_clicked() {
        edit = true;
    }
    area.on_hover_text(crate::lang::tr("Double-click to type a path"));
    (goto, edit)
}

/// A search field: a magnifier, the text and a clear button that is always
/// there (so the widgets keep their ids while typing).
fn search_box(ui: &mut egui::Ui, text: &mut String, hint: &str, id: egui::Id, width: f32) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(stroke)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(width - 18.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 16.0), Sense::hover());
                let color = ui.visuals().weak_text_color();
                let c = rect.center() + egui::vec2(-1.5, -1.5);
                ui.painter().circle_stroke(c, 4.5, egui::Stroke::new(1.5, color));
                ui.painter().line_segment(
                    [c + egui::vec2(3.2, 3.2), c + egui::vec2(6.5, 6.5)],
                    egui::Stroke::new(1.5, color),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .hint_text(hint)
                        .frame(egui::Frame::NONE)
                        .desired_width((ui.available_width() - 20.0).max(20.0)),
                );
                let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                if !text.is_empty() {
                    let color = if response.hovered() {
                        ui.visuals().strong_text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let c = rect.center();
                    let s = egui::Stroke::new(1.5, color);
                    ui.painter().line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], s);
                    ui.painter().line_segment([c + egui::vec2(-3.5, 3.5), c + egui::vec2(3.5, -3.5)], s);
                    if response.clicked() {
                        text.clear();
                        edit.request_focus();
                    }
                }
            });
        });
}

fn item(ui: &mut egui::Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    // The icon of the entry has the name of the entry, but for these.
    let key = match text {
        "Use sudo…" | "Stop using sudo" => "Use sudo",
        "Open with…" => "Open with",
        "Change Owner / Permissions…" => "Properties",
        "Sort by Name" | "Sort by Size" | "Sort by Date" => "Sort",
        other => other,
    };
    crate::iconset::button_keys(ui, key, text, shortcut, enabled).clicked()
}

impl Drop for SftpView {
    fn drop(&mut self) {
        self.clean_edits();
    }
}

impl SftpView {
    pub fn open(session: &Session, offer: Option<Offer>, ctx: &egui::Context) -> Self {
        let local_dir = directories::UserDirs::new()
            .and_then(|d| d.download_dir().map(|p| p.to_path_buf()))
            .filter(|p| p.is_dir())
            .unwrap_or_else(home);
        let mut view = Self {
            connection: None,
            local_dir: local_dir.clone(),
            local: Pane::default(),
            remote_dir: String::new(),
            remote: Pane::default(),
            active: Side::Local,
            hidden: true,
            pending: 0,
            progress: None,
            rate: Rate::default(),
            external: String::new(),
            external_types: Vec::new(),
            sudo: false,
            never_ask_sudo: session.sftp_mode == "plain" || session.is_ftp(),
            last_request: None,
            audit_host: format!("{}@{}:{}", session.user, session.host, session.port),
            event: None,
            edit_wait: None,
            watches: Vec::new(),
            watch_checked: std::time::Instant::now(),
            edit_root: None,
            edit_count: 0,
            transfer: None,
            saved: Vec::new(),
            resume_file: None,
            resume_first: false,
            start_at: None,
            scheduled: Vec::new(),
            releasing: false,
            find: None,
            bookmarks: Vec::new(),
            bookmarks_changed: false,
            show_bookmarks: false,
            skip_identical: false,
            queue_panel: true,
            queue_tab: 0,
            archive: Vec::new(),
            waiting: Vec::new(),
            nav: Default::default(),
            col_type: false,
            col_owner: false,
            details: false,
            path_editing: false,
            last_limit_kbps: 5 * 1024,
            start_text: String::new(),
            exists_rule: String::new(),
            confirm_delete: true,
            double_click: String::new(),
            cipher: String::new(),
            temp_dir: String::new(),
            hidden_default_set: false,
            sync: None,
            sync_queue: Vec::new(),
            to_copy: None,
            saved_pick: std::collections::HashSet::new(),
            server: if session.name.is_empty() {
                session.host.clone()
            } else {
                session.name.clone()
            },
            show_history: false,
            show_log: false,
            log_filter: 0,
            log_search: String::new(),
            log_all: false,
            log_grouped: false,
            log_pending: Vec::new(),
            log_view: Vec::new(),
            file_started: None,
            history: Vec::new(),
            message: "Connecting…".into(),
            failed: false,
            prompt: None,
            editor: None,
            reading: None,
        };
        view.read_local(local_dir);
        if session.sftp_mode == "sudo" {
            view.prompt = Some(Prompt::Sudo {
                password: Zeroizing::default(),
                retry: None,
            });
        }
        match Connection::open(session, offer, ctx.clone(), None, Vec::new()) {
            Ok(connection) => {
                view.connection = Some(connection);
                view.pending = 1;
            }
            Err(e) => view.fail(format!("{e:#}")),
        }
        view
    }

    pub fn is_alive(&self) -> bool {
        self.connection.is_some()
    }

    pub fn is_connected(&self) -> bool {
        !self.remote_dir.is_empty()
    }

    pub fn phase(&self) -> crate::app::Phase {
        use crate::app::Phase;
        if self.connection.is_none() {
            if self.failed {
                Phase::Aborted
            } else {
                Phase::Disconnected
            }
        } else if self.is_connected() {
            Phase::Connected
        } else {
            Phase::Connecting
        }
    }

    pub fn is_transferring(&self) -> bool {
        self.connection.is_some()
            && (self.progress.is_some() || self.transfer.as_ref().is_some_and(Transfer::is_running))
    }

    /// How far the upload or download going on has come (0 to 1).
    pub fn progress(&self) -> Option<f32> {
        self.transfer
            .as_ref()
            .filter(|t| t.is_running())
            .map(Transfer::fraction)
    }

    /// For the status bar of the window: up or down, how far, the speed and
    /// the time left.
    pub fn transfer_status(&self) -> Option<(bool, f32, String)> {
        let t = self.transfer.as_ref().filter(|t| t.is_running())?;
        let mut text = format!("{:.0}%", t.fraction() * 100.0);
        if t.paused {
            text += &format!(" · {}", crate::lang::tr("Paused"));
        } else if t.speed >= 1.0 {
            text += &format!(" · {}/s", size_text(t.speed as u64));
            if let Some(eta) = t.eta() {
                text += &format!(" · {} {}", duration_text(eta), crate::lang::tr("left"));
            }
        }
        Some((t.upload, t.fraction(), text))
    }

    /// Where the files that were cut off are kept; read once.
    pub fn set_resume_file(&mut self, path: PathBuf) {
        if self.resume_file.as_ref() != Some(&path) {
            self.saved = Store::load(&path).of(&self.audit_host);
            self.resume_file = Some(path);
        }
    }

    /// Changes the list of files to resume, on disk too.
    fn change_saved(&mut self, change: impl FnOnce(&mut Store)) {
        let Some(path) = &self.resume_file else {
            return;
        };
        let mut store = Store::load(path);
        change(&mut store);
        store.save(path);
        self.saved = store.of(&self.audit_host);
    }

    fn save_row(&mut self, upload: bool, row: &Row) {
        let saved = Saved {
            host: self.audit_host.clone(),
            upload,
            local: row.local.clone(),
            remote: row.remote.clone(),
            folder: row.folder,
            size: row.size.unwrap_or(0),
            done: row.done,
            when: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            reason: row.error.clone(),
        };
        self.change_saved(|store| store.add(saved));
    }

    /// The request that moves these files again (all must go the same way and
    /// to the same folder; the others are left for later).
    fn again(items: &[(bool, PathBuf, String)]) -> Option<Request> {
        let (upload, local, remote) = items.first()?;
        if *upload {
            let to = sftp::parent(remote);
            let files = items
                .iter()
                .filter(|(u, _, r)| *u && sftp::parent(r) == to)
                .map(|(_, l, _)| l.clone())
                .collect();
            Some(Request::Upload {
                files,
                to,
                rules: Rules::resume(),
            })
        } else {
            let to = local.parent()?.to_path_buf();
            let items = items
                .iter()
                .filter(|(u, l, _)| !*u && l.parent() == Some(to.as_path()))
                .filter_map(|(_, l, r)| {
                    Some((r.clone(), l.file_name()?.to_string_lossy().into_owned()))
                })
                .collect();
            Some(Request::Download {
                items,
                to,
                rules: Rules::resume(),
            })
        }
    }

    /// The lines of the Transfers panel for a request.
    fn rows_of(&self, request: &Request) -> Option<(bool, Vec<Row>)> {
        match request {
            Request::Upload { files, to, .. } => {
                let rows = files
                    .iter()
                    .filter_map(|file| {
                        let name = file.file_name()?.to_string_lossy().into_owned();
                        let folder = file.is_dir();
                        // A folder is measured by the worker, after it counted.
                        let size = if folder {
                            None
                        } else {
                            std::fs::metadata(file).ok().map(|m| m.len())
                        };
                        Some(Row::new(
                            &name,
                            file.clone(),
                            sftp::join(to, &name),
                            folder,
                            size,
                        ))
                    })
                    .collect();
                Some((true, rows))
            }
            Request::Download { items, to, .. } => {
                let rows = items
                    .iter()
                    .map(|(remote, name)| {
                        let shown = (sftp::parent(remote) == self.remote_dir)
                            .then(|| self.remote.items.iter().find(|i| &i.name == name))
                            .flatten();
                        let saved = self.saved.iter().find(|s| &s.remote == remote);
                        let folder = shown.map_or(saved.is_some_and(|s| s.folder), |i| i.is_dir);
                        let size = match (shown, saved) {
                            (Some(i), _) if !i.is_dir => Some(i.size),
                            (None, Some(s)) if !s.folder => Some(s.size),
                            _ => None,
                        };
                        Row::new(name, to.join(name), remote.clone(), folder, size)
                    })
                    .collect();
                Some((false, rows))
            }
            Request::Sync { local, remote, ops } => {
                let moving: Vec<&SyncOp> = ops
                    .iter()
                    .filter(|o| matches!(o.kind, SyncKind::Upload | SyncKind::Download))
                    .collect();
                let upload = moving.first().is_none_or(|o| o.kind == SyncKind::Upload);
                let rows = moving
                    .iter()
                    .map(|o| {
                        Row::new(
                            &o.rel,
                            local.join(&o.rel),
                            sftp::join(remote, &o.rel),
                            false,
                            Some(o.size),
                        )
                    })
                    .collect();
                Some((upload, rows))
            }
            _ => None,
        }
    }

    /// The upload or download is over; `cut`: cancelled or lost, so what is
    /// left is kept to resume.
    fn end_transfer(&mut self, cut: bool) {
        let Some(t) = &mut self.transfer else {
            return;
        };
        if !t.is_running() {
            return;
        }
        let upload = t.upload;
        let left = t.finish(cut);
        let rows: Vec<(bool, Row)> = t
            .rows
            .iter()
            .filter(|r| !r.child)
            .map(|r| (upload, r.clone()))
            .collect();
        self.archive.extend(rows);
        if self.archive.len() > 300 {
            let extra = self.archive.len() - 300;
            self.archive.drain(..extra);
        }
        for row in left {
            self.save_row(upload, &row);
        }
        self.flush_log();
    }

    fn log_path(&self) -> Option<PathBuf> {
        self.resume_file
            .as_ref()
            .map(|p| p.with_file_name("transfer-history.json"))
    }

    /// Writes the files that ended to the history on disk.
    fn flush_log(&mut self) {
        if self.show_log {
            self.log_view.extend(self.log_pending.iter().cloned());
        }
        if let Some(path) = self.log_path() {
            crate::files::queue::Log::append(&path, &mut self.log_pending);
        }
    }

    fn toggle_log(&mut self) {
        self.show_log = !self.show_log;
        if self.show_log {
            self.flush_log();
            self.log_view = self
                .log_path()
                .map(|p| crate::files::queue::Log::load(&p).entries)
                .unwrap_or_default();
        }
    }

    /// The transfer log: every file moved, what went, what was left alone,
    /// what did not get through and why. Search, filter, one line per
    /// transfer, CSV export. It stays on disk after closing.
    fn show_log_window(&mut self, ctx: &egui::Context) {
        if !self.show_log {
            return;
        }
        let mut open = true;
        let mut clear = false;
        let mut export = false;
        let mut filter = self.log_filter;
        let (mut all, mut grouped) = (self.log_all, self.log_grouped);
        let mut search = std::mem::take(&mut self.log_search);
        let host = self.audit_host.clone();
        let needle = search.trim().to_lowercase();
        let rows: Vec<&crate::files::queue::Entry> = self
            .log_view
            .iter()
            .chain(self.log_pending.iter())
            .filter(|e| all || e.host == host)
            .filter(|e| match filter {
                1 => e.state == "done",
                2 => matches!(e.state.as_str(), "kept" | "skipped"),
                3 => matches!(e.state.as_str(), "failed" | "interrupted"),
                _ => true,
            })
            .filter(|e| {
                needle.is_empty()
                    || e.name().to_lowercase().contains(&needle)
                    || e.host.to_lowercase().contains(&needle)
                    || e.reason.to_lowercase().contains(&needle)
                    || e.top.to_lowercase().contains(&needle)
            })
            .collect();
        let groups = if grouped {
            crate::files::queue::group_entries(&rows)
        } else {
            Vec::new()
        };
        egui::Window::new(crate::lang::tr("Transfer log"))
            .open(&mut open)
            .default_size([860.0, 460.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    search_box(
                        ui,
                        &mut search,
                        &crate::lang::tr("Search the log…"),
                        egui::Id::unique("sftp log search"),
                        220.0,
                    );
                    for (i, name) in ["All", "Moved", "Left alone", "Not moved"]
                        .iter()
                        .enumerate()
                    {
                        if ui
                            .selectable_label(filter == i as u8, crate::lang::tr(name))
                            .clicked()
                        {
                            filter = i as u8;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(!grouped, crate::lang::tr("Files"))
                        .clicked()
                    {
                        grouped = false;
                    }
                    if ui
                        .selectable_label(grouped, crate::lang::tr("Transfers"))
                        .clicked()
                    {
                        grouped = true;
                    }
                    ui.separator();
                    if ui
                        .selectable_label(!all, crate::lang::tr("This server"))
                        .clicked()
                    {
                        all = false;
                    }
                    if ui
                        .selectable_label(all, crate::lang::tr("All servers"))
                        .clicked()
                    {
                        all = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::lang::tr("Clear")).clicked() {
                            clear = true;
                        }
                        if ui
                            .add_enabled(!rows.is_empty(), egui::Button::new(crate::lang::tr("Export CSV…")))
                            .clicked()
                        {
                            export = true;
                        }
                        ui.weak(format!(
                            "{} {}",
                            if grouped { groups.len() } else { rows.len() },
                            crate::lang::tr(if grouped { "transfers" } else { "files" })
                        ));
                    });
                });
                ui.separator();
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if grouped {
                            egui::Grid::new("transfer log groups")
                                .num_columns(7)
                                .striped(true)
                                .spacing([14.0, 4.0])
                                .show(ui, |ui| {
                                    for h in ["Time", "Server", "", "Item", "Files", "Size", "Result"] {
                                        ui.label(egui::RichText::new(crate::lang::tr(h)).strong().weak());
                                    }
                                    ui.end_row();
                                    for g in groups.iter().rev() {
                                        let color = match g.result() {
                                            "OK" => GREEN,
                                            "Cut off" => ORANGE,
                                            _ => RED,
                                        };
                                        ui.weak(&g.when);
                                        ui.weak(&g.host);
                                        ui.label(if g.upload { "▲" } else { "▼" });
                                        ui.label(&g.name);
                                        ui.label(if g.folder {
                                            g.files.to_string()
                                        } else {
                                            String::new()
                                        });
                                        ui.label(size_text(g.size));
                                        let mut text = crate::lang::tr(g.result());
                                        if g.failed > 0 {
                                            text += &format!(" ({})", g.failed);
                                        }
                                        ui.colored_label(color, text);
                                        ui.end_row();
                                    }
                                });
                            return;
                        }
                        egui::Grid::new("transfer history grid")
                            .num_columns(7)
                            .striped(true)
                            .spacing([14.0, 4.0])
                            .show(ui, |ui| {
                                for h in ["Time", "Server", "", "File", "Size", "Result", "Took"] {
                                    ui.label(
                                        egui::RichText::new(crate::lang::tr(h)).strong().weak(),
                                    );
                                }
                                ui.end_row();
                                for e in rows.iter().rev() {
                                    let (text, color) = match e.state.as_str() {
                                        "done" => ("Moved", GREEN),
                                        "kept" => ("Left alone", ORANGE),
                                        "skipped" => ("Skipped", ORANGE),
                                        "interrupted" => ("Cut off", ORANGE),
                                        _ => ("Not moved", RED),
                                    };
                                    ui.weak(&e.when);
                                    ui.weak(&e.host);
                                    ui.label(if e.upload { "▲" } else { "▼" });
                                    ui.label(e.name()).on_hover_text(format!(
                                        "{}\n{}",
                                        e.local.display(),
                                        e.remote
                                    ));
                                    ui.label(if e.state == "done" || e.state == "kept" {
                                        size_text(e.size)
                                    } else {
                                        format!("{} / {}", size_text(e.done), size_text(e.size))
                                    });
                                    ui.vertical(|ui| {
                                        ui.colored_label(color, crate::lang::tr(text));
                                        if !e.reason.is_empty() {
                                            ui.weak(&e.reason);
                                        }
                                    });
                                    ui.weak(duration_text(e.secs as u64));
                                    ui.end_row();
                                }
                            });
                    });
            });
        if export {
            let csv = crate::files::queue::to_csv(&rows);
            if let Some(file) = rfd::FileDialog::new()
                .set_title("Save the transfer log")
                .set_file_name("transfer-log.csv")
                .save_file()
                && let Err(e) = std::fs::write(&file, csv)
            {
                self.fail(format!("cannot save the log: {e}"));
            }
        }
        self.log_filter = filter;
        self.log_search = search;
        self.log_all = all;
        self.log_grouped = grouped;
        if clear {
            let everything = self.log_all;
            self.log_pending.clear();
            let host = self.audit_host.clone();
            if everything {
                self.log_view.clear();
            } else {
                self.log_view.retain(|e| e.host != host);
            }
            if let Some(path) = self.log_path() {
                if everything {
                    crate::files::queue::Log::clear_all(&path);
                } else {
                    crate::files::queue::Log::clear(&path, &host);
                }
            }
        }
        if !open {
            self.show_log = false;
        }
    }

    pub fn disconnect(&mut self) {
        self.sudo = false;
        self.watches.clear();
        self.edit_wait = None;
        self.clean_edits();
        self.end_transfer(true);
        self.waiting.clear();
        self.connection = None;
        self.pending = 0;
        self.progress = None;
        self.prompt = None;
        self.message = "Disconnected".into();
    }

    /// Sets the program for editing from the options.
    pub fn set_external(&mut self, program: &str, types: &str) {
        if self.external != program {
            self.external = program.to_string();
        }
        let types: Vec<String> = types
            .split([',', ' ', ';'])
            .map(|t| t.trim().trim_start_matches('.').to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if self.external_types != types {
            self.external_types = types;
        }
    }

    fn uses_external(&self, name: &str) -> bool {
        if self.external.trim().is_empty() {
            return false;
        }
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        self.external_types.is_empty() || self.external_types.contains(&ext)
    }

    fn clean_edits(&mut self) {
        if let Some(root) = self.edit_root.take() {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Opens the chosen files in another program. Files of the server are
    /// downloaded to a private folder first and sent back when they change.
    fn open_external(&mut self, side: Side, program: String) {
        let names: Vec<(String, bool)> = self
            .pane(side)
            .chosen()
            .map(|i| (i.name.clone(), i.is_dir))
            .collect();
        let files: Vec<String> = names
            .into_iter()
            .filter(|(_, dir)| !dir)
            .map(|(n, _)| n)
            .take(20)
            .collect();
        if files.is_empty() {
            self.message = "Choose a file, not a folder".into();
            return;
        }
        match side {
            Side::Local => {
                let paths: Vec<PathBuf> = files.iter().map(|n| self.local_dir.join(n)).collect();
                if let Err(e) = launch(&program, &paths) {
                    self.fail(e);
                }
            }
            Side::Remote => {
                if !self.ready() {
                    return;
                }
                let base = if self.temp_dir.trim().is_empty() {
                    std::env::temp_dir()
                } else {
                    PathBuf::from(self.temp_dir.trim())
                };
                let root = self.edit_root.get_or_insert_with(|| {
                    base.join(format!("xtemir-edit-{}", std::process::id()))
                });
                self.edit_count += 1;
                let dir = root.join(self.edit_count.to_string());
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    self.fail(format!("cannot make a temporary folder: {e}"));
                    return;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    for d in [root.as_path(), dir.as_path()] {
                        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
                    }
                }
                let items: Vec<(String, String)> = files
                    .iter()
                    .filter(|n| sftp::safe_local_name(n))
                    .map(|n| (sftp::join(&self.remote_dir, n), n.clone()))
                    .collect();
                let local: Vec<(String, PathBuf)> = items
                    .iter()
                    .map(|(remote, name)| (remote.clone(), dir.join(name)))
                    .collect();
                self.edit_wait = Some(EditWait {
                    program,
                    files: local,
                });
                self.message = "Downloading…".into();
                self.send(Request::Download {
                    items,
                    to: dir,
                    rules: Rules::overwrite(),
                });
            }
        }
    }

    /// The download for an editor has finished: start the program.
    fn start_external(&mut self, wait: EditWait) {
        let paths: Vec<PathBuf> = wait
            .files
            .iter()
            .map(|(_, local)| local.clone())
            .filter(|p| p.exists())
            .collect();
        if paths.is_empty() {
            self.fail("The files could not be downloaded".into());
            return;
        }
        match launch(&wait.program, &paths) {
            Ok(()) => {
                for (remote, local) in wait.files {
                    if let Some(stamp) = file_stamp(&local) {
                        let name = local
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        self.watches.push(Watch {
                            remote,
                            local,
                            name,
                            stamp,
                            changed: None,
                        });
                    }
                }
                self.message = "Opened. Saving the file in the program uploads it again.".into();
            }
            Err(e) => self.fail(e),
        }
    }

    /// Sends back the files that the other programs have saved.
    fn watch_files(&mut self) {
        if self.watches.is_empty()
            || self.watch_checked.elapsed() < std::time::Duration::from_millis(600)
        {
            return;
        }
        self.watch_checked = std::time::Instant::now();
        let ready = self.ready();
        let mut send = None;
        for (i, watch) in self.watches.iter_mut().enumerate() {
            let Some(stamp) = file_stamp(&watch.local) else {
                continue;
            };
            if stamp != watch.stamp {
                watch.stamp = stamp;
                watch.changed = Some(std::time::Instant::now());
            }
            if watch
                .changed
                .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(900))
                && ready
                && send.is_none()
            {
                send = Some(i);
            }
        }
        if let Some(i) = send {
            self.watches[i].changed = None;
            let (local, remote, name) = {
                let w = &self.watches[i];
                (w.local.clone(), w.remote.clone(), w.name.clone())
            };
            match std::fs::metadata(&local) {
                Ok(m) if m.len() > EXTERNAL_LIMIT => {
                    self.fail(format!("{name} is larger than 100 MB: not uploaded"));
                }
                _ => match std::fs::read(&local) {
                    Ok(data) => {
                        self.message = format!("Saving {name}…");
                        self.send(Request::Write(remote, data));
                    }
                    Err(e) => self.fail(format!("cannot read {name}: {e}")),
                },
            }
        }
    }

    /// Connects again: with the files served through `sudo` when a password is
    /// given, else as the plain user. Goes back to the folder and sends `retry`.
    pub fn restart(
        &mut self,
        session: &Session,
        offer: Option<Offer>,
        ctx: &egui::Context,
        sudo: Option<(&str, &str)>,
        retry: Option<Request>,
    ) {
        let mut first = Vec::new();
        if !self.remote_dir.is_empty() {
            first.push(Request::List(Some(self.remote_dir.clone())));
        }
        first.extend(retry);
        self.watches.clear();
        self.edit_wait = None;
        self.connection = None;
        self.prompt = None;
        self.progress = None;
        let count = first.len().max(1);
        match Connection::open(session, offer, ctx.clone(), sudo, first) {
            Ok(connection) => {
                self.connection = Some(connection);
                self.pending = count;
                self.sudo = sudo.is_some();
                self.failed = false;
                self.message = if self.sudo {
                    "Connecting with sudo…".into()
                } else {
                    "Connecting…".into()
                };
            }
            Err(e) => {
                self.sudo = false;
                self.fail(format!("{e:#}"));
            }
        }
    }

    fn note(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let now = chrono_now();
        self.history.push(format!("{now}  {text}"));
        if self.history.len() > 200 {
            self.history.remove(0);
        }
    }

    fn fail(&mut self, message: String) {
        self.note(&message);
        self.message = message;
        self.failed = true;
    }

    fn read_local(&mut self, dir: PathBuf) {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                self.fail(format!("{}: {e}", dir.display()));
                self.local.path.clone_from(&self.local.shown);
                return;
            }
        };
        let items = entries
            .filter_map(|e| e.ok())
            .map(|e| {
                let meta = std::fs::metadata(e.path()).ok();
                let modified = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                Item {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                    size: meta.map_or(0, |m| m.len()),
                    modified: modified.map_or(0, |d| d.as_secs() as i64),
                    mode: 0,
                    uid: 0,
                    gid: 0,
                }
            })
            .collect();
        self.local.set(dir.display().to_string(), items);
        self.nav[0].visit(&self.local_dir.display().to_string(), &dir.display().to_string());
        self.local_dir = dir;
    }

    fn send(&mut self, request: Request) {
        // With a start time set, a copy waits for it.
        if matches!(
            request,
            Request::Upload { .. } | Request::Download { .. } | Request::Sync { .. }
        ) && !self.releasing
            && let Some((hour, minute)) = self.start_at
        {
            let now = chrono::Local::now();
            let mut due = now
                .date_naive()
                .and_hms_opt(hour, minute, 0)
                .and_then(|t| t.and_local_timezone(chrono::Local).single())
                .unwrap_or(now);
            if due <= now {
                due += chrono::Duration::days(1);
            }
            self.message = format!("Starts at {hour:02}:{minute:02}");
            self.scheduled.push((due, request));
            return;
        }
        if self.connection.is_none() {
            return;
        }
        // One copy at a time: the others wait their turn.
        if matches!(request, Request::Upload { .. } | Request::Download { .. })
            && (self.pending > 0 || self.transfer.as_ref().is_some_and(Transfer::is_running))
        {
            self.waiting.push(request);
            return;
        }
        let Some(connection) = &self.connection else {
            return;
        };
        let (what, detail) = match &request {
            Request::Download { items, to, .. } => (
                "sftp download",
                format!(
                    "{} -> {}",
                    items
                        .iter()
                        .map(|(p, _)| p.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    to.display()
                ),
            ),
            Request::Upload { files, to, .. } => (
                "sftp upload",
                format!(
                    "{} -> {to}",
                    files
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
            Request::Mkdir(p) => ("sftp mkdir", p.clone()),
            Request::Rename(a, b) => ("sftp rename", format!("{a} -> {b}")),
            Request::Delete(p) => ("sftp delete", p.join(", ")),
            Request::SetAttrs { paths: p, mode, .. } => (
                "sftp chmod",
                format!("{:o} {}", mode.unwrap_or(0), p.join(", ")),
            ),
            Request::Write(p, data) => ("sftp write", format!("{p} ({} bytes)", data.len())),
            _ => ("", String::new()),
        };
        if !what.is_empty() {
            let sudo = if self.sudo { " [sudo]" } else { "" };
            crate::audit::log(what, &format!("{}{sudo}: {detail}", self.audit_host));
        }
        if let Some((upload, rows)) = self.rows_of(&request) {
            let here = format!(
                "{} {}",
                crate::lang::tr("This computer"),
                self.local_dir.display()
            );
            let there = format!("{} {}", self.server, self.remote_dir);
            let (from, to) = if upload { (here, there) } else { (there, here) };
            self.transfer = Some(Transfer::new(upload, from, to, self.server.clone(), rows));
        } else if matches!(request, Request::Delete(_)) {
            self.progress = Some(("Starting…".into(), 0, 0));
        }
        self.last_request = match &request {
            Request::Write(_, data) if data.len() > 4 * 1024 * 1024 => None,
            other => Some(other.clone()),
        };
        match connection.send(request) {
            Ok(()) => {
                self.pending += 1;
                self.failed = false;
            }
            Err(e) => self.fail(format!("{e:#}")),
        }
    }

    fn list(&mut self, path: String) {
        self.send(Request::List(Some(path)));
    }

    fn refresh(&mut self) {
        self.read_local(self.local_dir.clone());
        self.list(self.remote_dir.clone());
    }

    pub fn poll(&mut self) {
        self.poll_replies();
        // The next copy in the line goes when the server is free.
        if self.pending == 0
            && !self.waiting.is_empty()
            && self.connection.is_some()
            && !self.transfer.as_ref().is_some_and(Transfer::is_running)
        {
            let next = self.waiting.remove(0);
            self.send(next);
        }
    }

    fn poll_replies(&mut self) {
        self.watch_files();
        if self.progress.is_none() {
            self.rate = Rate::default();
        }
        loop {
            let Some(reply) = self
                .connection
                .as_ref()
                .and_then(|c| c.replies.try_recv().ok())
            else {
                return;
            };
            if !matches!(
                reply,
                Reply::Progress(..) | Reply::Counting(_) | Reply::Total(_) | Reply::Ask(..)
            ) {
                self.pending = self.pending.saturating_sub(1);
            }
            match reply {
                Reply::Listing(path, entries) => {
                    let items = entries
                        .iter()
                        .map(|e: &Entry| Item {
                            name: e.name.clone(),
                            is_dir: e.attributes.is_dir(),
                            size: e.attributes.size,
                            modified: e.attributes.modified.into(),
                            mode: e.attributes.permissions & 0o7777,
                            uid: e.attributes.uid,
                            gid: e.attributes.gid,
                        })
                        .collect();
                    self.remote.set(path.clone(), items);
                    if self.remote_dir.is_empty() {
                        self.message.clear();
                    }
                    self.nav[1].visit(&self.remote_dir, &path);
                    self.remote_dir = path;
                }
                Reply::Progress(name, done, total) => {
                    if let Some(t) = &mut self.transfer
                        && t.is_running()
                    {
                        t.progress(done);
                    } else {
                        self.rate.report(&name, done);
                        self.progress = Some((name, done, total));
                    }
                }
                Reply::File(event) => {
                    let Some(t) = &mut self.transfer else {
                        continue;
                    };
                    let upload = t.upload;
                    let error = match &event {
                        sftp::FileEvent::End(_, sftp::Outcome::Failed(e)) => e.clone(),
                        _ => String::new(),
                    };
                    let ended = match &event {
                        sftp::FileEvent::End(job, outcome) => Some((job.clone(), outcome.clone())),
                        sftp::FileEvent::Start(..) => {
                            self.file_started = Some(std::time::Instant::now());
                            None
                        }
                    };
                    if let Some((job, outcome)) = ended {
                        let took = self
                            .file_started
                            .take()
                            .map_or_else(Default::default, |s| s.elapsed());
                        let mut entry =
                            crate::files::queue::Entry::new(&self.audit_host, &job, &outcome, 0, took);
                        entry.batch.clone_from(&t.started_full);
                        if let Some((top, inside)) = t.top_of(&job) {
                            entry.top = top;
                            entry.folder = inside;
                        }
                        self.log_pending.push(entry);
                    }
                    if let Some((job, state, done)) = t.event(event) {
                        if let Some(last) = self.log_pending.last_mut()
                            && last.local == job.local
                            && last.remote == job.remote
                            && !matches!(last.state.as_str(), "done" | "kept")
                        {
                            last.done = done;
                        }
                        if self.log_pending.len() >= 25 {
                            self.flush_log();
                        }
                        if state == State::Done {
                            let host = self.audit_host.clone();
                            self.change_saved(|s| s.forget(&host, &job.local, &job.remote));
                        } else if state.resumable() || state == State::Failed {
                            let mut row =
                                Row::new("", job.local, job.remote, false, Some(job.size));
                            row.done = done;
                            row.error = error;
                            self.save_row(upload, &row);
                        }
                    }
                }
                Reply::Inspected(path, usage, users, groups) => {
                    if let Some(Prompt::Properties { info, .. }) = &mut self.prompt
                        && info.path == path
                    {
                        info.usage = Some(usage);
                        info.users = users;
                        info.groups = groups;
                    }
                }
                Reply::Content(path, data) => {
                    self.message.clear();
                    if let Some((wanted, edit)) = self.reading.take()
                        && wanted == path
                    {
                        self.show_text(Side::Remote, path, data, edit);
                    }
                }
                Reply::Ask(conflict, rules) => {
                    self.prompt = Some(Prompt::Exists {
                        conflict,
                        rules,
                        // Only an explicit tick makes an answer hold for the rest.
                        all: false,
                    });
                }
                Reply::Counting(n) => {
                    if let Some(t) = &mut self.transfer {
                        t.counting = Some(n);
                    } else if let Some(sync) = &mut self.sync {
                        sync.counted = n;
                    }
                }
                Reply::Found(found, cut) => {
                    if let Some(find) = &mut self.find {
                        find.results = Some(found);
                        find.cut = cut;
                        find.busy = false;
                    }
                }
                Reply::Compared(diffs) => {
                    if let Some(sync) = &mut self.sync {
                        sync.diffs = Some(diffs);
                        sync.busy = false;
                    }
                }
                Reply::Total(files) => {
                    if let Some(t) = &mut self.transfer {
                        t.set_total(files);
                    }
                }
                Reply::Finished(message) => {
                    if let Some(editor) = &mut self.editor
                        && editor.saving
                    {
                        editor.saving = false;
                        editor.saved.clone_from(&editor.text);
                        editor.error.clear();
                    }
                    let failed_rows: Vec<(bool, PathBuf, String)> = match &self.transfer {
                        Some(t) if t.is_running() => t
                            .rows
                            .iter()
                            .filter(|r| r.state == State::Failed && denied(&r.error))
                            .map(|r| (t.upload, r.local.clone(), r.remote.clone()))
                            .collect(),
                        _ => Vec::new(),
                    };
                    self.end_transfer(false);
                    // A file the server refused: offer sudo, as for one request.
                    if !failed_rows.is_empty()
                        && !self.sudo
                        && !self.never_ask_sudo
                        && self.prompt.is_none()
                    {
                        self.prompt = Some(Prompt::Sudo {
                            password: Zeroizing::default(),
                            retry: Self::again(&failed_rows),
                        });
                    }
                    if self.progress.is_some() && self.rate.total() > 0 {
                        let note = format!(
                            "{message} ({} in {})",
                            size_text(self.rate.total()),
                            duration_text(self.rate.started.elapsed().as_secs())
                        );
                        self.note(&note);
                    } else {
                        self.note(&message);
                    }
                    self.progress = None;
                    self.refresh();
                    if !self.sync_queue.is_empty() {
                        let next = self.sync_queue.remove(0);
                        self.send(next);
                    }
                    self.message = message;
                    if let Some(wait) = self.edit_wait.take() {
                        self.start_external(wait);
                    }
                }
                Reply::Failed(message) => {
                    self.sync_queue.clear();
                    if let Some(sync) = &mut self.sync {
                        sync.busy = false;
                    }
                    self.reading = None;
                    self.edit_wait = None;
                    // `refresh` below sends a request too: keep the refused one.
                    let refused = self.last_request.take();
                    if let Some(editor) = &mut self.editor
                        && editor.saving
                    {
                        editor.saving = false;
                        editor.error.clone_from(&message);
                    }
                    // Part of a transfer or deletion may have happened.
                    let moving = self.transfer.as_ref().is_some_and(Transfer::is_running);
                    self.end_transfer(true);
                    if self.progress.take().is_some() || moving {
                        self.refresh();
                    }
                    self.remote.path.clone_from(&self.remote_dir);
                    if denied(&message)
                        && !self.sudo
                        && !self.never_ask_sudo
                        && self.prompt.is_none()
                    {
                        self.prompt = Some(Prompt::Sudo {
                            password: Zeroizing::default(),
                            retry: refused,
                        });
                    }
                    self.fail(message);
                }
                Reply::Disconnected(message) => {
                    let message = if self.sudo {
                        format!("sudo did not start: wrong password, or not allowed.\n{message}")
                    } else {
                        message
                    };
                    self.disconnect();
                    self.fail(message);
                }
            }
        }
    }

    /// A copy can be asked for: it waits its turn when the server is busy.
    fn can_queue(&self) -> bool {
        self.connection.is_some() && self.is_connected()
    }

    /// The server can take a new request.
    fn ready(&self) -> bool {
        self.connection.is_some() && self.pending == 0 && self.is_connected()
    }

    fn pane(&self, side: Side) -> &Pane {
        match side {
            Side::Local => &self.local,
            Side::Remote => &self.remote,
        }
    }

    fn pane_mut(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    /// The rules a new copy starts with: ask, or (from the menu) go on from
    /// cut-off copies and keep identical files.
    fn new_rules(&mut self) -> Rules {
        if std::mem::take(&mut self.resume_first) {
            Rules::resume()
        } else {
            let mut rules = match self.exists_rule.as_str() {
                "skip" => Rules {
                    same: Rule::Skip,
                    differ: Rule::Skip,
                    ..Rules::ask()
                },
                "overwrite" => Rules::overwrite(),
                "resume" => Rules::resume(),
                "newer" => Rules {
                    same: Rule::Overwrite,
                    differ: Rule::Overwrite,
                    update: true,
                    ..Rules::ask()
                },
                _ => Rules::ask(),
            };
            if self.skip_identical {
                rules.same = Rule::Skip;
            }
            rules
        }
    }

    /// The first time: whether the panes show the files that start with a dot.
    pub fn apply_hidden_default(&mut self, show: bool) {
        if !self.hidden_default_set {
            self.hidden_default_set = true;
            self.hidden = show;
        }
    }

    /// A command of the SFTP menu of the window.
    pub fn menu(&mut self, command: FilesMenu) {
        match command {
            FilesMenu::Upload => self.copy(Side::Local),
            FilesMenu::Download => self.copy(Side::Remote),
            FilesMenu::Transfers => {
                self.toggle_log();
                if let Some(t) = &mut self.transfer {
                    t.folded = false;
                }
            }
            FilesMenu::ResumeAll => {
                let items: Vec<_> = self
                    .saved
                    .iter()
                    .filter(|s| s.reason.is_empty())
                    .map(|s| (s.upload, s.local.clone(), s.remote.clone()))
                    .collect();
                if items.is_empty() {
                    self.message = "Nothing was cut off".into();
                } else {
                    self.transfer_cmd(TransferCmd::Again(items));
                }
            }
            FilesMenu::NotTransferred => {
                if self.saved.is_empty() {
                    self.message = "Every file got through".into();
                } else if self.transfer.as_ref().is_some_and(|t| !t.is_running()) {
                    self.transfer = None;
                }
            }
            FilesMenu::Find => {
                self.find = Some(FindState {
                    pattern: String::new(),
                    recursive: true,
                    results: None,
                    cut: false,
                    busy: false,
                    focus: true,
                });
            }
            FilesMenu::Bookmarks => self.show_bookmarks = true,
            FilesMenu::AddBookmark => self.add_bookmark(),
            FilesMenu::Sync => {
                self.sync = Some(SyncState {
                    diffs: None,
                    dir: SyncDir::ToServer,
                    delete: false,
                    busy: false,
                    counted: 0,
                    show_same: false,
                });
            }
        }
    }

    fn upload(&mut self, files: Vec<PathBuf>) {
        if !files.is_empty() && self.can_queue() {
            let rules = self.new_rules();
            self.send(Request::Upload {
                files,
                to: self.remote_dir.clone(),
                rules,
            });
        }
    }

    /// Full paths of the selected items.
    fn chosen_paths(&self, side: Side) -> Vec<String> {
        self.pane(side)
            .chosen()
            .map(|i| match side {
                Side::Local => self.local_dir.join(&i.name).display().to_string(),
                Side::Remote => sftp::join(&self.remote_dir, &i.name),
            })
            .collect()
    }

    /// How much of the chosen file is on the other side already, when that
    /// is a shorter copy (a cut-off one, maybe a `.part` file).
    fn resume_done(&self, side: Side) -> Option<u64> {
        let mut chosen = self.pane(side).chosen();
        let one = chosen.next()?;
        if chosen.next().is_some() || one.is_dir {
            return None;
        }
        let other = self.pane(if side == Side::Local {
            Side::Remote
        } else {
            Side::Local
        });
        let part = format!("{}.part", one.name);
        other
            .items
            .iter()
            .filter(|i| !i.is_dir && (i.name == one.name || i.name == part))
            .map(|i| i.size)
            .find(|&n| n > 0 && n < one.size)
    }

    fn copy(&mut self, from: Side) {
        if !self.can_queue() {
            return;
        }
        match from {
            Side::Local => {
                let files = self
                    .local
                    .chosen()
                    .map(|i| self.local_dir.join(&i.name))
                    .collect();
                self.upload(files);
            }
            Side::Remote => {
                let items: Vec<(String, String)> = self
                    .remote
                    .chosen()
                    .map(|i| (sftp::join(&self.remote_dir, &i.name), i.name.clone()))
                    .collect();
                if !items.is_empty() {
                    let rules = self.new_rules();
                    self.send(Request::Download {
                        items,
                        to: self.local_dir.clone(),
                        rules,
                    });
                }
            }
        }
    }

    fn run(&mut self, side: Side, command: Command) {
        // The server side waits until the previous request has finished.
        let usable = side == Side::Local || self.ready();
        match command {
            Command::Copy => self.copy(side),
            Command::CopyResume => {
                self.resume_first = true;
                self.copy(side);
            }
            Command::Edit if usable => {
                let name = self.pane(side).chosen().next().map(|i| i.name.clone());
                if self.pane(side).selected.len() == 1
                    && name.is_some_and(|n| self.uses_external(&n))
                {
                    self.open_external(side, self.external.clone());
                } else {
                    self.open_file(side, true);
                }
            }
            Command::View | Command::EditBuiltin if usable => {
                self.open_file(side, matches!(command, Command::EditBuiltin));
            }
            Command::Sudo if self.connection.is_some() => {
                if self.sudo {
                    self.event = Some(ViewEvent::Sudo {
                        password: None,
                        retry: None,
                    });
                } else {
                    self.prompt = Some(Prompt::Sudo {
                        password: Zeroizing::default(),
                        retry: None,
                    });
                }
            }
            Command::OpenWith if usable => {
                if let Some(file) = rfd::FileDialog::new().set_title("Open with…").pick_file() {
                    self.open_external(side, file.display().to_string());
                }
            }
            Command::Rename if usable => {
                let pane = self.pane(side);
                let one = pane.selected.len() == 1;
                let name = pane.chosen().next().map(|i| i.name.clone());
                let from = self.chosen_paths(side).pop();
                if let (true, Some(name), Some(from)) = (one, name, from) {
                    self.prompt = Some(Prompt::Rename { side, from, name });
                }
            }
            Command::NewFolder if usable => {
                self.prompt = Some(Prompt::NewFolder(side, String::new()));
            }
            Command::DoubleClick => match self.double_click.as_str() {
                "view" => self.run(side, Command::View),
                "download" => self.run(side, Command::Copy),
                _ => self.run(side, Command::Edit),
            },
            Command::Delete if usable => {
                let paths = self.chosen_paths(side);
                if !paths.is_empty() {
                    let prompt = Prompt::Delete(side, paths);
                    if self.confirm_delete {
                        self.prompt = Some(prompt);
                    } else {
                        self.confirm(&prompt);
                    }
                }
            }
            Command::Properties if side == Side::Remote && usable => {
                let paths = self.chosen_paths(side);
                let first = self
                    .remote
                    .chosen()
                    .next()
                    .map(|i| (i.mode, i.is_dir, i.modified, i.uid, i.gid));
                if let Some((mode, folder, modified, uid, gid)) = first {
                    let path = paths.first().cloned().unwrap_or_default();
                    self.send(Request::Inspect(path.clone()));
                    self.prompt = Some(Prompt::Properties {
                        paths,
                        mode,
                        octal: format!("{mode:04o}"),
                        info: PropInfo {
                            folder,
                            path,
                            modified,
                            uid,
                            gid,
                            new_uid: uid,
                            new_gid: gid,
                            ..PropInfo::default()
                        },
                    });
                }
            }
            Command::Refresh if usable => match side {
                Side::Local => self.read_local(self.local_dir.clone()),
                Side::Remote => self.list(self.remote_dir.clone()),
            },
            Command::Parent if usable => match side {
                Side::Local => {
                    if let Some(parent) = self.local_dir.parent() {
                        self.read_local(parent.to_path_buf());
                    }
                }
                Side::Remote => self.list(sftp::parent(&self.remote_dir)),
            },
            Command::Home if usable => match side {
                Side::Local => self.read_local(home()),
                Side::Remote => self.send(Request::List(None)),
            },
            Command::Open(name) if usable => match side {
                Side::Local => self.read_local(self.local_dir.join(name)),
                Side::Remote => self.list(sftp::join(&self.remote_dir, &name)),
            },
            Command::Bookmarks => self.show_bookmarks = true,
            Command::OpenDefault(name) => {
                let path = self.local_dir.join(&name);
                if let Err(e) = open_default(&path) {
                    self.fail(e);
                }
            }
            Command::Go(path) if usable => match side {
                Side::Local => self.read_local(path.into()),
                Side::Remote => self.list(path),
            },
            Command::SelectAll | Command::Invert => {
                let invert = matches!(command, Command::Invert);
                let hidden = self.hidden;
                let pane = self.pane_mut(side);
                pane.selected = pane
                    .order(hidden)
                    .into_iter()
                    .map(|i| pane.items[i].name.clone())
                    .filter(|n| !(invert && pane.selected.contains(n)))
                    .collect();
            }
            Command::Clear => self.pane_mut(side).selected.clear(),
            Command::Terminal => self.event = Some(ViewEvent::Terminal),
            Command::Back | Command::Forward => {
                let back = matches!(command, Command::Back);
                let i = usize::from(side == Side::Remote);
                let target = if back {
                    self.nav[i].back.pop()
                } else {
                    self.nav[i].fwd.pop()
                };
                if let Some(target) = target {
                    let here = match side {
                        Side::Local => self.local_dir.display().to_string(),
                        Side::Remote => self.remote_dir.clone(),
                    };
                    if back {
                        self.nav[i].fwd.push(here);
                    } else {
                        self.nav[i].back.push(here);
                    }
                    self.nav[i].skip = true;
                    self.run(side, Command::Go(target));
                }
            }
            Command::Sort(by) => {
                let sort = &mut self.pane_mut(side).sort;
                *sort = (by, sort.0 == by && !sort.1);
            }
            _ => {}
        }
    }

    /// Opens the chosen file in the viewer or editor.
    fn open_file(&mut self, side: Side, edit: bool) {
        let pane = self.pane(side);
        let Some(item) = pane.chosen().next().filter(|_| pane.selected.len() == 1) else {
            self.message = "Choose one file".into();
            return;
        };
        let (name, size, is_dir) = (item.name.clone(), item.size, item.is_dir);
        if is_dir {
            self.message = "Choose a file, not a folder".into();
            return;
        }
        if size > sftp::EDIT_LIMIT {
            self.fail(format!(
                "{name} is larger than {} MB",
                sftp::EDIT_LIMIT / (1024 * 1024)
            ));
            return;
        }
        match side {
            Side::Local => {
                let path = self.local_dir.join(&name);
                match std::fs::read(&path) {
                    Ok(data) => self.show_text(side, path.display().to_string(), data, edit),
                    Err(e) => self.fail(format!("cannot read {name}: {e}")),
                }
            }
            Side::Remote => {
                let path = sftp::join(&self.remote_dir, &name);
                self.reading = Some((path.clone(), edit));
                self.message = format!("Reading {name}…");
                self.send(Request::Read(path));
            }
        }
    }

    fn show_text(&mut self, side: Side, path: String, data: Vec<u8>, edit: bool) {
        let Ok(text) = String::from_utf8(data) else {
            self.fail(format!("{path} is not a UTF-8 text file"));
            return;
        };
        let crlf = text.contains("\r\n");
        let text = if crlf {
            text.replace("\r\n", "\n")
        } else {
            text
        };
        self.editor = Some(Editor {
            side,
            path,
            saved: text.clone(),
            text,
            crlf,
            editable: edit,
            saving: false,
            error: String::new(),
            confirm_close: false,
        });
    }

    fn save_editor(&mut self, editor: &mut Editor) {
        let mut text = editor.text.clone();
        if editor.crlf {
            text = text.replace('\n', "\r\n");
        }
        match editor.side {
            Side::Local => match std::fs::write(&editor.path, text) {
                Ok(()) => {
                    editor.saved.clone_from(&editor.text);
                    editor.error.clear();
                    self.read_local(self.local_dir.clone());
                }
                Err(e) => editor.error = format!("cannot save: {e}"),
            },
            Side::Remote if self.ready() => {
                editor.saving = true;
                editor.error.clear();
                self.send(Request::Write(editor.path.clone(), text.into_bytes()));
            }
            Side::Remote => editor.error = "The server is busy, try again in a moment.".into(),
        }
    }

    fn show_editor(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let size = ctx.input(|i| i.viewport_rect().size());
        let (mut save, mut close, mut discard) = (false, false, false);
        if editor.editable
            && !editor.saving
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S))
        {
            save = true;
        }
        let modal = egui::Modal::new(egui::Id::NULL.with("sftp editor"))
            .frame(crate::ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                let width = (size.x - 120.0).clamp(300.0, 1100.0);
                let height = (size.y - 220.0).clamp(150.0, 800.0);
                ui.set_width(width);
                let dirty = editor.text != editor.saved;
                ui.horizontal(|ui| {
                    let mode = if editor.editable { "Edit" } else { "View" };
                    let mark = if dirty { " *" } else { "" };
                    ui.label(
                        egui::RichText::new(format!("{mode}: {}{mark}", editor.path)).strong(),
                    );
                });
                ui.horizontal(|ui| {
                    if editor.editable {
                        let can = dirty && !editor.saving;
                        if ui
                            .add_enabled(can, egui::Button::new(crate::lang::tr("Save")))
                            .clicked()
                        {
                            save = true;
                        }
                    }
                    if crate::ui::secondary(ui, crate::lang::tr("Close")).clicked() {
                        close = true;
                    }
                    if editor.saving {
                        ui.label(crate::lang::tr("Saving…"));
                    } else if editor.editable {
                        ui.weak(crate::lang::tr("Ctrl+S saves"));
                    } else {
                        ui.weak(crate::lang::tr("read-only"));
                    }
                });
                if !editor.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &editor.error);
                }
                if editor.confirm_close {
                    ui.horizontal(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, "Unsaved changes.");
                        if crate::ui::danger(ui, crate::lang::tr("Discard")).clicked() {
                            discard = true;
                        }
                        if crate::ui::primary(ui, crate::lang::tr("Keep editing")).clicked() {
                            editor.confirm_close = false;
                        }
                    });
                }
                ui.separator();
                egui::ScrollArea::both()
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let rows = (height / 16.0) as usize;
                        if editor.editable {
                            ui.add_enabled(
                                !editor.saving,
                                egui::TextEdit::multiline(&mut editor.text)
                                    .font(egui::TextStyle::Monospace)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(rows),
                            );
                        } else {
                            // A shared slice can be selected and copied, not changed.
                            let mut view = editor.text.as_str();
                            ui.add(
                                egui::TextEdit::multiline(&mut view)
                                    .font(egui::TextStyle::Monospace)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(rows),
                            );
                        }
                    });
            });
        if modal.should_close() {
            close = true;
        }
        if save {
            self.save_editor(&mut editor);
        }
        if close && !discard {
            if editor.text != editor.saved && !editor.saving {
                editor.confirm_close = true;
            } else {
                return;
            }
        }
        if discard {
            return;
        }
        self.editor = Some(editor);
    }

    fn menus(&mut self, ui: &mut egui::Ui, out: &mut Vec<(Side, Command)>) -> Option<ViewEvent> {
        let mut event = None;
        let active = self.active;
        let ready = self.ready();
        let usable = active == Side::Local || ready;
        let sudo = self.sudo;
        let linked = self.connection.is_some();
        let local_title = format!("{}", self.local_dir.display());
        let remote_title = self.remote_dir.clone();
        let sorts = (self.local.sort, self.remote.sort);
        let side_menu = |ui: &mut egui::Ui,
                         side: Side,
                         out: &mut Vec<(Side, Command)>,
                         files_cmd: &mut Option<FilesMenu>| {
            let usable = side == Side::Local || ready;
            let (title, path, sort) = match side {
                Side::Local => ("This computer", &local_title, sorts.0),
                Side::Remote => ("Server", &remote_title, sorts.1),
            };
            let dot = if side == Side::Remote && linked {
                crate::menu::accent()
            } else {
                ui.visuals().weak_text_color()
            };
            crate::menu::header(
                ui,
                crate::menu::Mark::Dot(dot),
                &crate::lang::tr(title),
                path,
            );
            crate::menu::section(ui, "Go to");
            if item(ui, "Parent Folder", "Backspace", usable) {
                out.push((side, Command::Parent));
            }
            if item(ui, "Home Folder", "", usable) {
                out.push((side, Command::Home));
            }
            if item(ui, "Refresh", "Ctrl+R", usable) {
                out.push((side, Command::Refresh));
            }
            if side == Side::Remote {
                crate::menu::separator(ui);
                crate::menu::section(ui, "Access");
                let text = if sudo {
                    "Stop using sudo"
                } else {
                    "Use sudo…"
                };
                if item(ui, text, "", linked) {
                    out.push((side, Command::Sudo));
                }
                crate::menu::separator(ui);
                crate::menu::section(ui, "Find and bookmarks");
                for (key, label, command) in [
                    ("Open", "Find on the server…", FilesMenu::Find),
                    ("Group", "Bookmarks…", FilesMenu::Bookmarks),
                    ("Set Color", "Bookmark this folder", FilesMenu::AddBookmark),
                ] {
                    if crate::iconset::button(ui, key, &crate::lang::tr(label), linked).clicked() {
                        *files_cmd = Some(command);
                        ui.close();
                    }
                }
            }
            crate::menu::separator(ui);
            crate::menu::section(ui, "Sort by");
            let arrow = |by: SortBy| {
                if sort.0 == by {
                    if sort.1 { " ↓" } else { " ↑" }
                } else {
                    ""
                }
            };
            let cells = [
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Name"),
                    arrow(SortBy::Name)
                )),
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Size"),
                    arrow(SortBy::Size)
                )),
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Date"),
                    arrow(SortBy::Changed)
                )),
            ];
            let current = [SortBy::Name, SortBy::Size, SortBy::Changed]
                .iter()
                .position(|b| *b == sort.0);
            if let Some(i) = crate::menu::segmented(ui, &cells, current) {
                let by = [SortBy::Name, SortBy::Size, SortBy::Changed][i];
                out.push((side, Command::Sort(by)));
            }
        };

        let mut files_cmd: Option<FilesMenu> = None;
        egui::MenuBar::new().ui(ui, |ui| {
            // Upload | Download as one pair, View and Tools; the Transfers &
            // Queue switch keeps the right edge to itself.
            let total = ui.available_width();
            let right_w = 176.0;
            let left_w = (total - right_w - 8.0).max(240.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let up_on = ready && !self.local.selected.is_empty();
            let down_on = ready && !self.remote.selected.is_empty();
            if crate::menu::tool_button(ui, "Upload", &crate::lang::tr("Upload"), up_on, false).clicked() {
                out.push((Side::Local, Command::Copy));
            }
            if crate::menu::tool_button(ui, "Download", &crate::lang::tr("Download"), down_on, false).clicked() {
                out.push((Side::Remote, Command::Copy));
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.separator();
            crate::menu::bar(ui, &crate::lang::tr("View"), |ui| {
                crate::iconset::toggle(ui, "Show Hidden Files", "Show Hidden Files", &mut self.hidden);
                let (mut kind, mut owner) = (self.col_type, self.col_owner);
                let a = crate::menu::check(ui, &mut kind, crate::lang::tr("Type column")).changed();
                let b = crate::menu::check(ui, &mut owner, crate::lang::tr("Owner/Group column")).changed();
                if a || b {
                    self.col_type = kind;
                    self.col_owner = owner;
                    event = Some(ViewEvent::Columns(kind, owner));
                }
                crate::menu::separator(ui);
                let mut panel = self.queue_panel;
                if crate::menu::check(ui, &mut panel, crate::lang::tr("Transfers & Queue panel")).changed() {
                    self.queue_panel = panel;
                    event = Some(ViewEvent::QueuePanel(panel));
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Tools"), |ui| {
                if item(ui, "Refresh", "Ctrl+R", usable) {
                    out.push((Side::Local, Command::Refresh));
                    out.push((Side::Remote, Command::Refresh));
                }
                if item(ui, "New Folder", "F7", usable) {
                    out.push((active, Command::NewFolder));
                }
                if item(ui, "Compare and Sync…", "", ready) {
                    files_cmd = Some(FilesMenu::Sync);
                }
                if item(ui, "Change Owner / Permissions…", "F9", ready && !self.remote.selected.is_empty()) {
                    out.push((Side::Remote, Command::Properties));
                }
                crate::menu::separator(ui);
                if item(ui, "Audit log settings…", "", true) {
                    event = Some(ViewEvent::AuditSettings);
                }
                if item(ui, "Open Terminal", "Ctrl+T", true) {
                    event = Some(ViewEvent::Terminal);
                }
                if crate::iconset::danger(ui, "Disconnect", "Disconnect", self.connection.is_some())
                    .clicked()
                {
                    self.disconnect();
                }
                crate::menu::separator(ui);
                side_menu(ui, Side::Remote, out, &mut files_cmd);
                crate::menu::separator(ui);
                crate::menu::section(ui, "Transfers");
                for (key, label, command) in [
                    ("Upload", "Upload", FilesMenu::Upload),
                    ("Download", "Download", FilesMenu::Download),
                    ("Refresh", "Transfer log", FilesMenu::Transfers),
                    ("Reconnect", "Resume interrupted", FilesMenu::ResumeAll),
                    (
                        "Connection Log",
                        "Not transferred…",
                        FilesMenu::NotTransferred,
                    ),
                    ("Duplicate", "Compare and Sync…", FilesMenu::Sync),
                ] {
                    if crate::iconset::button(ui, key, &crate::lang::tr(label), true).clicked() {
                        files_cmd = Some(command);
                        ui.close();
                    }
                }
                crate::menu::separator(ui);
                crate::iconset::submenu(ui, "Sort", "Speed limit", |ui| {
                    let now = (crate::files::session::limit() / 1024) as u32;
                    for (kbps, label) in [
                        (0u32, "No limit"),
                        (256, "256 KB/s"),
                        (512, "512 KB/s"),
                        (1024, "1 MB/s"),
                        (5 * 1024, "5 MB/s"),
                        (10 * 1024, "10 MB/s"),
                    ] {
                        if crate::menu::Item::new("", crate::lang::tr(label))
                            .radio(now == kbps)
                            .show(ui)
                            .clicked()
                        {
                            event = Some(ViewEvent::SpeedLimit(kbps));
                            ui.close();
                        }
                    }
                    crate::menu::separator(ui);
                    ui.horizontal(|ui| {
                        ui.label(crate::lang::tr("Custom"));
                        let mut mb = f64::from(now) / 1024.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut mb)
                                    .range(0.0..=10_000.0)
                                    .speed(0.1)
                                    .max_decimals(2)
                                    .suffix(" MB/s"),
                            )
                            .changed()
                        {
                            event = Some(ViewEvent::SpeedLimit((mb * 1024.0) as u32));
                        }
                    });
                });
                crate::iconset::submenu(ui, "Reconnect", "Start transfers at", |ui| {
                    for (time, label) in [
                        ("", "At once"),
                        ("22:00", "22:00"),
                        ("00:00", "00:00"),
                        ("02:00", "02:00"),
                        ("04:00", "04:00"),
                    ] {
                        if crate::menu::Item::new("", crate::lang::tr(label))
                            .radio(self.start_text == time)
                            .show(ui)
                            .clicked()
                        {
                            event = Some(ViewEvent::StartAt(time.into()));
                            ui.close();
                        }
                    }
                    let mut custom = self.start_text.clone();
                    ui.horizontal(|ui| {
                        ui.label(crate::lang::tr("Other time"));
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut custom)
                                .desired_width(60.0)
                                .hint_text("HH:MM"),
                        );
                        let valid = custom.trim().split_once(':').is_some_and(|(h, m)| {
                            h.parse::<u32>().is_ok_and(|h| h < 24)
                                && m.parse::<u32>().is_ok_and(|m| m < 60)
                        });
                        if edit.lost_focus()
                            && custom != self.start_text
                            && (custom.is_empty() || valid)
                        {
                            event = Some(ViewEvent::StartAt(custom.trim().to_string()));
                        }
                    });
                });
                crate::menu::separator(ui);
                let mut panel = self.queue_panel;
                if crate::menu::check(ui, &mut panel, crate::lang::tr("Transfers & Queue panel"))
                    .changed()
                {
                    self.queue_panel = panel;
                    event = Some(ViewEvent::QueuePanel(panel));
                }
                let mut skip = self.skip_identical;
                if crate::menu::check(
                    ui,
                    &mut skip,
                    crate::lang::tr("Skip identical files without asking"),
                )
                .on_hover_text(crate::lang::tr(
                    "Files that are there already with the same size are left as they are; \
                     the others are still asked about.",
                ))
                .changed()
                {
                    event = Some(ViewEvent::SkipIdentical(skip));
                }
            });
                },
            );
            if let Some(command) = files_cmd.take() {
                self.menu(command);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let color = if self.queue_panel {
                    crate::menu::accent()
                } else {
                    ui.visuals().text_color()
                };
                let dir = if self.queue_panel {
                    crate::ui::Tri::Down
                } else {
                    crate::ui::Tri::Up
                };
                let text = egui::RichText::new(crate::lang::tr("Transfers & Queue"));
                if crate::ui::triangle_text(ui, dir, text, color)
                    .on_hover_text(crate::lang::tr("Show or hide the Transfers & Queue panel"))
                    .clicked()
                {
                    self.queue_panel = !self.queue_panel;
                    event = Some(ViewEvent::QueuePanel(self.queue_panel));
                }
            });
        });
        event
    }

    /// One side as a card: blue for this computer (the client), amber for
    /// the server, so that the two are never mixed up.
    fn show_pane(&mut self, ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>) {
        let active = self.active == side;
        let fill = ui.visuals().window_fill;
        // The active side is framed in the accent colour, the other in a line.
        let tint = active.then(|| ui.visuals().selection.bg_fill);
        crate::theme::card(
            ui,
            tint,
            fill,
            active,
            egui::Margin::symmetric(8, 6),
            |ui| {
                ui.set_width(ui.available_width());
                self.show_pane_inner(ui, side, out);
            },
        );
    }

    fn show_pane_inner(&mut self, ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>) {
        crate::theme::soft_selection(ui);
        let hidden = self.hidden;
        let ready = self.ready();
        let usable = side == Side::Local || ready;
        let server = self.audit_host.clone();
        let whole = ui.available_rect_before_wrap();
        let resume_done = self.resume_done(side);
        let active_side = self.active;
        let phase = self.phase();
        let cipher = self.cipher.clone();
        let mut cipher_pick = None;
        let hist = &self.nav[usize::from(side == Side::Remote)];
        let (can_back, can_fwd) = (!hist.back.is_empty(), !hist.fwd.is_empty());
        let (col_type, col_owner) = (self.col_type, self.col_owner);
        let mut editing = self.path_editing;
        let pane = self.pane_mut(side);

        let _ = (side_color(side), active_side);
        let mut reconnect = false;
        let mut goto = None;
        let search_width = 170.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // Back, forward, parent, home.
            let nav = |ui: &mut egui::Ui, text: &str, on: bool, tip: &str| -> bool {
                ui.add_enabled(
                    on && usable,
                    egui::Button::new(text).frame(false).min_size(egui::vec2(26.0, 26.0)),
                )
                .on_hover_text(crate::lang::tr(tip))
                .clicked()
            };
            if nav(ui, "←", can_back, "Back") {
                out.push((side, Command::Back));
            }
            if nav(ui, "→", can_fwd, "Forward") {
                out.push((side, Command::Forward));
            }
            if nav(ui, "↑", true, "Parent folder") {
                out.push((side, Command::Parent));
            }
            if nav(ui, "🏠", true, "Home folder") {
                out.push((side, Command::Home));
            }
            if side == Side::Remote && nav(ui, "★", true, "Bookmarks: favorite folders of this server") {
                out.push((side, Command::Bookmarks));
            }
            ui.add_space(4.0);
            match side {
                Side::Local => {
                    drive_picker(ui, &pane.path, out);
                    let width = (ui.available_width() - search_width - 24.0).max(60.0);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut pane.path)
                            .id(egui::Id::unique("sftp local path"))
                            .margin(egui::Margin::symmetric(8, 5))
                            .desired_width(width),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        out.push((side, Command::Go(pane.path.clone())));
                    }
                }
                Side::Remote => {
                    let extra = if phase.can_reconnect() { 300.0 } else { 104.0 };
                    let width = (ui.available_width() - search_width - extra - 24.0).max(80.0);
                    if editing {
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut pane.path)
                                .id(egui::Id::unique("sftp remote path"))
                                .margin(egui::Margin::symmetric(8, 5))
                                .desired_width(width),
                        );
                        if !field.has_focus() && !field.lost_focus() {
                            field.request_focus();
                        }
                        if field.lost_focus() {
                            if ui.input(|i| i.key_pressed(Key::Enter)) {
                                out.push((side, Command::Go(pane.path.clone())));
                            }
                            editing = false;
                        }
                    } else {
                        let shown = pane.shown.clone();
                        let (target, edit) = breadcrumb(ui, &shown, width);
                        goto = target;
                        if edit {
                            editing = true;
                        }
                    }
                    crate::menu::chip_detail(ui, phase.color(), &crate::lang::tr(phase.label()), "");
                    if phase.can_reconnect()
                        && crate::menu::tool_button(
                            ui,
                            "Reconnect",
                            &crate::lang::tr("Reconnect"),
                            true,
                            false,
                        )
                        .clicked()
                    {
                        reconnect = true;
                    }
                    if phase.can_reconnect()
                        && let Some(key) = crate::menu::cipher_combo(ui, "files cipher", &cipher)
                    {
                        cipher_pick = Some(key);
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let id = egui::Id::unique(("sftp pane search", side == Side::Remote));
                let hint = crate::lang::tr(match side {
                    Side::Local => "Search local…",
                    Side::Remote => "Search remote…",
                });
                search_box(ui, &mut pane.filter, &hint, id, search_width);
            });
        });
        if let Some(path) = goto {
            out.push((side, Command::Go(path)));
        }
        ui.separator();
        let order = pane.order(hidden);
        // Row 0 is "..", so item rows are shifted by one.
        let scroll_to = std::mem::take(&mut pane.scroll)
            .then(|| {
                let cursor = pane.cursor.as_ref()?;
                order.iter().position(|&i| &pane.items[i].name == cursor)
            })
            .flatten()
            .map(|row| row + 1);
        let height = ui.spacing().interact_size.y;
        let table_height = (ui.available_height() - 48.0).max(60.0);
        let remote = side == Side::Remote;

        // Type and Owner/Group are hidden unless the View menu shows them.
        let mut columns: Vec<(&str, Option<SortBy>, f32)> = vec![
            ("Name", Some(SortBy::Name), 0.0),
            ("Size", Some(SortBy::Size), 64.0),
        ];
        if col_type {
            columns.push(("Type", None, 66.0));
        }
        if remote {
            columns.push(("Permissions", Some(SortBy::Rights), 84.0));
        }
        columns.push(("Date Modified", Some(SortBy::Changed), 120.0));
        if remote && col_owner {
            columns.push(("Owner/Group", None, 100.0));
        }
        let mut table = TableBuilder::new(ui)
            .id_salt((side, col_type, col_owner))
            .striped(false)
            .sense(Sense::click_and_drag())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for &(_, _, width) in &columns {
            table = table.column(if width == 0.0 {
                Column::remainder().at_least(70.0).clip(true)
            } else {
                Column::initial(width).clip(true).resizable(true)
            });
        }
        table = table
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .max_scroll_height(table_height);
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(row, None);
        }

        let (sort, descending) = pane.sort;
        let mut clicked = None;
        let mut menu = None;
        table
            .header(height, |mut header| {
                for &(text, by, _) in &columns {
                    header.col(|ui| {
                        let Some(by) = by else {
                            ui.label(egui::RichText::new(crate::lang::tr(text)).strong());
                            return;
                        };
                        let arrow = match (sort == by, descending) {
                            (false, _) => "",
                            (true, false) => " ⏶",
                            (true, true) => " ⏷",
                        };
                        let text = egui::RichText::new(format!("{}{arrow}", crate::lang::tr(text))).strong();
                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                            out.push((side, Command::Sort(by)));
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(height, order.len() + 1, |mut row| {
                    let cell = |ui: &mut egui::Ui, text: String| {
                        ui.add(egui::Label::new(text).selectable(false).truncate());
                    };
                    let Some(n) = row.index().checked_sub(1) else {
                        row.col(|ui| cell(ui, "⬆ ..".into()));
                        for _ in 1..columns.len() {
                            row.col(|_| {});
                        }
                        if row.response().double_clicked() {
                            out.push((side, Command::Parent));
                        }
                        return;
                    };
                    let entry = &pane.items[order[n]];
                    row.set_selected(pane.selected.contains(&entry.name));
                    let key = if entry.is_dir {
                        "Group"
                    } else {
                        "Connection Log"
                    };
                    row.col(|ui| {
                        if let Some(image) = crate::iconset::menu_icon(ui, key, true) {
                            ui.add(image);
                        }
                        cell(ui, entry.name.clone());
                    });
                    for &(name, _, _) in columns.iter().skip(1) {
                        row.col(|ui| match name {
                            "Size" => {
                                if !entry.is_dir {
                                    cell(ui, size_text(entry.size));
                                }
                            }
                            "Type" => cell(ui, type_text(&entry.name, entry.is_dir)),
                            "Permissions" => cell(ui, rights_text(entry.mode)),
                            "Date Modified" => cell(ui, date_text(entry.modified)),
                            _ => cell(ui, format!("{}:{}", entry.uid, entry.gid)),
                        });
                    }
                    let response = row.response();
                    if response.double_clicked() && entry.is_dir {
                        out.push((side, Command::Open(entry.name.clone())));
                    } else {
                        if response.clicked() {
                            clicked = Some((n, response.ctx.input(|i| i.modifiers)));
                        }
                        if response.double_clicked() {
                            out.push((
                                side,
                                if side == Side::Local {
                                    Command::OpenDefault(entry.name.clone())
                                } else {
                                    Command::DoubleClick
                                },
                            ));
                        }
                    }
                    if response.secondary_clicked() || response.drag_started() {
                        // Acting on an unselected row selects just that one.
                        if !pane.selected.contains(&entry.name) {
                            clicked = Some((n, Modifiers::NONE));
                        }
                    }
                    if response.drag_started() {
                        response.dnd_set_drag_payload(Dragged(side));
                    }
                    let one = pane.selected.len() <= 1;
                    let is_dir = entry.is_dir;
                    let (size, mode) = (entry.size, entry.mode);
                    let name = entry.name.clone();
                    response.context_menu(|ui| {
                        let rights = if remote {
                            format!(" · {}", rights_text(mode))
                        } else {
                            String::new()
                        };
                        let detail = if is_dir {
                            format!("{}{rights}", crate::lang::tr("folder"))
                        } else {
                            format!("{}{rights}", size_text(size))
                        };
                        let icon = if is_dir { "Open" } else { "Edit" };
                        crate::menu::header(ui, crate::menu::Mark::Icon(icon), &name, &detail);
                        let mut chosen = None;
                        file_menu(
                            ui,
                            &mut chosen,
                            FileMenu {
                                remote,
                                folder: is_dir,
                                usable,
                                ready,
                                one,
                                any: true,
                                resume: resume_done,
                            },
                        );
                        menu = match chosen {
                            Some(Command::Open(_)) => Some(Command::Open(name.clone())),
                            other => other.or(menu.take()),
                        };
                    });
                });
            });

        if let Some((row, modifiers)) = clicked {
            pane.select(&order, row, modifiers);
        }
        let summary = if side == Side::Remote {
            format!("{} · {}", pane.summary(), server)
        } else {
            pane.summary()
        };
        ui.weak(summary);
        self.path_editing = editing;
        if let Some(key) = cipher_pick {
            self.event = Some(ViewEvent::Cipher(key));
        }
        if reconnect {
            self.event = Some(ViewEvent::Reconnect);
        }
        if let Some(command) = menu {
            out.push((side, command));
        }

        let area = ui.interact(whole, ui.scope_id().with((side, "drop")), Sense::hover());
        if area.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
            self.active = side;
        }
        if area
            .dnd_hover_payload::<Dragged>()
            .is_some_and(|d| d.0 != side)
        {
            let stroke = ui.visuals().selection.stroke;
            ui.painter()
                .rect_stroke(whole, 4.0, stroke, egui::StrokeKind::Inside);
        }
        if let Some(from) = area.dnd_release_payload::<Dragged>()
            && from.0 == side.other()
        {
            out.push((from.0, Command::Copy));
        }
    }

    fn keys(&mut self, ctx: &egui::Context, out: &mut Vec<(Side, Command)>) -> Option<ViewEvent> {
        // Typing a path or an open menu keeps the keys; so does the editor.
        if self.editor.is_some() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return None;
        }
        // Otherwise Enter would also press whichever button has the focus.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let mut event = None;
        let side = self.active;
        let hidden = self.hidden;
        ctx.input_mut(|i| {
            let plain = Modifiers::NONE;
            for (modifiers, key, command) in [
                (plain, Key::F2, Command::Rename),
                (plain, Key::F3, Command::View),
                (plain, Key::F4, Command::Edit),
                (plain, Key::F5, Command::Copy),
                (plain, Key::F7, Command::NewFolder),
                (plain, Key::F8, Command::Delete),
                (plain, Key::Delete, Command::Delete),
                (plain, Key::F9, Command::Properties),
                (plain, Key::Backspace, Command::Parent),
                (Modifiers::COMMAND, Key::A, Command::SelectAll),
                (Modifiers::COMMAND, Key::R, Command::Refresh),
            ] {
                if i.consume_key(modifiers, key) {
                    out.push((side, command));
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::T) {
                event = Some(ViewEvent::Terminal);
            }
            if i.consume_key(plain, Key::Tab) {
                self.active = side.other();
            }
            let pane = match side {
                Side::Local => &mut self.local,
                Side::Remote => &mut self.remote,
            };
            for (key, down) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
                // Shift first: egui ignores extra Shift when matching.
                for modifiers in [Modifiers::SHIFT, plain] {
                    if i.consume_key(modifiers, key) {
                        pane.step(&pane.order(hidden), down, modifiers);
                    }
                }
            }
            if i.consume_key(plain, Key::Enter)
                && let Some(item) = pane
                    .cursor
                    .as_ref()
                    .and_then(|c| pane.items.iter().find(|i| &i.name == c))
                && item.is_dir
            {
                out.push((side, Command::Open(item.name.clone())));
            }
        });
        event
    }

    fn status(&mut self, ui: &mut egui::Ui) {
        if self.sudo {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The server side runs as root (sudo). Remote > Stop using sudo ends it.",
            );
        }
        let mut cmd = None;
        if !self.scheduled.is_empty() {
            let (due, _) = &self.scheduled[0];
            let count = self.scheduled.len();
            let text = format!(
                "{count} {} {}",
                crate::lang::tr("transfer(s) wait until"),
                due.format("%H:%M")
            );
            let mut now = false;
            let mut drop = false;
            card(ui, None, |ui| {
                ui.horizontal(|ui| {
                    ui.label("⏰");
                    ui.label(text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::lang::tr("Cancel")).clicked() {
                            drop = true;
                        }
                        if ui.button(crate::lang::tr("Start now")).clicked() {
                            now = true;
                        }
                    });
                });
            });
            if drop {
                self.scheduled.clear();
            } else if now {
                for item in &mut self.scheduled {
                    item.0 = chrono::Local::now();
                }
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(20));
        }
        if self.transfer.is_some() {
            // The Transfers & Queue panel shows it; hidden, the transfer goes on unseen.
        } else if let Some(t) = &self.transfer {
            cmd = if t.is_running() {
                transfer_panel(ui, t)
            } else {
                summary_card(ui, t, self.show_log)
            };
        } else if let Some((name, done, total)) = &self.progress {
            ui.horizontal(|ui| {
                if ui.button(crate::lang::tr("Cancel")).clicked()
                    && let Some(c) = &self.connection
                {
                    c.cancel.store(true, Ordering::Relaxed);
                }
                let more = self.rate.text(total.saturating_sub(*done));
                let bar = if *total == 0 {
                    egui::ProgressBar::new(0.0).text(name.as_str())
                } else {
                    egui::ProgressBar::new(*done as f32 / *total as f32).text(format!(
                        "{name}  {} / {}  {more}",
                        size_text(*done),
                        size_text(*total)
                    ))
                };
                ui.add(bar);
            });
        } else if self.failed {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        } else if !self.message.is_empty()
            && !matches!(self.message.as_str(), "Disconnected" | "Connecting…")
        {
            ui.label(&self.message);
        }
        if self.transfer.is_none() && !self.saved.is_empty() {
            cmd = saved_panel(ui, &self.saved, self.ready(), &mut self.saved_pick).or(cmd);
        }
        if (self.show_history || self.transfer.is_none()) && !self.history.is_empty() {
            // A small log of what happened, scrolled to the newest line.
            egui::ScrollArea::vertical()
                .id_salt("transfer log")
                .max_height(46.0)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for line in &self.history {
                        ui.add(
                            egui::Label::new(egui::RichText::new(line).small().weak()).truncate(),
                        );
                    }
                });
        }
        if let Some(cmd) = cmd {
            self.transfer_cmd(cmd);
        }
    }

    /// Carries out a click of the Transfers panel.
    fn transfer_cmd(&mut self, cmd: TransferCmd) {
        match cmd {
            TransferCmd::Limit(kbps) => {
                if kbps > 0 {
                    self.last_limit_kbps = kbps;
                }
                self.event = Some(ViewEvent::SpeedLimit(kbps));
            }
            TransferCmd::GraphMinutes(m) => self.event = Some(ViewEvent::GraphMinutes(m)),
            TransferCmd::Pause => {
                if let (Some(t), Some(c)) = (&mut self.transfer, &self.connection) {
                    t.paused = !t.paused;
                    c.pause.store(t.paused, Ordering::Relaxed);
                }
            }
            TransferCmd::Cancel => {
                if let Some(c) = &self.connection {
                    c.pause.store(false, Ordering::Relaxed);
                    c.cancel.store(true, Ordering::Relaxed);
                }
            }
            TransferCmd::SkipFile => {
                if let Some(c) = &self.connection {
                    c.skip.store(true, Ordering::Relaxed);
                }
            }
            TransferCmd::Graph => crate::files::session::toggle_graph(),
            TransferCmd::Fold => {
                if let Some(t) = &mut self.transfer {
                    t.folded = !t.folded;
                }
            }
            TransferCmd::Close => {
                self.transfer = None;
                self.show_history = false;
            }
            TransferCmd::History => self.toggle_log(),
            TransferCmd::Details => self.details = !self.details,
            TransferCmd::HidePanel => {
                self.queue_panel = false;
                self.event = Some(ViewEvent::QueuePanel(false));
            }
            TransferCmd::ClearQueue => self.waiting.clear(),
            TransferCmd::Again(items) => {
                if self.can_queue()
                    && let Some(request) = Self::again(&items)
                {
                    self.send(request);
                }
            }
            TransferCmd::Sudo(items) => {
                self.prompt = Some(Prompt::Sudo {
                    password: Zeroizing::default(),
                    retry: Self::again(&items),
                });
            }
            TransferCmd::CopyList(text) => self.to_copy = Some(text),
            TransferCmd::SaveList(text) => {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Save the list")
                    .set_file_name("not-transferred.txt")
                    .save_file()
                    && let Err(e) = std::fs::write(&file, text)
                {
                    self.fail(format!("cannot save the list: {e}"));
                }
            }
            TransferCmd::Forget(items) => {
                self.saved_pick.clear();
                let host = self.audit_host.clone();
                self.change_saved(|store| {
                    for (_, local, remote) in &items {
                        store.forget(&host, local, remote);
                    }
                });
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, enabled: bool) -> Option<ViewEvent> {
        self.poll();
        self.release_due(ui.ctx());
        if let Some(text) = self.to_copy.take() {
            ui.ctx().copy_text(text);
        }
        if !self.watches.is_empty() {
            // The other programs save without telling the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(600));
        }
        // Files dragged from the desktop are uploaded.
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        let mut commands = Vec::new();
        let mut event = None;
        if enabled && self.prompt.is_none() {
            self.upload(dropped);
            event = self.keys(ui.ctx(), &mut commands);
        }

        egui::Panel::top("sftp menu").show(ui, |ui| {
            event = self.menus(ui, &mut commands).or(event.take());
            ui.add_space(2.0);
        });
        egui::Panel::bottom("sftp status").show(ui, |ui| self.status(ui));
        let mut queue_cmd = None;
        if self.queue_panel {
            let waiting: Vec<(bool, Row)> = self
                .waiting
                .iter()
                .filter_map(|r| self.rows_of(r))
                .flat_map(|(up, rows)| rows.into_iter().map(move |r| (up, r)))
                .collect();
            if self.details {
                egui::Panel::bottom("sftp queue")
                    .resizable(true)
                    .default_size(250.0)
                    .size_range(150.0..=520.0)
                    .show(ui, |ui| {
                        queue_cmd = queue_panel(
                            ui,
                            self.transfer.as_ref(),
                            &waiting,
                            &self.archive,
                            &mut self.queue_tab,
                            self.last_limit_kbps,
                        );
                    });
            } else {
                egui::Panel::bottom("sftp queue compact")
                    .resizable(false)
                    .show(ui, |ui| {
                        queue_cmd = queue_compact(ui, self.transfer.as_ref(), &waiting, &self.archive);
                    });
            }
        }
        let mut arrow = None;
        egui::CentralPanel::default().show(ui, |ui| {
            // Two panes with the copy buttons between them.
            let gap = ui.spacing().item_spacing.x;
            let middle = 52.0;
            let width = ((ui.available_width() - middle - 2.0 * gap) / 2.0).max(100.0);
            let height = ui.available_height();
            let area = ui.available_rect_before_wrap();
            let cell = |x: f32, w: f32| {
                egui::Rect::from_min_size(egui::pos2(x, area.top()), egui::vec2(w, height))
            };
            let left = cell(area.left(), width);
            let mid = cell(left.right() + gap, middle);
            let right = cell(mid.right() + gap, width);
            {
                crate::ui::in_rect(ui, left, |ui| {
                    self.show_pane(ui, Side::Local, &mut commands);
                });
                crate::ui::in_rect(ui, mid, |ui| {
                    ui.set_width(middle);
                    ui.vertical_centered(|ui| {
                        ui.add_space((height / 2.0 - 50.0).max(0.0));
                        let size = egui::vec2(40.0, 34.0);
                        let ready = self.ready();
                        let go = ui
                            .add_enabled(ready, egui::Button::new("→").min_size(size))
                            .on_hover_text(crate::lang::tr("Upload the chosen files to the server"));
                        if go.clicked() {
                            arrow = Some(Side::Local);
                        }
                        ui.add_space(8.0);
                        let back = ui
                            .add_enabled(ready, egui::Button::new("←").min_size(size))
                            .on_hover_text(crate::lang::tr("Download the chosen files"));
                        if back.clicked() {
                            arrow = Some(Side::Remote);
                        }
                    });
                });
                crate::ui::in_rect(ui, right, |ui| {
                    self.show_pane(ui, Side::Remote, &mut commands);
                });
            }
        });
        if let Some(side) = arrow
            && self.prompt.is_none()
        {
            self.copy(side);
        }
        if let Some(cmd) = queue_cmd {
            self.transfer_cmd(cmd);
        }

        if self.prompt.is_none() && self.editor.is_none() {
            for (side, command) in commands {
                self.run(side, command);
            }
        }
        if enabled {
            self.show_prompt(ui.ctx());
            self.show_editor(ui.ctx());
            self.show_sync(ui.ctx());
            self.show_find(ui.ctx());
            self.show_log_window(ui.ctx());
            self.show_bookmarks(ui.ctx());
        }
        event.or_else(|| self.event.take())
    }

    fn rename_local(&mut self, from: &str, name: &str) -> std::io::Result<()> {
        let to = self.local_dir.join(name);
        // `rename` would silently replace another file.
        let same = std::fs::canonicalize(&to).ok() == std::fs::canonicalize(from).ok();
        if to.symlink_metadata().is_ok() && !same {
            return Err(std::io::Error::other("that name is already used"));
        }
        std::fs::rename(from, to)
    }

    /// Carries out the confirmed prompt. `false` keeps it open.
    fn confirm(&mut self, prompt: &Prompt) -> bool {
        let local = match prompt {
            Prompt::NewFolder(side, name) => {
                if !plain_name(name) {
                    return false;
                }
                match side {
                    Side::Local => std::fs::create_dir(self.local_dir.join(name.trim()))
                        .map_err(|e| e.to_string()),
                    Side::Remote => {
                        let path = sftp::join(&self.remote_dir, name.trim());
                        self.send(Request::Mkdir(path));
                        return true;
                    }
                }
            }
            Prompt::Rename { side, from, name } => {
                if !plain_name(name) {
                    return false;
                }
                match side {
                    Side::Local => self
                        .rename_local(from, name.trim())
                        .map_err(|e| e.to_string()),
                    Side::Remote => {
                        let to = sftp::join(&sftp::parent(from), name.trim());
                        self.send(Request::Rename(from.clone(), to));
                        return true;
                    }
                }
            }
            Prompt::Delete(Side::Local, paths) => {
                trash::delete_all(paths).map_err(|e| e.to_string())
            }
            Prompt::Delete(Side::Remote, paths) => {
                self.send(Request::Delete(paths.clone()));
                return true;
            }
            Prompt::Exists { .. } => return true,
            Prompt::Properties {
                paths, mode, info, ..
            } => {
                let owner = (info.new_uid != info.uid || info.new_gid != info.gid)
                    .then_some((info.new_uid, info.new_gid));
                self.send(Request::SetAttrs {
                    paths: paths.clone(),
                    owner,
                    mode: Some(*mode),
                    recursive: info.recursive && info.folder,
                });
                return true;
            }
            Prompt::Sudo { password, retry } => {
                self.event = Some(ViewEvent::Sudo {
                    password: Some(password.clone()),
                    retry: retry.clone(),
                });
                return true;
            }
        };
        self.read_local(self.local_dir.clone());
        if let Err(e) = local {
            self.fail(e);
        }
        true
    }

    /// Sends the transfers whose time has come.
    fn release_due(&mut self, ctx: &egui::Context) {
        if self.scheduled.is_empty() {
            return;
        }
        let now = chrono::Local::now();
        if !self.ready() || self.transfer.as_ref().is_some_and(Transfer::is_running) {
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
            return;
        }
        if let Some(i) = self.scheduled.iter().position(|(due, _)| *due <= now) {
            let (_, request) = self.scheduled.remove(i);
            self.releasing = true;
            self.send(request);
            self.releasing = false;
        }
    }

    fn add_bookmark(&mut self) {
        let dir = self.remote_dir.clone();
        if !dir.is_empty() && !self.bookmarks.contains(&dir) {
            self.bookmarks.push(dir);
            self.bookmarks_changed = true;
        }
    }

    /// Favorite folders of the server: open one, add this folder, remove.
    fn show_bookmarks(&mut self, ctx: &egui::Context) {
        if !self.show_bookmarks {
            return;
        }
        let mut open = true;
        let mut go = None;
        let mut remove = None;
        let mut add = false;
        egui::Window::new(crate::lang::tr("Bookmarks"))
            .open(&mut open)
            .collapsible(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                if ui
                    .button(format!("★ {}", crate::lang::tr("Add this folder")))
                    .on_hover_text(self.remote_dir.as_str())
                    .clicked()
                {
                    add = true;
                }
                ui.separator();
                if self.bookmarks.is_empty() {
                    ui.weak(crate::lang::tr("No bookmarks yet for this server."));
                }
                for (i, path) in self.bookmarks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text(crate::lang::tr("Remove"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        if ui
                            .add(egui::Button::new(path.as_str()).frame(false))
                            .clicked()
                        {
                            go = Some(path.clone());
                        }
                    });
                }
            });
        if add {
            self.add_bookmark();
        }
        if let Some(i) = remove {
            self.bookmarks.remove(i);
            self.bookmarks_changed = true;
        }
        if let Some(path) = go {
            self.list(path);
            open = false;
        }
        self.show_bookmarks = open;
    }

    /// Search by name in the folder on the server.
    fn show_find(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.find.take() else {
            return;
        };
        let mut open = true;
        let mut search = false;
        let mut go = None;
        let dir = self.remote_dir.clone();
        egui::Window::new(crate::lang::tr("Find on the server"))
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.weak(format!("{} {dir}", crate::lang::tr("In")));
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut state.pattern)
                            .hint_text("name or *.log")
                            .desired_width(300.0),
                    );
                    if std::mem::take(&mut state.focus) {
                        edit.request_focus();
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        search = true;
                    }
                    if ui
                        .add_enabled(
                            !state.busy && self.ready() && !state.pattern.trim().is_empty(),
                            egui::Button::new(crate::lang::tr("Find")),
                        )
                        .clicked()
                    {
                        search = true;
                    }
                    if state.busy {
                        ui.spinner();
                    }
                });
                crate::menu::check(
                    ui,
                    &mut state.recursive,
                    crate::lang::tr("Also in the folders under it"),
                );
                if let Some(results) = &state.results {
                    ui.add_space(4.0);
                    ui.label(format!("{} {}", results.len(), crate::lang::tr("found")));
                    if state.cut {
                        ui.colored_label(
                            ORANGE,
                            crate::lang::tr("Only the first ones are shown. Use a longer name."),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (path, folder, size) in results {
                                ui.horizontal(|ui| {
                                    ui.label(if *folder { "📁" } else { "📄" });
                                    if ui
                                        .add(
                                            egui::Button::new(path.as_str())
                                                .frame(false)
                                                .truncate(),
                                        )
                                        .on_hover_text(crate::lang::tr("Go to it"))
                                        .clicked()
                                    {
                                        go = Some((path.clone(), *folder));
                                    }
                                    if !*folder {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| ui.weak(size_text(*size)),
                                        );
                                    }
                                });
                            }
                        });
                }
            });
        if search {
            state.busy = true;
            state.results = None;
            self.send(Request::Find {
                dir: dir.clone(),
                pattern: state.pattern.trim().to_string(),
                recursive: state.recursive,
            });
        }
        if let Some((path, folder)) = go {
            // A folder is opened; a file is shown in the folder it is in.
            self.list(if folder { path } else { sftp::parent(&path) });
        }
        if open {
            self.find = Some(state);
        }
    }

    /// The Compare / Sync window: look at both folders, then make them alike.
    fn show_sync(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.sync.take() else {
            return;
        };
        let (local, remote) = (self.local_dir.clone(), self.remote_dir.clone());
        let mut open = true;
        let mut compare = false;
        let mut run = false;
        egui::Window::new(crate::lang::tr("Compare and Sync"))
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.add(egui::Label::new(format!("{}  ⇄  {}", local.display(), remote)).truncate());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(crate::lang::tr("Direction"));
                    for (d, text) in [
                        (SyncDir::ToServer, "This computer → Server"),
                        (SyncDir::ToLocal, "Server → This computer"),
                        (SyncDir::Both, "Both ways (newer wins)"),
                    ] {
                        ui.selectable_value(&mut state.dir, d, crate::lang::tr(text));
                    }
                });
                crate::menu::check(
                    ui,
                    &mut state.delete,
                    crate::lang::tr("Delete files that are only on the target side"),
                );
                crate::menu::check(
                    ui,
                    &mut state.show_same,
                    crate::lang::tr("Show files that are the same"),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !state.busy && self.ready(),
                            egui::Button::new(crate::lang::tr("Compare")),
                        )
                        .clicked()
                    {
                        compare = true;
                    }
                    if state.busy {
                        ui.spinner();
                        ui.weak(format!(
                            "{} {}",
                            state.counted,
                            crate::lang::tr("files counted")
                        ));
                    }
                });
                if let Some(diffs) = &state.diffs {
                    let only_l = diffs.iter().filter(|d| d.remote.is_none()).count();
                    let only_r = diffs.iter().filter(|d| d.local.is_none()).count();
                    let differ = diffs
                        .iter()
                        .filter(|d| matches!((d.local, d.remote), (Some(l), Some(r)) if l.0 != r.0))
                        .count();
                    let same = diffs.len() - only_l - only_r - differ;
                    ui.add_space(4.0);
                    ui.label(format!(
                        "{} {only_l} · {} {only_r} · {} {differ} · {} {same}",
                        crate::lang::tr("Only here:"),
                        crate::lang::tr("Only on server:"),
                        crate::lang::tr("Differ:"),
                        crate::lang::tr("Same:"),
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let mut shown = 0;
                            for d in diffs {
                                let (mark, color) = match (d.local, d.remote) {
                                    (Some(_), None) => ("only here", ORANGE),
                                    (None, Some(_)) => ("only on server", ORANGE),
                                    (Some(l), Some(r)) if l.0 != r.0 => ("differs", RED),
                                    _ => {
                                        if !state.show_same {
                                            continue;
                                        }
                                        ("same", GREEN)
                                    }
                                };
                                shown += 1;
                                if shown > 2000 {
                                    ui.weak("…");
                                    break;
                                }
                                ui.horizontal(|ui| {
                                    ui.colored_label(color, crate::lang::tr(mark));
                                    ui.add(egui::Label::new(&d.rel).truncate());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let size = |s: Option<(u64, i64)>| {
                                                s.map_or("—".to_string(), |s| size_text(s.0))
                                            };
                                            ui.weak(format!(
                                                "{} | {}",
                                                size(d.local),
                                                size(d.remote)
                                            ));
                                        },
                                    );
                                });
                            }
                        });
                    let ops = sync_plan(diffs, state.dir, state.delete);
                    let moves = ops
                        .iter()
                        .filter(|o| matches!(o.kind, SyncKind::Upload | SyncKind::Download))
                        .count();
                    let removes = ops.len() - moves;
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{moves} {} · {removes} {}",
                            crate::lang::tr("to copy"),
                            crate::lang::tr("to delete")
                        ));
                        if ui
                            .add_enabled(
                                !ops.is_empty() && self.ready(),
                                egui::Button::new(
                                    egui::RichText::new(crate::lang::tr("Sync now"))
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(crate::menu::accent()),
                            )
                            .clicked()
                        {
                            run = true;
                        }
                    });
                }
            });
        if compare {
            state.busy = true;
            state.counted = 0;
            state.diffs = None;
            self.send(Request::Compare {
                local: local.clone(),
                remote: remote.clone(),
            });
        }
        if run && let Some(diffs) = &state.diffs {
            let ops = sync_plan(diffs, state.dir, state.delete);
            let (up, rest): (Vec<SyncOp>, Vec<SyncOp>) =
                ops.into_iter().partition(|o| o.kind == SyncKind::Upload);
            let mut requests: Vec<Request> = [up, rest]
                .into_iter()
                .filter(|ops| !ops.is_empty())
                .map(|ops| Request::Sync {
                    local: local.clone(),
                    remote: remote.clone(),
                    ops,
                })
                .collect();
            if !requests.is_empty() {
                let first = requests.remove(0);
                self.sync_queue = requests;
                state.diffs = None;
                open = false;
                self.send(first);
            }
        }
        if open {
            self.sync = Some(state);
        }
    }

    /// A file is there already: both are shown with size and date, and the
    /// rules for the rest of the files can be set.
    fn show_exists(&mut self, ctx: &egui::Context, mut prompt: Prompt) {
        let Prompt::Exists {
            conflict,
            rules,
            all,
        } = &mut prompt
        else {
            return;
        };
        let (source, target) = conflict.source_target();
        let can_resume = target.0 > 0 && target.0 < source.0;
        let mut choice = None;
        let warn = ctx.global_style().visuals.warn_fg_color;
        let green = egui::Color32::from_rgb(0x3f, 0xb9, 0x50);
        let red = RED;
        let upload = conflict.upload;
        let modal = egui::Modal::new(egui::Id::unique("sftp overwrite")).frame(crate::ui::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(crate::lang::tr("File exists"));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&conflict.name).size(18.0).strong());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{}: {}",
                        crate::lang::tr("Target"),
                        conflict.target
                    ))
                    .small()
                    .weak(),
                )
                .truncate(),
            );
            ui.add_space(6.0);
            let newer_source = source.1 > target.1;
            let newer_target = target.1 > source.1;
            let sides = [
                (
                    if upload { "SOURCE (local)" } else { "SOURCE (server)" },
                    source,
                    if newer_source { Some(("newer", green)) } else { None },
                ),
                (
                    if upload { "TARGET (server)" } else { "TARGET (local)" },
                    target,
                    if newer_target {
                        Some(("newer", green))
                    } else if target.0 < source.0 {
                        Some(("smaller", warn))
                    } else {
                        None
                    },
                ),
            ];
            ui.columns(2, |cols| {
                for (ui, (title, (size, time), tag)) in cols.iter_mut().zip(sides) {
                    let v = ui.visuals().clone();
                    egui::Frame::new()
                        .fill(v.faint_bg_color)
                        .stroke(egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color))
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(crate::lang::tr(title))
                                    .small()
                                    .strong()
                                    .weak(),
                            );
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(size_text(size)).size(16.0).strong());
                                if let Some((text, color)) = tag {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.colored_label(color, crate::lang::tr(text));
                                        },
                                    );
                                }
                            });
                            ui.weak(date_text(time));
                        });
                }
            });
            if can_resume {
                ui.add_space(4.0);
                egui::Frame::new()
                    .stroke(egui::Stroke::new(1.0, warn.gamma_multiply(0.6)))
                    .fill(warn.gamma_multiply(0.08))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.colored_label(
                            warn,
                            crate::lang::tr(
                                "The target is smaller: it may be a cut-off copy. Resume goes on from it.",
                            ),
                        );
                    });
            }
            ui.add_space(6.0);
            crate::menu::check(ui, all, crate::lang::tr("Apply to all files"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let overwrite = egui::Button::new(egui::RichText::new(crate::lang::tr("Overwrite")).color(red))
                    .fill(red.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0, red.gamma_multiply(0.5)));
                if ui.add(overwrite).clicked() {
                    choice = Some(Choice::Overwrite);
                }
                let skip = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Skip"))
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(crate::menu::accent());
                if ui.add(skip).clicked() {
                    choice = Some(Choice::Skip);
                }
                if ui
                    .add_enabled(
                        can_resume,
                        egui::Button::new(crate::lang::tr("Resume")),
                    )
                    .on_hover_text(crate::lang::tr(
                        "Goes on from where the copy stopped; starts again if the end does not match.",
                    ))
                    .clicked()
                {
                    choice = Some(Choice::Resume);
                }
                if crate::ui::primary(ui, crate::lang::tr("Rename")).clicked() {
                    choice = Some(Choice::Rename);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::ui::danger(ui, crate::lang::tr("Abort")).clicked() {
                        choice = Some(Choice::Abort);
                    }
                });
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(Choice::Abort);
        }
        let Some(choice) = choice else {
            self.prompt = Some(prompt);
            return;
        };
        let mut rules = *rules;
        if *all {
            rules = rules.apply_to_all(conflict, choice);
        }
        if let Some(c) = &self.connection {
            c.answer(Answer { choice, rules });
        }
    }

    fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        if matches!(prompt, Prompt::Exists { .. }) {
            self.show_exists(ctx, prompt);
            return;
        }
        let mut keep = true;
        let mut accepted = false;
        let modal = egui::Modal::new(egui::Id::unique("sftp prompt"))
            .frame(crate::ui::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                let names = |ui: &mut egui::Ui, names: &[String]| {
                    egui::ScrollArea::vertical()
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for name in names {
                                ui.monospace(name);
                            }
                        });
                };
                let mut typed = false;
                let ok_label = match &mut prompt {
                    Prompt::NewFolder(side, name) => {
                        ui.label(match side {
                            Side::Local => "Name of the new folder on this computer",
                            Side::Remote => "Name of the new folder on the server",
                        });
                        ui.text_edit_singleline(name).request_focus();
                        typed = true;
                        "Create"
                    }
                    Prompt::Rename { name, .. } => {
                        ui.label(crate::lang::tr("New name"));
                        ui.text_edit_singleline(name).request_focus();
                        typed = true;
                        "Rename"
                    }
                    Prompt::Delete(Side::Local, paths) => {
                        ui.label(format!("Move {} item(s) to the recycle bin?", paths.len()));
                        names(ui, paths);
                        "Move to Recycle Bin"
                    }
                    Prompt::Delete(Side::Remote, paths) => {
                        ui.label(format!(
                            "Delete {} item(s) on the server? Folders go with everything \
                         in them. This cannot be undone.",
                            paths.len()
                        ));
                        names(ui, paths);
                        "Delete"
                    }
                    // Shown by `show_overwrite`.
                    Prompt::Exists { .. } => "Overwrite",
                    Prompt::Properties {
                        paths,
                        mode,
                        octal,
                        info,
                    } => {
                        ui.strong(
                            paths
                                .first()
                                .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
                                .unwrap_or_default(),
                        );
                        if paths.len() > 1 {
                            ui.weak(format!("{} item(s)", paths.len()));
                        }
                        egui::Grid::new("prop info").num_columns(2).show(ui, |ui| {
                            ui.weak(crate::lang::tr("Type"));
                            ui.label(crate::lang::tr(if info.folder { "Folder" } else { "File" }));
                            ui.end_row();
                            ui.weak(crate::lang::tr("Path"));
                            ui.label(info.path.as_str());
                            ui.end_row();
                            ui.weak(crate::lang::tr("Size"));
                            match info.usage {
                                Some((bytes, files, dirs)) if info.folder => {
                                    ui.label(format!(
                                        "{} ({files} files, {dirs} folders, recursive)",
                                        size_text(bytes)
                                    ));
                                }
                                Some((bytes, ..)) => {
                                    ui.label(size_text(bytes));
                                }
                                None => {
                                    ui.weak(crate::lang::tr("counting…"));
                                }
                            }
                            ui.end_row();
                            ui.weak(crate::lang::tr("Modified"));
                            ui.label(
                                chrono::DateTime::from_timestamp(info.modified, 0)
                                    .map(|t| {
                                        t.with_timezone(&chrono::Local)
                                            .format("%Y-%m-%d %H:%M")
                                            .to_string()
                                    })
                                    .unwrap_or_default(),
                            );
                            ui.end_row();
                            ui.weak(crate::lang::tr("Owner"));
                            id_field(ui, "prop owner", &info.users, &mut info.new_uid);
                            ui.end_row();
                            ui.weak(crate::lang::tr("Group"));
                            id_field(ui, "prop group", &info.groups, &mut info.new_gid);
                            ui.end_row();
                        });
                        ui.add_space(4.0);
                        ui.weak(crate::lang::tr("ACCESS"));
                        let before = *mode;
                        egui::Grid::new("rights").num_columns(4).show(ui, |ui| {
                            ui.label("");
                            for what in ["Read", "Write", "Execute"] {
                                ui.weak(what);
                            }
                            ui.end_row();
                            for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                                ui.label(who);
                                for bit in [4, 2, 1] {
                                    let bit = bit << shift;
                                    let mut on = *mode & bit != 0;
                                    if ui.checkbox(&mut on, "").changed() {
                                        *mode ^= bit;
                                    }
                                }
                                ui.end_row();
                            }
                        });
                        if *mode != before {
                            *octal = format!("{mode:04o}");
                        }
                        ui.horizontal(|ui| {
                            ui.label(crate::lang::tr("Octal"));
                            let field = egui::TextEdit::singleline(octal).desired_width(60.0);
                            if ui.add(field).changed()
                                && let Ok(value) = u32::from_str_radix(octal, 8)
                                && value <= 0o7777
                            {
                                *mode = value;
                            }
                            if info.folder {
                                ui.checkbox(
                                    &mut info.recursive,
                                    crate::lang::tr("Apply recursively"),
                                );
                            }
                        });
                        "Apply"
                    }
                    Prompt::Sudo { password, retry } => {
                        ui.label(if retry.is_some() {
                            "The server refused this. Serve the files through sudo (as root) \
                         and try again?"
                        } else {
                            "Serve the files through sudo (as root) from now on?"
                        });
                        ui.add_space(4.0);
                        ui.label(crate::lang::tr(
                            "Password of sudo (leave empty if it needs none)",
                        ));
                        ui.add(
                            egui::TextEdit::singleline(&mut **password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        )
                        .request_focus();
                        ui.weak(crate::lang::tr(
                            "It stays in memory and goes only to this server.",
                        ));
                        typed = true;
                        "Use sudo"
                    }
                };
                ui.horizontal(|ui| {
                    // Enter never confirms a deletion or an overwrite.
                    let enter = typed && ui.input(|i| i.key_pressed(Key::Enter));
                    accepted = ui.button(ok_label).clicked() || enter;
                    if ui.button(crate::lang::tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
        if accepted && self.confirm(&prompt) {
            return;
        }
        // `confirm` may have failed; Escape and Cancel close the prompt.
        if keep && !modal.should_close() {
            self.prompt = Some(prompt);
        }
    }
}

/// What the menu of files may offer.
struct FileMenu {
    remote: bool,
    folder: bool,
    /// The side can be used now.
    usable: bool,
    /// A copy to the other side can start.
    ready: bool,
    /// Exactly one item is chosen.
    one: bool,
    any: bool,
    /// Bytes of a cut-off copy on the other side, to go on from.
    resume: Option<u64>,
}

/// The entries of the Files menu and of the right-click menu of a file or
/// a folder, in sections: Transfer, Open, Change.
fn file_menu(ui: &mut egui::Ui, menu: &mut Option<Command>, m: FileMenu) {
    let copy = if m.remote { "Download" } else { "Upload" };
    let main = |ui: &mut egui::Ui, key: &str, text: &str, keys: &str, enabled: bool| {
        crate::menu::Item::new(key, crate::lang::tr(text))
            .enabled(enabled)
            .keys(keys)
            .main()
            .show(ui)
            .clicked()
    };
    if m.folder {
        if crate::menu::Item::new("Open", crate::lang::tr("Open"))
            .enabled(m.usable)
            .keys("Enter")
            .show(ui)
            .clicked()
        {
            *menu = Some(Command::Open(String::new()));
        }
        if main(ui, copy, copy, "F5", m.ready) {
            *menu = Some(Command::Copy);
        }
    } else {
        crate::menu::section(ui, "Transfer");
        if main(ui, copy, copy, "F5", m.ready) {
            *menu = Some(Command::Copy);
        }
        if let Some(done) = m.resume
            && crate::menu::Item::new(
                "Resume",
                format!(
                    "{} {copy} ({} done)",
                    crate::lang::tr("Resume"),
                    size_text(done)
                ),
            )
            .enabled(m.ready)
            .show(ui)
            .clicked()
        {
            *menu = Some(Command::CopyResume);
        }
        crate::menu::separator(ui);
        crate::menu::section(ui, "Open");
        if item(ui, "View", "F3", m.usable && m.one) {
            *menu = Some(Command::View);
        }
        if item(ui, "Edit", "F4", m.usable && m.one) {
            *menu = Some(Command::Edit);
        }
        if item(ui, "Edit in built-in editor", "", m.usable && m.one) {
            *menu = Some(Command::EditBuiltin);
        }
        if item(ui, "Open with…", "", m.usable && m.any) {
            *menu = Some(Command::OpenWith);
        }
    }
    crate::menu::separator(ui);
    if !m.folder {
        crate::menu::section(ui, "Change");
    }
    if item(ui, "Rename", "F2", m.usable && m.one) {
        *menu = Some(Command::Rename);
    }
    if item(ui, "New Folder", "F7", m.usable) {
        *menu = Some(Command::NewFolder);
    }
    if m.remote && item(ui, "Change Owner / Permissions…", "F9", m.ready && m.any) {
        *menu = Some(Command::Properties);
    }
    if crate::menu::Item::new("Delete", crate::lang::tr("Delete"))
        .enabled(m.usable && m.any)
        .keys("F8")
        .danger()
        .show(ui)
        .clicked()
    {
        *menu = Some(Command::Delete);
    }
    crate::menu::separator(ui);
    crate::menu::section(ui, "Mark");
    if item(ui, "Select All", "Ctrl+A", m.usable) {
        *menu = Some(Command::SelectAll);
    }
    if item(ui, "Invert Selection", "", m.usable) {
        *menu = Some(Command::Invert);
    }
    if item(ui, "Clear Selection", "", m.any) {
        *menu = Some(Command::Clear);
    }
    crate::menu::separator(ui);
    if item(ui, "Open Terminal", "Ctrl+T", true) {
        *menu = Some(Command::Terminal);
    }
}

/// A click in the Transfers panel.
enum TransferCmd {
    Pause,
    Cancel,
    /// A speed limit was chosen (KB/s, 0 = none).
    Limit(u32),
    /// The time window of the speed graph, in minutes.
    GraphMinutes(u32),
    /// Shows or hides the speed graph.
    Graph,
    SkipFile,
    Fold,
    /// Put the summary away.
    Close,
    History,
    /// Hide the Transfers & Queue panel.
    HidePanel,
    /// Open or close the details (graph, limits) of the panel.
    Details,
    /// Empty the line of copies that wait.
    ClearQueue,
    /// Move these again: resume what was cut off, or try a failed one again.
    Again(Vec<(bool, PathBuf, String)>),
    /// The same, with the files served through sudo.
    Sudo(Vec<(bool, PathBuf, String)>),
    /// Drop these from the list of files to resume.
    Forget(Vec<(bool, PathBuf, String)>),
    /// The list of files that did not get through, as text.
    CopyList(String),
    SaveList(String),
}

const GREEN: egui::Color32 = egui::Color32::from_rgb(0x3f, 0xb9, 0x50);
const RED: egui::Color32 = egui::Color32::from_rgb(0xe5, 0x48, 0x4d);
const ORANGE: egui::Color32 = egui::Color32::from_rgb(0xf0, 0xa0, 0x30);

/// A rounded card with the accent line on top.
fn card<R>(
    ui: &mut egui::Ui,
    fill: Option<egui::Color32>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let v = ui.visuals().clone();
    let inner = egui::Frame::new()
        .fill(fill.unwrap_or(v.faint_bg_color))
        .stroke(egui::Stroke::new(
            1.0,
            v.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    inner.inner
}

/// The speed of the chosen time window as an area under a line. Returns a
/// new window (minutes) when one is picked.
fn speed_graph(ui: &mut egui::Ui, t: &Transfer) -> Option<u32> {
    let minutes = crate::files::session::graph_minutes();
    let window = minutes as f32 * 60.0;
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!(
                "{} ({minutes} min)",
                crate::lang::tr("SPEED HISTORY")
            ))
            .small()
            .strong()
            .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::ComboBox::from_id_salt("graph window")
                .selected_text(format!("{minutes} min"))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for m in [1u32, 5, 15, 30, 60] {
                        if ui
                            .selectable_label(minutes == m, format!("{m} min"))
                            .clicked()
                        {
                            picked = Some(m);
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(crate::lang::tr("Custom"));
                        let mut m = minutes;
                        if ui
                            .add(egui::DragValue::new(&mut m).range(1..=720).suffix(" min"))
                            .changed()
                        {
                            picked = Some(m);
                        }
                    });
                });
            ui.weak(
                egui::RichText::new(format!(
                    "{}: {}/s   {}: {}/s",
                    crate::lang::tr("Avg"),
                    size_text(t.average() as u64),
                    crate::lang::tr("Current"),
                    size_text(t.speed as u64)
                ))
                .small(),
            );
        });
    });
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, ui.visuals().extreme_bg_color);
    let top = t.samples.iter().map(|s| s.1).fold(1.0f32, f32::max);
    // A round number above the highest point.
    let magnitude = 10f32.powf(top.log10().floor());
    let ceiling = [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|c| *c >= top)
        .unwrap_or(top);
    let plot = rect.shrink2(egui::vec2(8.0, 6.0));
    let now = t.started.elapsed().as_secs_f32();
    let step = (t.samples.len() / 600).max(1);
    let points: Vec<egui::Pos2> = t
        .samples
        .iter()
        .step_by(step)
        .map(|(at, speed)| {
            egui::pos2(
                plot.left() + ((at - (now - window)) / window).clamp(0.0, 1.0) * plot.width(),
                plot.bottom() - (speed / ceiling).clamp(0.0, 1.0) * plot.height(),
            )
        })
        .collect();
    let mut mesh = egui::Mesh::default();
    for pair in points.windows(2) {
        let base = mesh.vertices.len() as u32;
        let fill = crate::menu::teal().gamma_multiply(0.18);
        mesh.colored_vertex(pair[0], fill);
        mesh.colored_vertex(pair[1], fill);
        mesh.colored_vertex(egui::pos2(pair[1].x, plot.bottom()), fill);
        mesh.colored_vertex(egui::pos2(pair[0].x, plot.bottom()), fill);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(egui::Shape::mesh(mesh));
    if points.len() > 1 {
        painter.add(egui::Shape::line(
            points,
            egui::Stroke::new(2.0, crate::menu::teal()),
        ));
    }
    painter.text(
        rect.left_top() + egui::vec2(10.0, 4.0),
        egui::Align2::LEFT_TOP,
        format!("{}/s", size_text(ceiling as u64)),
        egui::TextStyle::Small.resolve(ui.style()),
        ui.visuals().weak_text_color(),
    );
    for (text, align, x) in [
        (
            format!("-{minutes}m"),
            egui::Align2::LEFT_BOTTOM,
            rect.left() + 10.0,
        ),
        (
            crate::lang::tr("Now"),
            egui::Align2::RIGHT_BOTTOM,
            rect.right() - 10.0,
        ),
    ] {
        painter.text(
            egui::pos2(x, rect.bottom() - 3.0),
            align,
            text,
            egui::TextStyle::Small.resolve(ui.style()),
            ui.visuals().weak_text_color(),
        );
    }
    picked
}

/// The folded Transfers panel: a line when nothing moves, a few lines with
/// the running files when something does; Details opens the full panel.
fn queue_compact(
    ui: &mut egui::Ui,
    t: Option<&Transfer>,
    waiting: &[(bool, Row)],
    archive: &[(bool, Row)],
) -> Option<TransferCmd> {
    let mut cmd = None;
    let live = t.filter(|t| t.is_running());
    let rows: Vec<&Row> = live
        .map(|t| t.rows.iter().filter(|r| !r.child).collect())
        .unwrap_or_default();
    let running: Vec<&&Row> = rows.iter().filter(|r| r.state == State::Running).collect();
    let queued = rows.iter().filter(|r| r.state == State::Queued).count() + waiting.len();
    let paused = live.is_some_and(|t| t.paused);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::lang::tr("Transfers")).strong());
        let summary = if live.is_none() && waiting.is_empty() {
            let failed = archive
                .iter()
                .filter(|(_, r)| matches!(r.state, State::Failed | State::Interrupted | State::Skipped))
                .count();
            let done = archive
                .iter()
                .filter(|(_, r)| matches!(r.state, State::Done | State::Kept))
                .count();
            if done + failed == 0 {
                crate::lang::tr("No transfers")
            } else {
                format!("{done} {} · {failed} {}", crate::lang::tr("completed"), crate::lang::tr("failed"))
            }
        } else {
            let active = usize::from(live.is_some() && !paused);
            let mut text = format!("{active} {}", crate::lang::tr("active"));
            if paused {
                text += &format!(" · 1 {}", crate::lang::tr("paused"));
            }
            if queued > 0 {
                text += &format!(" · {queued} {}", crate::lang::tr("queued"));
            }
            text
        };
        ui.weak(summary);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::ui::icon_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Hide the panel")).clicked() {
                cmd = Some(TransferCmd::HidePanel);
            }
            if crate::ui::triangle_text(
                ui,
                crate::ui::Tri::Up,
                egui::RichText::new(crate::lang::tr("Details")),
                ui.visuals().text_color(),
            )
            .clicked()
            {
                cmd = Some(TransferCmd::Details);
            }
        });
    });
    let Some(live) = live else {
        return cmd;
    };
    for row in running.iter().take(3) {
        let fraction = if row.folder { live.fraction() } else { row.fraction() };
        let counting = live.counting.is_some() && row.folder;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            crate::ui::triangle(
                ui,
                if live.upload { crate::ui::Tri::Up } else { crate::ui::Tri::Down },
                crate::menu::teal(),
            );
            ui.allocate_ui(egui::vec2(190.0, 20.0), |ui| {
                ui.set_width(190.0);
                ui.add(egui::Label::new(egui::RichText::new(&row.name).strong()).truncate());
            });
            let right_w = if paused { 250.0 } else { 190.0 };
            let bar_w = (ui.available_width() - right_w).max(60.0);
            ui.allocate_ui(egui::vec2(bar_w, 20.0), |ui| {
                ui.set_width(bar_w);
                ui.add_space(4.0);
                let color = if paused { ORANGE } else { crate::menu::accent() };
                if counting {
                    counting_bar(ui, live);
                } else {
                    big_bar_colored(ui, fraction, 8.0, color);
                }
            });
            let text = if counting {
                crate::lang::tr("counting…")
            } else if paused {
                format!("{} · {:.0}%", crate::lang::tr("Paused"), fraction * 100.0)
            } else {
                format!("{:.0}% · {}/s", fraction * 100.0, size_text(live.speed as u64))
            };
            if paused {
                ui.colored_label(ORANGE, text);
                if crate::ui::icon_text_button(ui, crate::ui::Glyph::Play, &crate::lang::tr("Resume"), false).clicked() {
                    cmd = Some(TransferCmd::Pause);
                }
                if crate::ui::icon_text_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Cancel"), true).clicked() {
                    cmd = Some(TransferCmd::Cancel);
                }
            } else {
                ui.weak(text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::ui::icon_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Cancel")).clicked() {
                        cmd = Some(TransferCmd::Cancel);
                    }
                    if crate::ui::icon_button(ui, crate::ui::Glyph::Pause, &crate::lang::tr("Pause")).clicked() {
                        cmd = Some(TransferCmd::Pause);
                    }
                });
            }
        });
    }
    // Before the first file starts (counting) or between files.
    if running.is_empty() {
        if let Some(row) = rows.iter().find(|r| r.state == State::Queued) {
            ui.horizontal(|ui| {
                ui.weak(format!("{}: {}", crate::lang::tr("Preparing"), row.name));
                if live.counting.is_some() {
                    ui.weak(crate::lang::tr("counting…"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::ui::icon_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Cancel")).clicked() {
                        cmd = Some(TransferCmd::Cancel);
                    }
                });
            });
        }
    }
    cmd
}

/// The "Transfers & Queue" panel: the files of the tabs Queued, In Progress,
/// Completed and Failed, the speed limit, the speed graph and the progress.
fn queue_panel(
    ui: &mut egui::Ui,
    t: Option<&Transfer>,
    waiting: &[(bool, Row)],
    archive: &[(bool, Row)],
    tab: &mut u8,
    last_limit: u32,
) -> Option<TransferCmd> {
    let mut cmd = None;
    let live = t.filter(|t| t.is_running());
    let up = live.is_some_and(|t| t.upload);
    let now: Vec<&Row> = live
        .map(|t| t.rows.iter().filter(|r| !r.child).collect())
        .unwrap_or_default();
    let of = |states: &[State], from: &[&Row]| -> Vec<(bool, Row)> {
        from.iter()
            .filter(|r| states.contains(&r.state))
            .map(|r| (up, (*r).clone()))
            .collect()
    };
    let old = |states: &[State]| -> Vec<(bool, Row)> {
        archive
            .iter()
            .rev()
            .filter(|(_, r)| states.contains(&r.state))
            .cloned()
            .collect()
    };
    let mut queued = of(&[State::Queued], &now);
    let mut running = of(&[State::Running], &now);
    // Before the first file starts (the folders are being counted) the
    // first line counts as the one that goes.
    if running.is_empty() && !queued.is_empty() {
        running.push(queued.remove(0));
    }
    let lists = [
        queued.into_iter().chain(waiting.iter().cloned()).collect::<Vec<_>>(),
        running,
        old(&[State::Done, State::Kept]),
        old(&[State::Failed, State::Interrupted, State::Skipped]),
    ];
    let names = ["Queued", "In Progress", "Completed", "Failed"];
    let limit_kbps = (crate::files::session::limit() / 1024) as u32;
    let limit_text = |kbps: u32| -> String {
        if kbps == 0 {
            crate::lang::tr("Unlimited")
        } else if kbps >= 1024 && kbps % 1024 == 0 {
            format!("{} MB/s", kbps / 1024)
        } else if kbps >= 1024 {
            format!("{:.1} MB/s", kbps as f64 / 1024.0)
        } else {
            format!("{kbps} KB/s")
        }
    };

    // Title, speed limit and close.
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(crate::lang::tr("Transfers & Queue"))
                .strong()
                .size(15.0),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::ui::icon_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Hide the panel")).clicked() {
                cmd = Some(TransferCmd::HidePanel);
            }
            if crate::ui::triangle_text(
                ui,
                crate::ui::Tri::Down,
                egui::RichText::new(crate::lang::tr("Details")),
                ui.visuals().text_color(),
            )
            .clicked()
            {
                cmd = Some(TransferCmd::Details);
            }
            let mut mb = if limit_kbps > 0 { limit_kbps } else { last_limit } as f64 / 1024.0;
            if ui
                .add(
                    egui::Slider::new(&mut mb, 0.01..=100.0)
                        .logarithmic(true)
                        .max_decimals(1)
                        .suffix(" MB/s"),
                )
                .changed()
            {
                let kbps = ((mb * 1024.0) as u32).max(1);
                if kbps != limit_kbps {
                    cmd = Some(TransferCmd::Limit(kbps));
                }
            }
            ui.weak(crate::lang::tr("Max Speed"));
            ui.weak(crate::lang::tr("or"));
            egui::ComboBox::from_id_salt("queue speed limit")
                .selected_text(limit_text(limit_kbps))
                .width(100.0)
                .show_ui(ui, |ui| {
                    for kbps in [0u32, 256, 512, 1024, 2048, 5 * 1024, 10 * 1024, 20 * 1024, 50 * 1024] {
                        if ui
                            .selectable_label(limit_kbps == kbps, limit_text(kbps))
                            .clicked()
                        {
                            cmd = Some(TransferCmd::Limit(kbps));
                        }
                    }
                });
            ui.weak(crate::lang::tr("Speed Limit"));
        });
    });

    // Tabs and presets.
    ui.horizontal(|ui| {
        for (i, name) in names.iter().enumerate() {
            let text = format!("{} ({})", crate::lang::tr(name), lists[i].len());
            if ui.selectable_label(*tab as usize == i, text).clicked() {
                *tab = i as u8;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for kbps in [10 * 1024u32, 5 * 1024, 2048, 1024, 0] {
                if ui
                    .selectable_label(limit_kbps == kbps, limit_text(kbps))
                    .clicked()
                {
                    cmd = Some(TransferCmd::Limit(kbps));
                }
            }
            ui.weak(crate::lang::tr("Speed Presets:"));
        });
    });
    ui.separator();

    let width = ui.available_width();
    let height = ui.available_height().max(90.0);
    let gap = ui.spacing().item_spacing.x;
    let free = width - 3.0 * gap;
    let area = ui.available_rect_before_wrap();
    let cell = |x: f32, w: f32| {
        egui::Rect::from_min_size(egui::pos2(x, area.top()), egui::vec2(w, height))
    };
    let c1 = cell(area.left(), free * 0.42);
    let c2 = cell(c1.right() + gap, free * 0.32);
    let c3 = cell(c2.right() + gap, free * 0.26);
    {
        // The files of the chosen tab.
        crate::ui::in_rect(ui, c1, |ui| {
            ui.set_width(free * 0.42);
            let list = &lists[(*tab as usize).min(3)];
            egui::ScrollArea::vertical()
                .id_salt("queue list")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if list.is_empty() {
                        ui.add_space(8.0);
                        ui.weak(crate::lang::tr("Nothing here"));
                    }
                    if *tab == 0 && !waiting.is_empty() && ui.small_button(crate::lang::tr("Clear the line")).clicked() {
                        cmd = Some(TransferCmd::ClearQueue);
                    }
                    for (n, (upload, row)) in list.iter().enumerate() {
                        let verb = crate::lang::tr(if *upload { "Uploading" } else { "Downloading" });
                        let kind = *tab;
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .stroke(egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                match kind {
                                    1 => {
                                        let fraction = if row.folder {
                                            t.map_or(0.0, |t| t.fraction())
                                        } else {
                                            row.fraction()
                                        };
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("{verb}: {}", row.name)).strong(),
                                                )
                                                .truncate(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if crate::ui::icon_button(ui, crate::ui::Glyph::Cross, &crate::lang::tr("Cancel")).clicked() {
                                                        cmd = Some(TransferCmd::Cancel);
                                                    }
                                                    let paused = t.is_some_and(|t| t.paused);
                                                    let (glyph, tip) = if paused {
                                                        (crate::ui::Glyph::Play, "Resume")
                                                    } else {
                                                        (crate::ui::Glyph::Pause, "Pause")
                                                    };
                                                    if crate::ui::icon_button(ui, glyph, &crate::lang::tr(tip)).clicked() {
                                                        cmd = Some(TransferCmd::Pause);
                                                    }
                                                    if !row.folder
                                                        && crate::ui::icon_button(
                                                            ui,
                                                            crate::ui::Glyph::Skip,
                                                            &crate::lang::tr(
                                                                "Leave this file for now and go on with the next one; it can be resumed later",
                                                            ),
                                                        )
                                                        .clicked()
                                                    {
                                                        cmd = Some(TransferCmd::SkipFile);
                                                    }
                                                },
                                            );
                                        });
                                        let counting = t.is_some_and(|t| t.counting.is_some());
                                        match t {
                                            Some(t) if counting => counting_bar(ui, t),
                                            _ => big_bar(ui, fraction, 8.0, true),
                                        }
                                        if let Some(t) = t
                                            && row.folder
                                            && !counting
                                        {
                                            let (done, all) = t.file_counts();
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{} {done} / {all} · {}",
                                                        crate::lang::tr("Files"),
                                                        t.current_name()
                                                    ))
                                                    .small(),
                                                )
                                                .truncate(),
                                            );
                                        }
                                        ui.horizontal(|ui| {
                                            if counting {
                                                ui.weak(egui::RichText::new(crate::lang::tr("counting…")).small());
                                                return;
                                            }
                                            let (have, total) = match t {
                                                Some(t) if row.folder => (t.done_bytes(), t.total_bytes()),
                                                _ => (row.done, row.size.unwrap_or(0)),
                                            };
                                            ui.weak(
                                                egui::RichText::new(format!(
                                                    "{} / {} ({:.0}%)",
                                                    size_text(have),
                                                    size_text(total),
                                                    fraction * 100.0
                                                ))
                                                .small(),
                                            );
                                            if let Some(t) = t {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let eta = t
                                                            .eta()
                                                            .map(|s| format!(" · ETA {}", duration_text(s)))
                                                            .unwrap_or_default();
                                                        let text = if t.paused {
                                                            crate::lang::tr("Paused")
                                                        } else {
                                                            format!("{}/s{eta}", size_text(t.speed as u64))
                                                        };
                                                        ui.weak(egui::RichText::new(text).small());
                                                    },
                                                );
                                            }
                                        });
                                    }
                                    0 => {
                                        let size = row
                                            .size
                                            .map(|s| format!(" ({})", size_text(s)))
                                            .unwrap_or_default();
                                        ui.add(
                                            egui::Label::new(format!(
                                                "{}: {}{size} - {}",
                                                crate::lang::tr("Queued"),
                                                row.name,
                                                crate::lang::tr("Waiting…")
                                            ))
                                            .truncate(),
                                        );
                                    }
                                    2 => {
                                        let took = row.took.map_or(0, |d| d.as_secs());
                                        let what = if row.state == State::Kept {
                                            crate::lang::tr("Same · kept")
                                        } else {
                                            duration_text(took)
                                        };
                                        let what = if row.folder {
                                            format!("{} {} · {what}", row.files_done, crate::lang::tr("files"))
                                        } else {
                                            what
                                        };
                                        ui.add(
                                            egui::Label::new(format!(
                                                "{} · {} · {what}",
                                                row.name,
                                                row.size.map(size_text).unwrap_or_default()
                                            ))
                                            .truncate(),
                                        );
                                    }
                                    _ => {
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!("× {}", row.name)).color(RED),
                                                )
                                                .truncate(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button(crate::lang::tr("Retry")).clicked() {
                                                        cmd = Some(TransferCmd::Again(vec![(
                                                            *upload,
                                                            row.local.clone(),
                                                            row.remote.clone(),
                                                        )]));
                                                    }
                                                },
                                            );
                                        });
                                        let why = if row.error.is_empty() {
                                            format!("{} · {:.0}%", crate::lang::tr("Not finished"), row.fraction() * 100.0)
                                        } else {
                                            row.error.lines().next().unwrap_or_default().to_string()
                                        };
                                        ui.add(egui::Label::new(egui::RichText::new(why).small().weak()).truncate());
                                    }
                                }
                            });
                        let _ = n;
                    }
                });
        });

        // The speed graph.
        crate::ui::in_rect(ui, c2, |ui| {
            ui.set_width(free * 0.32);
            ui.label(
                egui::RichText::new(crate::lang::tr("Visual Progress & Speed Control"))
                    .strong(),
            );
            match t {
                Some(t) => {
                    if let Some(m) = speed_graph(ui, t) {
                        cmd = Some(TransferCmd::GraphMinutes(m));
                    }
                    let of = if limit_kbps > 0 {
                        format!(" {} {}", crate::lang::tr("of"), limit_text(limit_kbps))
                    } else {
                        String::new()
                    };
                    ui.weak(format!("{}/s{of}", size_text(t.speed as u64)));
                }
                None => {
                    ui.weak(crate::lang::tr("No transfer yet"));
                }
            }
        });

        // The ring with the progress, and the limit switch.
        crate::ui::in_rect(ui, c3, |ui| {
            ui.set_width(free * 0.26);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let fraction = t.map_or(0.0, |t| t.fraction());
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(92.0, 92.0), Sense::hover());
                    let painter = ui.painter_at(rect);
                    let center = rect.center();
                    let radius = 38.0;
                    let track = ui.visuals().widgets.noninteractive.bg_stroke.color;
                    painter.circle_stroke(center, radius, egui::Stroke::new(8.0, track));
                    if fraction > 0.0 {
                        let steps = ((fraction * 90.0) as usize).max(2);
                        let points: Vec<egui::Pos2> = (0..=steps)
                            .map(|i| {
                                let angle = -std::f32::consts::FRAC_PI_2
                                    + std::f32::consts::TAU * fraction * i as f32 / steps as f32;
                                center + egui::vec2(angle.cos(), angle.sin()) * radius
                            })
                            .collect();
                        painter.add(egui::Shape::line(
                            points,
                            egui::Stroke::new(8.0, crate::menu::teal()),
                        ));
                    }
                    painter.text(
                        center - egui::vec2(0.0, 6.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{:.0}%", fraction * 100.0),
                        egui::FontId::proportional(17.0),
                        ui.visuals().strong_text_color(),
                    );
                    painter.text(
                        center + egui::vec2(0.0, 12.0),
                        egui::Align2::CENTER_CENTER,
                        crate::lang::tr(if live.is_none() {
                            "Idle"
                        } else if up {
                            "Uploading"
                        } else {
                            "Downloading"
                        }),
                        egui::FontId::proportional(11.0),
                        ui.visuals().weak_text_color(),
                    );
                    let speed = t.filter(|t| t.is_running()).map_or(0, |t| t.speed as u64);
                    ui.label(egui::RichText::new(format!("{}/s", size_text(speed))).strong());
                });
                ui.vertical(|ui| {
                    ui.weak(egui::RichText::new(crate::lang::tr("Transfer speed limit")).small());
                    let mut mb = if limit_kbps > 0 { limit_kbps } else { last_limit } as f64 / 1024.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut mb)
                                .range(0.01..=10_000.0)
                                .speed(0.1)
                                .max_decimals(1)
                                .suffix(" MB/s"),
                        )
                        .changed()
                    {
                        let kbps = ((mb * 1024.0) as u32).max(1);
                if kbps != limit_kbps {
                    cmd = Some(TransferCmd::Limit(kbps));
                }
                    }
                    let mut on = limit_kbps > 0;
                    if crate::ui::switch(ui, &mut on, &crate::lang::tr("Limit Active")).changed() {
                        cmd = Some(TransferCmd::Limit(if on { last_limit.max(1) } else { 0 }));
                    }
                });
            });
        });
    }
    cmd
}

/// A wide progress bar, blue to teal, with moving stripes while it runs.
fn big_bar(ui: &mut egui::Ui, fraction: f32, height: f32, moving: bool) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let painter = ui.painter();
    let radius = egui::CornerRadius::same((height / 2.0) as u8);
    painter.rect_filled(rect, radius, ui.visuals().extreme_bg_color);
    let filled = egui::Rect::from_min_size(
        rect.min,
        egui::vec2(
            (rect.width() * fraction.clamp(0.0, 1.0)).max(height),
            height,
        ),
    );
    if fraction <= 0.0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for (i, (x, color)) in [
        (filled.left(), crate::menu::accent()),
        (filled.right(), crate::menu::teal()),
    ]
    .into_iter()
    .enumerate()
    {
        mesh.colored_vertex(egui::pos2(x, filled.top()), color);
        mesh.colored_vertex(egui::pos2(x, filled.bottom()), color);
        if i == 1 {
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
        }
    }
    let clip = painter
        .clip_rect()
        .intersect(filled.shrink2(egui::vec2(height / 2.0 - 1.0, 0.0)));
    let round = painter.with_clip_rect(clip);
    round.add(egui::Shape::mesh(mesh.clone()));
    // Round ends.
    painter.circle_filled(
        egui::pos2(filled.left() + height / 2.0, filled.center().y),
        height / 2.0,
        crate::menu::accent(),
    );
    painter.circle_filled(
        egui::pos2(filled.right() - height / 2.0, filled.center().y),
        height / 2.0,
        crate::menu::teal(),
    );
    if moving {
        let t = ui.input(|i| i.time) as f32;
        let step = 12.0;
        let shift = (t * 18.0) % step;
        let stripes = painter.with_clip_rect(clip);
        let mut x = filled.left() - height + shift;
        while x < filled.right() {
            stripes.line_segment(
                [
                    egui::pos2(x, filled.bottom()),
                    egui::pos2(x + height, filled.top()),
                ],
                egui::Stroke::new(3.0, egui::Color32::from_white_alpha(28)),
            );
            x += step;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// The mark in front of a line: done, moving, waiting, failed, stopped.
fn state_mark(ui: &mut egui::Ui, state: State) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
    let c = rect.center();
    let painter = ui.painter();
    let weak = ui.visuals().weak_text_color();
    match state {
        State::Kept => {
            painter.circle_filled(c, 8.0, weak.gamma_multiply(0.5));
            let s = egui::Stroke::new(1.8, egui::Color32::WHITE);
            painter.line_segment([c + egui::vec2(-3.5, 0.0), c + egui::vec2(-1.0, 2.8)], s);
            painter.line_segment([c + egui::vec2(-1.0, 2.8), c + egui::vec2(3.8, -2.8)], s);
        }
        State::Done => {
            painter.circle_filled(c, 8.0, GREEN);
            let s = egui::Stroke::new(1.8, egui::Color32::WHITE);
            painter.line_segment([c + egui::vec2(-3.5, 0.0), c + egui::vec2(-1.0, 2.8)], s);
            painter.line_segment([c + egui::vec2(-1.0, 2.8), c + egui::vec2(3.8, -2.8)], s);
        }
        State::Running => {
            let t = ui.input(|i| i.time) as f32 * 5.0;
            let points: Vec<egui::Pos2> = (0..=18)
                .map(|k| {
                    let a = t + k as f32 * 0.28;
                    c + egui::vec2(a.cos(), a.sin()) * 7.0
                })
                .collect();
            painter.add(egui::Shape::line(
                points,
                egui::Stroke::new(2.0, crate::menu::accent()),
            ));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        State::Queued => {
            for k in 0..12 {
                let a = k as f32 * std::f32::consts::TAU / 12.0;
                painter.circle_filled(c + egui::vec2(a.cos(), a.sin()) * 7.0, 0.9, weak);
            }
        }
        State::Failed => {
            painter.circle_filled(c, 8.0, RED);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "!",
                egui::FontId::proportional(12.0),
                egui::Color32::WHITE,
            );
        }
        State::Skipped | State::Interrupted => {
            painter.circle_stroke(c, 7.5, egui::Stroke::new(1.5, ORANGE));
            let s = egui::Stroke::new(2.0, ORANGE);
            painter.line_segment([c + egui::vec2(-2.0, -3.5), c + egui::vec2(-2.0, 3.5)], s);
            painter.line_segment([c + egui::vec2(2.0, -3.5), c + egui::vec2(2.0, 3.5)], s);
        }
    }
}

/// The arrow in a box in front of the file being moved.
fn direction_box(ui: &mut egui::Ui, upload: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), Sense::hover());
    let color = if upload { GREEN } else { crate::menu::accent() };
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, color.gamma_multiply(0.18));
    let c = rect.center();
    let (tip, tail, head) = if upload {
        (c + egui::vec2(0.0, -10.0), c + egui::vec2(0.0, 10.0), 1.0)
    } else {
        (c + egui::vec2(0.0, 10.0), c + egui::vec2(0.0, -10.0), -1.0)
    };
    painter.line_segment(
        [tail, tip + egui::vec2(0.0, 4.0 * head)],
        egui::Stroke::new(4.0, color),
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            tip,
            tip + egui::vec2(-8.0, 8.0 * head),
            tip + egui::vec2(8.0, 8.0 * head),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

/// The upload or download going on: the file now with a big bar, its speed
/// and time left, then each file with its state.
fn transfer_panel(ui: &mut egui::Ui, t: &Transfer) -> Option<TransferCmd> {
    let mut cmd = None;
    let counting = t.counting.is_some();
    card(ui, None, |ui| {
        let top = ui.max_rect();
        let line = egui::Rect::from_min_max(
            egui::pos2(top.left() - 2.0, top.top() - 9.0),
            egui::pos2(top.right() + 2.0, top.top() - 7.0),
        );
        let mut mesh = egui::Mesh::default();
        for (x, color) in [
            (line.left(), crate::menu::accent()),
            (line.right(), crate::menu::teal()),
        ] {
            mesh.colored_vertex(egui::pos2(x, line.top()), color);
            mesh.colored_vertex(egui::pos2(x, line.bottom()), color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));

        // Where from and to.
        ui.horizontal(|ui| {
            crate::menu::section_label(ui, "Transfers");
            let way = crate::lang::tr(if t.upload {
                "uploading to {server}"
            } else {
                "downloading from {server}"
            })
            .replace("{server}", &t.server);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{way}   {} → {}", t.from, t.to))
                        .small()
                        .weak(),
                )
                .truncate(),
            );
        });
        ui.add_space(4.0);

        let mut picked_minutes = None;
        let graph = crate::files::session::graph_open() && !t.folded;
        ui.columns(if graph { 2 } else { 1 }, |cols| {
            if let Some(side) = cols.get_mut(1) {
                picked_minutes = speed_graph(side, t);
            }
            let ui = &mut cols[0];
            // The whole transfer: files, bytes, speed, time left, and the buttons.
            ui.label(
                egui::RichText::new(crate::lang::tr("OVERALL"))
                    .small()
                    .strong()
                    .weak(),
            );
            ui.horizontal(|ui| {
                let (done, all) = (t.over, t.total_files());
                let files = match all {
                    Some(all) => format!("{} / {all}", t.over.min(all)),
                    None => format!("{done} / {}", crate::lang::tr("counting…")),
                };
                ui.label(
                    egui::RichText::new(format!("{} {files}", crate::lang::tr("Files")))
                        .size(15.0)
                        .strong(),
                );
                ui.add_space(24.0);
                let bytes = if counting {
                    format!(
                        "{} / {}",
                        size_text(t.done_bytes()),
                        crate::lang::tr("counting…")
                    )
                } else {
                    format!(
                        "{} / {}",
                        size_text(t.done_bytes()),
                        size_text(t.total_bytes())
                    )
                };
                ui.label(bytes);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let graph_label = if crate::files::session::graph_open() {
                        "📈 Hide graph"
                    } else {
                        "📈 Speed graph"
                    };
                    if ui.button(crate::lang::tr(graph_label)).clicked() {
                        cmd = Some(TransferCmd::Graph);
                    }
                    let fold = if t.folded { "▲ Show" } else { "▼ Hide" };
                    if ui.button(crate::lang::tr(fold)).clicked() {
                        cmd = Some(TransferCmd::Fold);
                    }
                    let cancel = egui::Button::new(
                        egui::RichText::new(format!("× {}", crate::lang::tr("Cancel"))).color(RED),
                    )
                    .fill(RED.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0, RED.gamma_multiply(0.5)));
                    if ui
                        .add(cancel)
                        .on_hover_text(crate::lang::tr(
                            "What is not through yet is kept, to resume later",
                        ))
                        .clicked()
                    {
                        cmd = Some(TransferCmd::Cancel);
                    }
                    let pause = if t.paused { "▶ Resume" } else { "⏸ Pause" };
                    if ui.button(crate::lang::tr(pause)).clicked() {
                        cmd = Some(TransferCmd::Pause);
                    }
                    let speed = if t.paused {
                        crate::lang::tr("Paused")
                    } else if t.speed >= 1.0 {
                        let mut text = format!("{}/s", size_text(t.speed as u64));
                        if let Some(eta) = t.eta() {
                            text +=
                                &format!(" · ~{} {}", duration_text(eta), crate::lang::tr("left"));
                        }
                        text
                    } else {
                        "…".into()
                    };
                    ui.weak(speed);
                });
            });
            if counting {
                counting_bar(ui, t);
            } else {
                big_bar(ui, t.fraction(), 10.0, !t.paused);
            }
            ui.horizontal(|ui| {
                ui.weak(
                    egui::RichText::new(format!("{} {}", crate::lang::tr("Started"), t.started_at))
                        .small(),
                );
                if t.kept > 0 {
                    ui.weak(
                        egui::RichText::new(format!(
                            "· {} {}",
                            t.kept,
                            crate::lang::tr("identical, kept")
                        ))
                        .small(),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(egui::RichText::new(format!("{:.0}%", t.fraction() * 100.0)).small());
                    let now = crate::files::session::limit() / 1024;
                    let label = |kbps: u64| {
                        if kbps == 0 {
                            crate::lang::tr("Unlimited")
                        } else if kbps >= 1024 && kbps % 1024 == 0 {
                            format!("{} MB/s", kbps / 1024)
                        } else if kbps >= 1024 {
                            format!("{:.1} MB/s", kbps as f64 / 1024.0)
                        } else {
                            format!("{kbps} KB/s")
                        }
                    };
                    egui::ComboBox::from_id_salt("panel speed limit")
                        .selected_text(label(now))
                        .show_ui(ui, |ui| {
                            for kbps in [
                                0u64,
                                256,
                                512,
                                1024,
                                5 * 1024,
                                10 * 1024,
                                20 * 1024,
                                50 * 1024,
                            ] {
                                if ui.selectable_label(now == kbps, label(kbps)).clicked() {
                                    cmd = Some(TransferCmd::Limit(kbps as u32));
                                }
                            }
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(crate::lang::tr("Custom"));
                                let mut mb = now as f64 / 1024.0;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut mb)
                                            .range(0.0..=10_000.0)
                                            .speed(0.1)
                                            .max_decimals(2)
                                            .suffix(" MB/s"),
                                    )
                                    .changed()
                                {
                                    cmd = Some(TransferCmd::Limit((mb * 1024.0) as u32));
                                }
                            });
                        });
                    ui.weak(
                        egui::RichText::new(format!("⚡ {}", crate::lang::tr("Speed limit")))
                            .small(),
                    );
                });
            });
        });
        if let Some(m) = picked_minutes {
            cmd = Some(TransferCmd::GraphMinutes(m));
        }

        if t.folded {
            return;
        }
        ui.separator();
        // The file being moved now.
        ui.label(
            egui::RichText::new(crate::lang::tr("CURRENT FILE"))
                .small()
                .strong()
                .weak(),
        );
        let (file_done, file_size) = t.current_file().unwrap_or((0, 0));
        let file_fraction = if file_size == 0 {
            0.0
        } else {
            (file_done as f64 / file_size as f64).clamp(0.0, 1.0) as f32
        };
        ui.horizontal(|ui| {
            direction_box(ui, t.upload);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(t.current_name()).strong()).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(crate::lang::tr("Skip"))
                            .on_hover_text(crate::lang::tr(
                                "Leave this file for now and go on with the next one; it can be resumed later",
                            ))
                            .clicked()
                        {
                            cmd = Some(TransferCmd::SkipFile);
                        }
                        if t.current_file().is_some() {
                            ui.weak(format!(
                                "{} · {:.0}% · {}",
                                size_text(file_size),
                                file_fraction * 100.0,
                                if t.speed >= 1.0 {
                                    format!("{}/s", size_text(t.speed as u64))
                                } else {
                                    "…".into()
                                }
                            ));
                        }
                    });
                });
                big_bar_colored(ui, file_fraction, 8.0, GREEN);
            });
        });
        ui.add_space(2.0);
        // The next files and the errors.
        ui.horizontal(|ui| {
            let next: Vec<&String> = t.next_names(3).collect();
            if !next.is_empty() {
                let more = t
                    .total_files()
                    .map_or(0, |all| all.saturating_sub(t.over + 1 + next.len()));
                let mut text = format!(
                    "{}  {}",
                    crate::lang::tr("Next:"),
                    next.iter()
                        .map(|n| n.rsplit('/').next().unwrap_or(n))
                        .collect::<Vec<_>>()
                        .join("  ·  ")
                );
                if more > 0 {
                    text += &format!("  · +{more}");
                }
                ui.add(egui::Label::new(egui::RichText::new(text).small().weak()).truncate());
            }
            let errors = t.errors();
            if errors > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!(
                            "⚠ {errors} {}",
                            crate::lang::tr(if errors == 1 { "error" } else { "errors" })
                        ),
                    );
                });
            }
        });
        if t.rows.iter().filter(|r| !r.child).count() > 1 || t.errors() > 0 {
            ui.add_space(4.0);
            cmd = rows_list(ui, t).or(cmd.take());
        }
    });
    cmd
}

/// The bar while the files are counted: a bit that moves to and fro.
fn counting_bar(ui: &mut egui::Ui, _t: &Transfer) {
    let height = 10.0;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 5.0, ui.visuals().extreme_bg_color);
    let time = ui.input(|i| i.time) as f32;
    let phase = (time * 0.8).fract();
    let at = (1.0 - (phase * 2.0 - 1.0).abs()).clamp(0.0, 1.0);
    let width = rect.width() * 0.25;
    let x = rect.left() + (rect.width() - width) * at;
    painter.rect_filled(
        egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(width, height)),
        5.0,
        crate::menu::accent(),
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

/// A plain bar in one color.
fn big_bar_colored(ui: &mut egui::Ui, fraction: f32, height: f32, color: egui::Color32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    let radius = (height / 2.0) as u8;
    painter.rect_filled(rect, radius, ui.visuals().extreme_bg_color);
    if fraction > 0.0 {
        let width = (rect.width() * fraction).max(height);
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(width, height)),
            radius,
            color,
        );
    }
}

/// Each file of a transfer with its state.
fn rows_list(ui: &mut egui::Ui, t: &Transfer) -> Option<TransferCmd> {
    let mut cmd = None;
    egui::ScrollArea::vertical()
        .id_salt("transfer rows")
        .max_height(116.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (n, row) in t.rows.iter().enumerate() {
                let fill = if n % 2 == 1 {
                    ui.visuals().panel_fill.gamma_multiply(0.6)
                } else {
                    egui::Color32::TRANSPARENT
                };
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_width(ui.available_width());
                            if row.child {
                                ui.add_space(14.0);
                            }
                            state_mark(ui, row.state);
                            let mut name = egui::RichText::new(&row.name);
                            if row.state == State::Failed {
                                name = name.color(RED);
                            }
                            let width = ui.available_width();
                            let left = egui::Layout::left_to_right(egui::Align::Center);
                            ui.allocate_ui_with_layout(egui::vec2(width * 0.42, 20.0), left, |ui| {
                                ui.set_width(width * 0.42);
                                ui.add(egui::Label::new(name).truncate());
                            });
                            let size = row.size.map(size_text).unwrap_or_default();
                            let right = egui::Layout::right_to_left(egui::Align::Center);
                            ui.allocate_ui_with_layout(egui::vec2(80.0, 20.0), right, |ui| {
                                ui.set_width(80.0);
                                ui.weak(size);
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let item = vec![(t.upload, row.local.clone(), row.remote.clone())];
                                match row.state {
                                    State::Kept => {
                                        ui.weak(crate::lang::tr("Same · kept"));
                                    }
                                    State::Done => {
                                        let took = row.took.map_or(0, |d| d.as_secs());
                                        let what = if row.folder {
                                            format!("{} {}", row.files_done, crate::lang::tr("files"))
                                        } else {
                                            crate::lang::tr("Done")
                                        };
                                        ui.weak(format!("{what} · {}", duration_text(took)));
                                    }
                                    State::Running => {
                                        if ui
                                            .small_button(crate::lang::tr("Skip"))
                                            .on_hover_text(crate::lang::tr(
                                                "Leave this file for now and go on with the next one; it can be resumed later",
                                            ))
                                            .clicked()
                                        {
                                            cmd = Some(TransferCmd::SkipFile);
                                        }
                                        if row.folder {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&row.current).small().weak(),
                                                )
                                                .truncate(),
                                            );
                                        } else {
                                            ui.label(format!("{:.0}%", row.fraction() * 100.0));
                                            ui.add(
                                                egui::ProgressBar::new(row.fraction())
                                                    .desired_width(110.0)
                                                    .desired_height(6.0),
                                            );
                                        }
                                    }
                                    State::Queued => {
                                        ui.weak(crate::lang::tr("Queued"));
                                    }
                                    State::Skipped | State::Interrupted => {
                                        let word = if row.state == State::Skipped {
                                            "Skipped"
                                        } else {
                                            "Interrupted"
                                        };
                                        ui.weak(format!(
                                            "{} · {:.0}%",
                                            crate::lang::tr(word),
                                            row.fraction() * 100.0
                                        ));
                                    }
                                    State::Failed => {
                                        let short = row.error.lines().next().unwrap_or_default();
                                        if denied(&row.error) {
                                            if ui.link(crate::lang::tr("retry with sudo")).clicked() {
                                                cmd = Some(TransferCmd::Sudo(item));
                                            }
                                            ui.weak(format!("{} ·", crate::lang::tr("Permission denied")));
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(short).small().weak(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&row.error);
                                        }
                                    }
                                }
                            });
                        });
                    });
            }
        });
    cmd
}

/// After a transfer: a green card with how it went (orange with errors).
fn summary_card(ui: &mut egui::Ui, t: &Transfer, history: bool) -> Option<TransferCmd> {
    let mut cmd = None;
    let (done, all) = if t.total_files().is_some() {
        t.file_counts()
    } else {
        t.counts()
    };
    let errors = t.errors();
    let left: Vec<(bool, PathBuf, String)> = t
        .rows
        .iter()
        .filter(|r| r.state.resumable() || r.state == State::Failed)
        .map(|r| (t.upload, r.local.clone(), r.remote.clone()))
        .collect();
    let color = if done == all { GREEN } else { ORANGE };
    card(ui, Some(color.gamma_multiply(0.12)), |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 16.0, color);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if done == all { "✔" } else { "!" },
                egui::FontId::proportional(17.0),
                egui::Color32::WHITE,
            );
            ui.vertical(|ui| {
                let verb = if t.upload {
                    "{done} of {all} uploaded"
                } else {
                    "{done} of {all} downloaded"
                };
                let text = crate::lang::tr(verb)
                    .replace("{done}", &done.to_string())
                    .replace("{all}", &all.to_string());
                ui.label(egui::RichText::new(text).strong());
                let mut line = format!(
                    "{} · {} · {} {}/s",
                    size_text(t.done_bytes()),
                    duration_text(t.elapsed().as_secs()),
                    crate::lang::tr("average"),
                    size_text(t.average() as u64),
                );
                if errors > 0 {
                    line += &format!(" · {errors} {}", crate::lang::tr("failed"));
                }
                ui.weak(line);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text(crate::lang::tr("Close")).clicked() {
                    cmd = Some(TransferCmd::Close);
                }
                let label = if history { "Hide history" } else { "History" };
                if ui.button(crate::lang::tr(label)).clicked() {
                    cmd = Some(TransferCmd::History);
                }
                if !left.is_empty()
                    && ui
                        .button(crate::lang::tr("Continue"))
                        .on_hover_text(crate::lang::tr(
                            "Go on with the files that did not get through, from where they stopped",
                        ))
                        .clicked()
                {
                    cmd = Some(TransferCmd::Again(left.clone()));
                }
            });
        });
        if done < all {
            ui.add_space(4.0);
            cmd = rows_list(ui, t).or(cmd.take());
        }
    });
    cmd
}

/// Files of this server that were cut off earlier, each with a button to
/// go on from where it stopped.
/// The list of files that did not get through: name, folder, reason, size.
fn saved_text(saved: &[Saved]) -> String {
    saved
        .iter()
        .map(|s| {
            let path = if s.upload {
                s.local.display().to_string()
            } else {
                s.remote.clone()
            };
            let reason = if s.reason.is_empty() {
                "cut off"
            } else {
                s.reason.as_str()
            };
            format!(
                "{}\t{}\t{}\t{}\t{}",
                if s.upload { "upload" } else { "download" },
                path,
                reason,
                s.size,
                s.when
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn saved_panel(
    ui: &mut egui::Ui,
    saved: &[Saved],
    ready: bool,
    picked: &mut std::collections::HashSet<usize>,
) -> Option<TransferCmd> {
    let mut cmd = None;
    let item = |s: &Saved| (s.upload, s.local.clone(), s.remote.clone());
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            crate::menu::section_label(ui, "Not transferred");
            ui.label(format!("({})", saved.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let all: Vec<_> = saved.iter().map(item).collect();
                let chosen: Vec<_> = saved
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| picked.contains(i))
                    .map(|(_, s)| item(s))
                    .collect();
                if ui.button(crate::lang::tr("Save list…")).clicked() {
                    cmd = Some(TransferCmd::SaveList(saved_text(saved)));
                }
                if ui.button(crate::lang::tr("Copy list")).clicked() {
                    cmd = Some(TransferCmd::CopyList(saved_text(saved)));
                }
                if ui.button(crate::lang::tr("Remove all")).clicked() {
                    cmd = Some(TransferCmd::Forget(all.clone()));
                }
                if ui
                    .add_enabled(
                        !chosen.is_empty(),
                        egui::Button::new(crate::lang::tr("Remove selected")),
                    )
                    .clicked()
                {
                    cmd = Some(TransferCmd::Forget(chosen.clone()));
                }
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(
                            egui::RichText::new(crate::lang::tr("Retry all"))
                                .color(crate::menu::accent()),
                        ),
                    )
                    .clicked()
                {
                    cmd = Some(TransferCmd::Again(all));
                }
                if ui
                    .add_enabled(
                        ready && !chosen.is_empty(),
                        egui::Button::new(crate::lang::tr("Retry selected")),
                    )
                    .clicked()
                {
                    cmd = Some(TransferCmd::Again(chosen));
                }
            });
        });
        egui::ScrollArea::vertical()
            .id_salt("saved rows")
            .max_height(130.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, s) in saved.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut on = picked.contains(&i);
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                picked.insert(i);
                            } else {
                                picked.remove(&i);
                            }
                        }
                        state_mark(
                            ui,
                            if s.reason.is_empty() {
                                State::Interrupted
                            } else {
                                State::Failed
                            },
                        );
                        let path = if s.upload {
                            s.local.display().to_string()
                        } else {
                            s.remote.clone()
                        };
                        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
                        ui.label(if s.upload { "⬆" } else { "⬇" });
                        ui.label(egui::RichText::new(name).strong());
                        ui.add(
                            egui::Label::new(egui::RichText::new(&path).small().weak()).truncate(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text(crate::lang::tr("Remove"))
                                .clicked()
                            {
                                cmd = Some(TransferCmd::Forget(vec![item(s)]));
                            }
                            if ui
                                .add_enabled(
                                    ready,
                                    egui::Button::new(
                                        egui::RichText::new(crate::lang::tr("Retry"))
                                            .color(crate::menu::accent()),
                                    ),
                                )
                                .clicked()
                            {
                                cmd = Some(TransferCmd::Again(vec![item(s)]));
                            }
                            let size = if s.folder {
                                crate::lang::tr("folder")
                            } else {
                                size_text(s.size)
                            };
                            ui.weak(size);
                            let reason = if s.reason.is_empty() {
                                crate::lang::tr("cut off")
                            } else {
                                s.reason.clone()
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(reason).small().color(ORANGE))
                                    .truncate(),
                            );
                        });
                    });
                }
            });
    });
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_plans_follow_the_direction() {
        let d = |rel: &str, l: Option<(u64, i64)>, r: Option<(u64, i64)>| Diff {
            rel: rel.into(),
            local: l,
            remote: r,
        };
        let diffs = vec![
            d("a", Some((1, 5)), None),
            d("b", None, Some((2, 5))),
            d("c", Some((3, 9)), Some((4, 5))),
            d("d", Some((5, 5)), Some((5, 1))),
        ];
        let kinds = |dir, delete| -> Vec<(String, SyncKind)> {
            sync_plan(&diffs, dir, delete)
                .into_iter()
                .map(|o| (o.rel, o.kind))
                .collect()
        };
        assert_eq!(
            kinds(SyncDir::ToServer, false),
            [
                ("a".into(), SyncKind::Upload),
                ("c".into(), SyncKind::Upload)
            ]
        );
        assert!(kinds(SyncDir::ToServer, true).contains(&("b".into(), SyncKind::DeleteRemote)));
        assert!(
            !kinds(SyncDir::ToServer, false)
                .iter()
                .any(|(r, _)| r == "d")
        );
        assert_eq!(
            kinds(SyncDir::Both, true),
            [
                ("a".into(), SyncKind::Upload),
                ("b".into(), SyncKind::Download),
                ("c".into(), SyncKind::Upload)
            ]
        );
    }

    #[test]
    fn times_and_the_speed_text() {
        assert_eq!(duration_text(65), "1:05");
        assert_eq!(duration_text(3723), "1:02:03");
        let mut rate = Rate::default();
        assert_eq!(rate.text(100), "");
        rate.speed = 1024.0 * 1024.0;
        assert_eq!(rate.text(60 * 1024 * 1024), "1.0 MB/s, 1:00 left");
        rate.report("a", 100);
        rate.report("b", 50);
        assert_eq!(rate.total(), 150);
    }

    fn entry(name: &str, is_dir: bool, size: u64) -> Item {
        Item {
            name: name.into(),
            is_dir,
            size,
            modified: 0,
            mode: 0,
            uid: 0,
            gid: 0,
        }
    }

    fn names(pane: &Pane, hidden: bool) -> Vec<&str> {
        pane.order(hidden)
            .into_iter()
            .map(|i| pane.items[i].name.as_str())
            .collect()
    }

    #[test]
    fn sorting_keeps_folders_first() {
        let mut pane = Pane::default();
        pane.set(
            "/".into(),
            vec![
                entry("b", false, 1),
                entry("A", false, 9),
                entry(".z", false, 5),
                entry("dir", true, 0),
            ],
        );
        assert_eq!(names(&pane, true), ["dir", ".z", "A", "b"]);
        assert_eq!(names(&pane, false), ["dir", "A", "b"]);
        pane.sort = (SortBy::Size, true);
        assert_eq!(names(&pane, false), ["dir", "A", "b"]);
        pane.sort = (SortBy::Name, true);
        assert_eq!(names(&pane, false), ["dir", "b", "A"]);
    }

    #[test]
    fn selection_follows_names_through_refresh() {
        let mut pane = Pane::default();
        pane.set("/".into(), vec![entry("a", false, 1), entry("b", false, 2)]);
        let order = pane.order(true);
        pane.select(&order, 0, Modifiers::NONE);
        pane.select(&order, 1, Modifiers::SHIFT);
        assert_eq!(pane.selected.len(), 2);
        pane.set("/".into(), vec![entry("b", false, 2)]);
        assert_eq!(
            pane.chosen().map(|i| &i.name[..]).collect::<Vec<_>>(),
            ["b"]
        );
        pane.set("/other".into(), vec![entry("b", false, 2)]);
        assert!(pane.selected.is_empty());
    }

    #[test]
    fn texts() {
        assert_eq!(rights_text(0o754), "rwxr-xr--");
        assert_eq!(size_text(1536), "1.5 KB");
        assert!(!plain_name(".."));
        assert!(!plain_name("a/b"));
        assert!(plain_name("new folder"));
    }
}

/// A user or group of the server: a list of the names when they were read,
/// and always the number.
fn id_field(ui: &mut egui::Ui, id: &str, names: &[(String, u32)], value: &mut u32) {
    ui.horizontal(|ui| {
        let shown = names
            .iter()
            .find(|(_, n)| n == value)
            .map_or_else(|| value.to_string(), |(name, _)| name.clone());
        if !names.is_empty() {
            egui::ComboBox::from_id_salt(id)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (name, n) in names {
                                ui.selectable_value(value, *n, format!("{name} ({n})"));
                            }
                        });
                });
        }
        ui.add(egui::DragValue::new(value).speed(1));
    });
}
