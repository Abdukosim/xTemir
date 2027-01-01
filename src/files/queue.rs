//! What an SFTP transfer is doing, file by file: for the Transfers panel,
//! the ring on the tab and the status bar. Files that were cut off are kept
//! in a small list on disk, so that they can be resumed later, also after
//! xTemir was closed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::files::protocol::{FileEvent, Job, Outcome};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Queued,
    Running,
    Done,
    /// Left as it was: the same file was there already.
    Kept,
    Skipped,
    Interrupted,
    Failed,
}

impl State {
    /// Can go on from where it stopped.
    pub fn resumable(self) -> bool {
        matches!(self, State::Skipped | State::Interrupted)
    }
}

/// A line of the Transfers panel: a chosen file or folder, or a file inside
/// a folder that did not get through.
#[derive(Clone, Debug)]
pub struct Row {
    /// As shown: the name, or `folder/file` inside a folder.
    pub name: String,
    pub local: PathBuf,
    pub remote: String,
    pub folder: bool,
    /// `None` for a folder whose size is not known.
    pub size: Option<u64>,
    pub done: u64,
    pub state: State,
    pub error: String,
    pub took: Option<Duration>,
    started: Option<Instant>,
    /// Inside a folder: the file being moved now.
    pub current: String,
    pub files_done: usize,
    /// A file inside a folder (shown under it).
    pub child: bool,
}

impl Row {
    pub fn new(
        name: &str,
        local: PathBuf,
        remote: String,
        folder: bool,
        size: Option<u64>,
    ) -> Self {
        Self {
            name: name.to_string(),
            local,
            remote,
            folder,
            size,
            done: 0,
            state: State::Queued,
            error: String::new(),
            took: None,
            started: None,
            current: String::new(),
            files_done: 0,
            child: false,
        }
    }

    pub fn fraction(&self) -> f32 {
        match self.size {
            Some(0) => 1.0,
            Some(size) => (self.done as f64 / size as f64).clamp(0.0, 1.0) as f32,
            None => 0.0,
        }
    }
}

/// The file being moved now.
#[derive(Clone, Debug)]
struct Current {
    row: usize,
    job: Job,
    done: u64,
    /// Bytes of it that were there before (resumed).
    from: u64,
}

/// One upload or download of some files and folders.
pub struct Transfer {
    pub upload: bool,
    /// Where from and where to: `This computer /home/demo`, `demo-server /home/admin`.
    pub from: String,
    pub to: String,
    pub server: String,
    pub rows: Vec<Row>,
    pub started: Instant,
    /// Time of day it started, `13:15:41`.
    pub started_at: String,
    pub ended: Option<Instant>,
    pub paused: bool,
    /// Bytes of files that are over.
    finished_bytes: u64,
    /// Sizes known: of files, and of folders when they were measured.
    known: u64,
    /// Bytes really moved this time (resumed parts not counted), for the speed.
    moved: u64,
    current: Option<Current>,
    window_start: Instant,
    window_bytes: u64,
    /// Bytes per second, smoothed.
    pub speed: f64,
    /// Seconds since the start and bytes per second, for the graph (last 5 minutes).
    pub samples: Vec<(f32, f32)>,
    /// The panel shows only its head.
    pub folded: bool,
    /// Files counted so far, while the files are still being counted.
    pub counting: Option<u64>,
    /// The names of all files in the order they go (when counted).
    pub names: Vec<String>,
    /// Number of files that are over (done, kept, skipped or failed).
    pub over: usize,
    /// When it started with the date, `2026-12-19 13:15:40`.
    pub started_full: String,
    /// Number of files that got through whole (done or kept).
    pub whole: usize,
    /// Number of files left as they were (identical).
    pub kept: usize,
    /// The files are over and the other side is looked at.
    pub checking: bool,
    /// Sizes came from the count; not from the files that start.
    scanned: bool,
}

impl Transfer {
    pub fn new(upload: bool, from: String, to: String, server: String, rows: Vec<Row>) -> Self {
        let now = Instant::now();
        let known = rows.iter().filter_map(|r| r.size).sum();
        Self {
            upload,
            from,
            to,
            server,
            rows,
            started: now,
            started_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            ended: None,
            paused: false,
            finished_bytes: 0,
            known,
            moved: 0,
            current: None,
            window_start: now,
            window_bytes: 0,
            speed: 0.0,
            samples: Vec::new(),
            folded: false,
            counting: Some(0),
            names: Vec::new(),
            over: 0,
            started_full: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            whole: 0,
            kept: 0,
            checking: false,
            scanned: false,
        }
    }

    /// The files are counted: the totals are known now.
    pub fn set_total(&mut self, files: Vec<(String, u64)>) {
        self.known = files.iter().map(|(_, size)| size).sum();
        self.names = files.into_iter().map(|(name, _)| name).collect();
        self.counting = None;
        self.scanned = true;
    }

    /// Number of files in all, once they are counted.
    pub fn total_files(&self) -> Option<usize> {
        self.scanned.then_some(self.names.len())
    }

    pub fn is_running(&self) -> bool {
        self.ended.is_none()
    }

    /// The row of a file: the row of that file, or of the folder it is in.
    fn row_of(&self, job: &Job) -> Option<(usize, bool)> {
        if let Some(i) = self
            .rows
            .iter()
            .position(|r| !r.folder && !r.child && r.local == job.local && r.remote == job.remote)
        {
            return Some((i, false));
        }
        // A copy that was given another name ("Rename" in the question about a
        // file that is there) still has the same source.
        if let Some(i) = self.rows.iter().position(|r| {
            !r.folder
                && !r.child
                && if job.upload {
                    r.local == job.local
                } else {
                    r.remote == job.remote
                }
        }) {
            return Some((i, false));
        }
        self.rows
            .iter()
            .position(|r| {
                r.folder
                    && !r.child
                    && if job.upload {
                        job.local.starts_with(&r.local)
                    } else {
                        job.remote
                            .starts_with(&format!("{}/", r.remote.trim_end_matches('/')))
                    }
            })
            .map(|i| (i, true))
    }

    /// The chosen item a file belongs to: its name, and whether the file is
    /// inside a folder.
    pub fn top_of(&self, job: &Job) -> Option<(String, bool)> {
        let (i, inside) = self.row_of(job)?;
        Some((self.rows[i].name.clone(), inside))
    }

    /// The name of a file inside a folder, from the folder on: `configs/nginx.conf`.
    fn inner_name(&self, row: usize, job: &Job) -> String {
        let r = &self.rows[row];
        if job.upload {
            let inner = job.local.strip_prefix(&r.local).unwrap_or(&job.local);
            format!("{}/{}", r.name, inner.to_string_lossy().replace('\\', "/"))
        } else {
            let inner = job.remote[r.remote.len()..].trim_start_matches('/');
            format!("{}/{inner}", r.name)
        }
    }

    pub fn event(&mut self, event: FileEvent) -> Option<(Job, State, u64)> {
        match event {
            FileEvent::Start(job, from) => {
                let (row, inside) = self.row_of(&job)?;
                // A folder before it is over once the next item starts.
                for i in 0..self.rows.len() {
                    if i != row && self.rows[i].folder && self.rows[i].state == State::Running {
                        self.close_folder(i);
                    }
                }
                let name = self.inner_name(row, &job);
                let r = &mut self.rows[row];
                if r.state == State::Queued {
                    r.started = Some(Instant::now());
                }
                r.state = State::Running;
                if inside {
                    r.current = name;
                    if r.size.is_none() && !self.scanned {
                        self.known += job.size;
                    }
                } else {
                    if r.size.is_none() && !self.scanned {
                        self.known += job.size;
                    }
                    r.size = Some(job.size);
                    r.done = from;
                }
                self.current = Some(Current {
                    row,
                    job,
                    done: from,
                    from,
                });
                None
            }
            FileEvent::End(job, outcome) => {
                let current = self.current.take().filter(|c| c.job == job);
                let done = current.as_ref().map_or(0, |c| c.done);
                let state = match &outcome {
                    Outcome::Done => State::Done,
                    Outcome::Kept => State::Kept,
                    Outcome::Skipped => State::Skipped,
                    Outcome::Interrupted => State::Interrupted,
                    Outcome::Failed(_) => State::Failed,
                };
                self.over += 1;
                if state == State::Kept {
                    self.kept += 1;
                }
                let whole = matches!(state, State::Done | State::Kept);
                if whole {
                    self.whole += 1;
                }
                self.finished_bytes += if whole { job.size } else { done };
                let Some((row, inside)) = self.row_of(&job) else {
                    return Some((job, state, done));
                };
                let error = match outcome {
                    Outcome::Failed(e) => e,
                    _ => String::new(),
                };
                if inside {
                    if self.rows[row].state == State::Queued {
                        self.rows[row].state = State::Running;
                        self.rows[row].started = Some(Instant::now());
                    }
                    if whole {
                        self.rows[row].files_done += 1;
                        self.rows[row].done += job.size;
                    } else {
                        self.rows[row].done += done;
                        let name = self.inner_name(row, &job);
                        let mut child = Row::new(
                            &name,
                            job.local.clone(),
                            job.remote.clone(),
                            false,
                            Some(job.size),
                        );
                        child.child = true;
                        child.state = state;
                        child.done = done;
                        child.error = error;
                        // After the folder and the files of it shown already.
                        let at = self.rows[row + 1..]
                            .iter()
                            .position(|r| !r.child)
                            .map_or(self.rows.len(), |n| row + 1 + n);
                        self.rows.insert(at, child);
                    }
                } else {
                    let r = &mut self.rows[row];
                    r.state = state;
                    r.done = if whole { job.size } else { done };
                    r.error = error;
                    r.took = r.started.map(|s| s.elapsed());
                }
                Some((job, state, done))
            }
        }
    }

    pub fn progress(&mut self, done: u64) {
        let Some(current) = &mut self.current else {
            return;
        };
        let delta = done.saturating_sub(current.done.max(current.from));
        current.done = done;
        if let Some(row) = self.rows.get_mut(current.row)
            && !row.folder
        {
            row.done = done;
        }
        self.moved += delta;
        self.window_bytes += delta;
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            let now = self.window_bytes as f64 / elapsed;
            self.speed = if self.speed == 0.0 {
                now
            } else {
                self.speed * 0.6 + now * 0.4
            };
            let at = self.started.elapsed().as_secs_f32();
            self.samples.push((at, self.speed as f32));
            let keep = crate::files::session::graph_minutes().max(5) as f32 * 60.0;
            self.samples.retain(|s| s.0 >= at - keep);
            self.window_start = Instant::now();
            self.window_bytes = 0;
        }
    }

    /// The transfer is over. `cut`: it was cancelled or the connection went;
    /// what had not started yet is kept to resume.
    pub fn finish(&mut self, cut: bool) -> Vec<Row> {
        self.current = None;
        self.ended = Some(Instant::now());
        self.paused = false;
        let mut left = Vec::new();
        if !cut {
            for i in 0..self.rows.len() {
                if self.rows[i].folder && self.rows[i].state == State::Running {
                    self.close_folder(i);
                }
            }
        }
        for r in &mut self.rows {
            match r.state {
                State::Running if r.folder && !cut => {
                    r.state = State::Done;
                    r.took = r.started.map(|s| s.elapsed());
                }
                State::Running | State::Queued if cut => {
                    r.state = State::Interrupted;
                    left.push(r.clone());
                }
                // A folder with nothing in it: it was made on the other side.
                State::Queued if r.folder => r.state = State::Done,
                // Left out on purpose (the file was there and kept).
                State::Queued => r.state = State::Skipped,
                _ => {}
            }
        }
        left
    }

    /// A folder is over: done, or failed when files of it did not get through.
    fn close_folder(&mut self, i: usize) {
        let missed = self.rows[i + 1..]
            .iter()
            .take_while(|r| r.child)
            .filter(|r| !matches!(r.state, State::Done | State::Kept))
            .count();
        let r = &mut self.rows[i];
        r.took = r.started.map(|s| s.elapsed());
        if missed == 0 {
            r.state = State::Done;
        } else {
            r.state = State::Failed;
            r.error = crate::lang::tr("{n} file(s) did not get through")
                .replace("{n}", &missed.to_string());
        }
    }

    /// A file that was told to be done is missing on the other side, or not
    /// whole.
    pub fn not_whole(&mut self, job: &Job, why: &str) {
        let Some((row, inside)) = self.row_of(job) else {
            return;
        };
        self.whole = self.whole.saturating_sub(1);
        if !inside {
            self.rows[row].state = State::Failed;
            self.rows[row].error = why.to_string();
            return;
        }
        let mut child = Row::new(
            &self.inner_name(row, job),
            job.local.clone(),
            job.remote.clone(),
            false,
            Some(job.size),
        );
        child.child = true;
        child.state = State::Failed;
        child.error = why.to_string();
        self.rows.insert(row + 1, child);
        let r = &mut self.rows[row];
        r.files_done = r.files_done.saturating_sub(1);
        if r.state != State::Running {
            let took = r.took;
            self.close_folder(row);
            self.rows[row].took = took;
        }
    }

    /// Number of files that did not get through.
    pub fn missed(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| !r.folder && !matches!(r.state, State::Done | State::Kept))
            .count()
    }

    /// Bytes so far, of all files.
    pub fn done_bytes(&self) -> u64 {
        self.finished_bytes + self.current.as_ref().map_or(0, |c| c.done)
    }

    pub fn total_bytes(&self) -> u64 {
        self.known.max(self.done_bytes())
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total_bytes();
        if total == 0 {
            return if self.ended.is_some() { 1.0 } else { 0.0 };
        }
        (self.done_bytes() as f64 / total as f64).clamp(0.0, 1.0) as f32
    }

    /// Seconds still to go, when the speed is known.
    pub fn eta(&self) -> Option<u64> {
        if self.speed < 1.0 || self.paused {
            return None;
        }
        let left = self.total_bytes().saturating_sub(self.done_bytes());
        Some((left as f64 / self.speed).ceil() as u64)
    }

    /// Average speed over the whole transfer.
    pub fn average(&self) -> f64 {
        let end = self.ended.unwrap_or_else(Instant::now);
        let seconds = end.duration_since(self.started).as_secs_f64();
        if seconds < 0.05 {
            0.0
        } else {
            self.moved as f64 / seconds
        }
    }

    /// The row of the file being moved now.
    pub fn current_row(&self) -> Option<&Row> {
        self.current.as_ref().and_then(|c| self.rows.get(c.row))
    }

    /// The name of the file being moved now (inside a folder: its own name).
    pub fn current_name(&self) -> String {
        match self.current_row() {
            Some(r) if r.folder && !r.current.is_empty() => r.current.clone(),
            Some(r) => r.name.clone(),
            None => String::new(),
        }
    }

    /// Top lines: how many are through, and how many in all.
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize) {
        let top = self.rows.iter().filter(|r| !r.child);
        let all = top.clone().count();
        let done = top
            .filter(|r| matches!(r.state, State::Done | State::Kept))
            .count();
        (done, all)
    }

    /// Files through whole, and files in all (the files inside folders
    /// count one by one, not the folders).
    pub fn file_counts(&self) -> (usize, usize) {
        let all = self
            .total_files()
            .unwrap_or_else(|| self.over.max(self.rows.iter().filter(|r| !r.child).count()));
        (self.whole, all.max(self.whole))
    }

    /// Files and folders that did not get through.
    #[cfg(test)]
    pub fn errors(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.state == State::Failed && !r.folder)
            .count()
    }
}

/// A file that was cut off, kept on disk to resume.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    /// `user@host:port` of the server.
    pub host: String,
    pub upload: bool,
    pub local: PathBuf,
    pub remote: String,
    pub folder: bool,
    pub size: u64,
    pub done: u64,
    /// When it was cut off, `2026-12-19 13:15`.
    pub when: String,
    /// Why it did not get through (an error), empty for a cut-off one.
    #[serde(default)]
    pub reason: String,
}

/// The files that were cut off, of all servers.
#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Store {
    pub entries: Vec<Saved>,
}

impl Store {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        if self.entries.is_empty() {
            let _ = std::fs::remove_file(path);
        } else {
            let _ = crate::config::write_atomic(path, &text);
        }
    }

    /// Keeps one entry for each file (the newest).
    pub fn add(&mut self, saved: Saved) {
        self.forget(&saved.host, &saved.local, &saved.remote);
        self.entries.push(saved);
        // Not more than a screenful per server stays.
        while self.entries.len() > 200 {
            self.entries.remove(0);
        }
    }

    pub fn forget(&mut self, host: &str, local: &Path, remote: &str) {
        self.entries
            .retain(|e| !(e.host == host && e.local == local && e.remote == remote));
    }

    /// A folder got through whole: nothing in it is left to resume.
    pub fn forget_folder(&mut self, host: &str, local: &Path, remote: &str) {
        let inside = format!("{}/", remote.trim_end_matches('/'));
        self.entries.retain(|e| {
            !(e.host == host
                && e.local.starts_with(local)
                && (e.remote == remote || e.remote.starts_with(&inside)))
        });
    }

    pub fn of(&self, host: &str) -> Vec<Saved> {
        self.entries
            .iter()
            .filter(|e| e.host == host)
            .cloned()
            .collect()
    }
}

/// One file of a transfer and how it ended, for the history window.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// `2026-12-19 13:15:41`
    pub when: String,
    /// `user@host:port` of the server.
    pub host: String,
    pub upload: bool,
    pub local: PathBuf,
    pub remote: String,
    pub size: u64,
    pub done: u64,
    /// `done`, `kept`, `skipped`, `interrupted` or `failed`.
    pub state: String,
    /// Why it did not get through, or why it was left alone.
    pub reason: String,
    pub secs: f64,
    /// When the transfer it belongs to started, `2026-12-19 13:15:40`
    /// (empty in entries written before it was kept).
    #[serde(default)]
    pub batch: String,
    /// The folder or file that was chosen for the transfer.
    #[serde(default)]
    pub top: String,
    /// The file is inside a folder that was chosen.
    #[serde(default)]
    pub folder: bool,
}

impl Entry {
    /// Entries are kept for the files that stopped, not for the queue.
    pub fn new(host: &str, job: &Job, outcome: &Outcome, done: u64, took: Duration) -> Self {
        let (state, reason) = match outcome {
            Outcome::Done => ("done", String::new()),
            Outcome::Kept => ("kept", crate::lang::tr("same size: left as it was")),
            Outcome::Skipped => ("skipped", crate::lang::tr("skipped")),
            Outcome::Interrupted => ("interrupted", crate::lang::tr("cut off")),
            Outcome::Failed(e) => ("failed", e.clone()),
        };
        Self {
            when: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            host: host.to_string(),
            upload: job.upload,
            local: job.local.clone(),
            remote: job.remote.clone(),
            size: job.size,
            done: if state == "done" || state == "kept" {
                job.size
            } else {
                done
            },
            state: state.to_string(),
            reason,
            secs: took.as_secs_f64(),
            batch: String::new(),
            top: String::new(),
            folder: false,
        }
    }

    /// The way it ended as a word: `OK`, `Left alone`, `Skipped`, `Cut off`, `Failed`.
    pub fn result(&self) -> &'static str {
        match self.state.as_str() {
            "done" => "OK",
            "kept" => "Left alone",
            "skipped" => "Skipped",
            "interrupted" => "Cut off",
            _ => "Failed",
        }
    }

    pub fn name(&self) -> String {
        if self.upload {
            self.local.to_string_lossy().into_owned()
        } else {
            self.remote.clone()
        }
    }
}

/// One transfer as the log shows it: its files added up.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub when: String,
    pub host: String,
    pub upload: bool,
    /// The chosen folder or file.
    pub name: String,
    pub folder: bool,
    pub files: usize,
    /// Bytes that got through.
    pub size: u64,
    pub failed: usize,
    pub cut: usize,
}

impl Group {
    pub fn result(&self) -> &'static str {
        if self.failed > 0 {
            "Failed"
        } else if self.cut > 0 {
            "Cut off"
        } else {
            "OK"
        }
    }
}

/// The files of the log added up by transfer (oldest first). Entries from
/// before transfers were recorded stand for themselves.
pub fn group_entries(entries: &[&Entry]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for e in entries {
        let key = if e.batch.is_empty() {
            format!("single|{}|{}|{}", e.when, e.host, e.name())
        } else {
            format!("{}|{}|{}", e.batch, e.host, e.top)
        };
        let i = *at.entry(key).or_insert_with(|| {
            groups.push(Group {
                when: if e.batch.is_empty() { e.when.clone() } else { e.batch.clone() },
                host: e.host.clone(),
                upload: e.upload,
                name: if e.top.is_empty() { e.name() } else { e.top.clone() },
                folder: e.folder,
                files: 0,
                size: 0,
                failed: 0,
                cut: 0,
            });
            groups.len() - 1
        });
        let g = &mut groups[i];
        g.files += 1;
        g.size += e.done;
        match e.state.as_str() {
            "failed" => g.failed += 1,
            "interrupted" => g.cut += 1,
            _ => {}
        }
    }
    groups
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// The entries as CSV text (with a header line).
pub fn to_csv(entries: &[&Entry]) -> String {
    let mut out = String::from(
        "time,server,direction,path,size,transferred,result,reason,seconds,transfer,folder\n",
    );
    for e in entries {
        let fields = [
            e.when.clone(),
            e.host.clone(),
            (if e.upload { "upload" } else { "download" }).to_string(),
            e.name(),
            e.size.to_string(),
            e.done.to_string(),
            e.result().to_string(),
            e.reason.clone(),
            format!("{:.1}", e.secs),
            e.top.clone(),
            (if e.folder { "yes" } else { "no" }).to_string(),
        ];
        let line: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

/// The history of all files that were moved, of all servers; it stays on disk.
#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Log {
    pub entries: Vec<Entry>,
}

impl Log {
    const KEEP: usize = 5000;

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Adds entries to what is on disk (other windows may have added some).
    pub fn append(path: &Path, more: &mut Vec<Entry>) {
        if more.is_empty() {
            return;
        }
        let mut log = Self::load(path);
        log.entries.append(more);
        let extra = log.entries.len().saturating_sub(Self::KEEP);
        log.entries.drain(..extra);
        let text = serde_json::to_string(&log).unwrap_or_default();
        let _ = crate::config::write_atomic(path, &text);
    }

    /// Forgets everything.
    pub fn clear_all(path: &Path) {
        let text = serde_json::to_string(&Self::default()).unwrap_or_default();
        let _ = crate::config::write_atomic(path, &text);
    }

    /// Forgets the entries of one server.
    pub fn clear(path: &Path, host: &str) {
        let mut log = Self::load(path);
        log.entries.retain(|e| e.host != host);
        let text = serde_json::to_string(&log).unwrap_or_default();
        let _ = crate::config::write_atomic(path, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(local: &str, remote: &str, size: u64) -> Job {
        Job {
            local: local.into(),
            remote: remote.into(),
            upload: true,
            size,
        }
    }

    #[test]
    fn files_and_folders_are_followed() {
        let rows = vec![
            Row::new(
                "a.txt",
                "/l/a.txt".into(),
                "/r/a.txt".into(),
                false,
                Some(10),
            ),
            Row::new("conf", "/l/conf".into(), "/r/conf".into(), true, None),
            Row::new(
                "b.txt",
                "/l/b.txt".into(),
                "/r/b.txt".into(),
                false,
                Some(30),
            ),
        ];
        let mut t = Transfer::new(true, String::new(), String::new(), String::new(), rows);
        assert_eq!(t.total_bytes(), 40);
        t.event(FileEvent::Start(job("/l/a.txt", "/r/a.txt", 10), 4));
        assert_eq!(t.rows[0].state, State::Running);
        assert_eq!(t.done_bytes(), 4, "a resumed file starts at its part");
        t.progress(10);
        t.event(FileEvent::End(
            job("/l/a.txt", "/r/a.txt", 10),
            Outcome::Done,
        ));
        assert_eq!(t.rows[0].state, State::Done);
        assert_eq!(t.done_bytes(), 10);

        let inner = job("/l/conf/nginx.conf", "/r/conf/nginx.conf", 5);
        t.event(FileEvent::Start(inner.clone(), 0));
        assert_eq!(t.rows[1].current, "conf/nginx.conf");
        assert_eq!(
            t.total_bytes(),
            45,
            "files of an unmeasured folder count as they come"
        );
        t.event(FileEvent::End(
            inner,
            Outcome::Failed("Permission denied".into()),
        ));
        assert_eq!(t.rows[2].name, "conf/nginx.conf");
        assert!(t.rows[2].child);
        assert_eq!(t.rows[2].state, State::Failed);

        t.event(FileEvent::Start(job("/l/b.txt", "/r/b.txt", 30), 0));
        assert_eq!(
            t.rows[1].state,
            State::Failed,
            "the folder is over, with a file missing"
        );
        t.progress(12);
        let left = t.finish(true);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "b.txt");
        assert_eq!(t.rows[3].state, State::Interrupted);
        assert_eq!(t.counts(), (1, 3));
        assert_eq!(t.errors(), 1, "the folder is not counted, its file is");
    }

    #[test]
    fn a_folder_with_a_file_that_is_not_there_is_not_done() {
        let row = Row::new("web", "/l/web".into(), "/r/web".into(), true, None);
        let mut t = Transfer::new(true, String::new(), String::new(), String::new(), vec![row]);
        for name in ["a", "b"] {
            let job = job(&format!("/l/web/{name}"), &format!("/r/web/{name}"), 5);
            t.event(FileEvent::Start(job.clone(), 0));
            t.event(FileEvent::End(job, Outcome::Done));
        }
        t.not_whole(&job("/l/web/b", "/r/web/b", 5), "gone");
        t.finish(false);
        assert_eq!(t.rows[0].state, State::Failed);
        assert_eq!((t.rows[0].files_done, t.whole, t.missed()), (1, 1, 1));
        assert_eq!((t.rows[1].name.as_str(), t.rows[1].error.as_str()), ("web/b", "gone"));
    }

    #[test]
    fn a_folder_that_got_through_leaves_nothing_to_resume() {
        let saved = |local: &str, remote: &str| Saved {
            host: "h".into(),
            upload: true,
            local: local.into(),
            remote: remote.into(),
            folder: false,
            size: 1,
            done: 0,
            when: String::new(),
            reason: String::new(),
        };
        let mut store = Store::default();
        store.add(saved("/l/web", "/r/web"));
        store.add(saved("/l/web/a", "/r/web/a"));
        store.add(saved("/l/web2", "/r/web2"));
        store.forget_folder("h", Path::new("/l/web"), "/r/web");
        assert_eq!(store.entries, [saved("/l/web2", "/r/web2")]);
    }

    #[test]
    fn an_empty_folder_is_done() {
        let row = Row::new("web", "/home/web".into(), "/srv/web".into(), true, None);
        let mut t = Transfer::new(true, String::new(), String::new(), String::new(), vec![row]);
        t.finish(false);
        assert_eq!(t.rows[0].state, State::Done);
    }

    #[test]
    fn a_copy_under_another_name_keeps_its_row() {
        let row = Row::new(
            "a.txt",
            "/home/a.txt".into(),
            "/srv/a.txt".into(),
            false,
            Some(5),
        );
        let mut t = Transfer::new(
            false,
            String::new(),
            String::new(),
            String::new(),
            vec![row],
        );
        // The user chose "Rename" when the file was there already.
        let job = Job {
            local: "/home/a (1).txt".into(),
            remote: "/srv/a.txt".into(),
            upload: false,
            size: 5,
        };
        t.event(FileEvent::Start(job.clone(), 0));
        t.event(FileEvent::End(job, Outcome::Done));
        assert_eq!(t.rows[0].state, State::Done);
        assert!(t.finish(false).is_empty());
    }

    #[test]
    fn the_store_keeps_one_entry_per_file() {
        let dir = std::env::temp_dir().join(format!("xtemir-resume-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("interrupted.json");
        let saved = Saved {
            reason: String::new(),
            host: "admin@demo-server:22".into(),
            upload: false,
            local: "/home/demo/big.iso".into(),
            remote: "/srv/big.iso".into(),
            folder: false,
            size: 100,
            done: 40,
            when: String::new(),
        };
        let mut store = Store::default();
        store.add(saved.clone());
        store.add(Saved {
            done: 60,
            ..saved.clone()
        });
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.entries[0].done, 60);
        store.save(&path);
        assert_eq!(Store::load(&path), store);
        assert_eq!(store.of("admin@demo-server:22").len(), 1);
        assert!(store.of("other").is_empty());
        store.forget(&saved.host, &saved.local, &saved.remote);
        store.save(&path);
        assert!(!path.exists(), "an empty list leaves no file");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn transfers_are_added_up_and_csv_is_quoted() {
        let mk = |remote: &str, state: &str, done: u64, batch: &str, top: &str| Entry {
            when: "2026-12-19 13:15:41".into(),
            host: "u@h:22".into(),
            upload: true,
            local: remote.into(),
            remote: remote.into(),
            size: 10,
            done,
            state: state.into(),
            reason: String::new(),
            secs: 1.0,
            batch: batch.into(),
            top: top.into(),
            folder: !top.is_empty(),
        };
        let a = mk("/d/a,1.txt", "done", 10, "2026-12-19 13:15:40", "d");
        let b = mk("/d/b.txt", "failed", 4, "2026-12-19 13:15:40", "d");
        let c = mk("/x.txt", "done", 10, "", "");
        let all = [&a, &b, &c];
        let groups = group_entries(&all);
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].files, groups[0].size, groups[0].failed), (2, 14, 1));
        assert_eq!(groups[0].result(), "Failed");
        assert_eq!(groups[1].result(), "OK");
        let csv = to_csv(&[&a]);
        assert!(csv.lines().nth(1).unwrap().contains("\"/d/a,1.txt\""));
    }
}
