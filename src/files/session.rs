//! Runs one SFTP connection on its own thread.

use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use eframe::egui;

use crate::config::Session;
use crate::files::check::{Check, Look, look};
use crate::files::protocol::{self as sftp, Client, Entry, FileEvent, Outcome, Progress};
pub use crate::files::protocol::{Choice, Conflict};
use crate::offer::{self, Offer};
use crate::ssh;

#[derive(Clone)]
pub enum Request {
    /// `None` opens the home folder.
    List(Option<String>),
    Download {
        /// (remote path, name)
        items: Vec<(String, String)>,
        to: PathBuf,
        /// What to do with files that are there already.
        rules: Rules,
    },
    Upload {
        files: Vec<PathBuf>,
        to: String,
        rules: Rules,
    },
    Mkdir(String),
    Rename(String, String),
    /// Folders go with everything in them.
    Delete(Vec<String>),
    /// Size of a file or folder, and the users and groups of the server.
    Inspect(String),
    /// Owner, group (ids) and rights of the paths; folders deeper when `recursive`.
    SetAttrs {
        paths: Vec<String>,
        owner: Option<(u32, u32)>,
        mode: Option<u32>,
        recursive: bool,
    },
    /// The contents of a small file, for the viewer and editor.
    Read(String),
    /// New contents for a file.
    Write(String, Vec<u8>),
    /// Looks for files by name in a folder on the server.
    Find {
        dir: String,
        pattern: String,
        recursive: bool,
    },
    /// Compares a folder here with one on the server, file by file.
    Compare {
        local: PathBuf,
        remote: String,
    },
    /// Carries out the steps of a sync (the files go one way).
    Sync {
        local: PathBuf,
        remote: String,
        ops: Vec<sftp::SyncOp>,
    },
}

/// What to do with a file that is there already, for each kind of case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Ask,
    Skip,
    Overwrite,
    Resume,
}

/// The rules of a transfer: the answers that hold for the rest of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// When the sizes are the same.
    pub same: Rule,
    /// When the sizes differ.
    pub differ: Rule,
    /// Only files that are newer than what is there are sent.
    pub update: bool,
}

impl Rules {
    /// Asks about every file that is there already (the same size or not).
    pub const fn ask() -> Self {
        Self {
            same: Rule::Ask,
            differ: Rule::Ask,
            update: false,
        }
    }

    pub const fn overwrite() -> Self {
        Self {
            same: Rule::Overwrite,
            differ: Rule::Overwrite,
            update: false,
        }
    }

    /// Identical files stay, cut-off ones are gone on from.
    pub const fn resume() -> Self {
        Self {
            same: Rule::Skip,
            differ: Rule::Resume,
            update: false,
        }
    }

    /// The choice the rules give for a file, or `None` to ask.
    pub fn choose(&self, c: &Conflict) -> Option<Choice> {
        let (source, target) = c.source_target();
        if self.update && source.1 <= target.1 {
            return Some(Choice::Skip);
        }
        let rule = if source.0 == target.0 {
            self.same
        } else {
            self.differ
        };
        match rule {
            Rule::Ask => None,
            Rule::Skip => Some(Choice::Skip),
            Rule::Overwrite => Some(Choice::Overwrite),
            // Only a shorter copy can be gone on from.
            Rule::Resume if target.0 > 0 && target.0 < source.0 => Some(Choice::Resume),
            Rule::Resume => Some(Choice::Overwrite),
        }
    }

    /// The rules after the user answered `choice` for `c` and wants it for all.
    pub fn apply_to_all(mut self, _c: &Conflict, choice: Choice) -> Self {
        let rule = match choice {
            Choice::Skip => Rule::Skip,
            Choice::Overwrite => Rule::Overwrite,
            Choice::Resume => Rule::Resume,
            Choice::Rename | Choice::Abort => return self,
        };
        // "Apply to all" holds for the rest of the files, whatever their size.
        if rule != Rule::Resume {
            self.same = rule;
        }
        self.differ = rule;
        self
    }
}

/// The user's answer to a file that is there already.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    pub choice: Choice,
    pub rules: Rules,
}

/// The most bytes per second a transfer may move, for all connections; 0 is
/// no limit. Set from the options.
/// How copies are made, from the options.
#[derive(Clone, Default)]
pub struct Options {
    /// Keep the modification time of the original.
    pub mtime: bool,
    /// Read both files after the copy and compare SHA-256.
    pub verify: bool,
    /// `binary`, `auto` or `ascii`.
    pub mode: String,
    /// Names left out inside folders.
    pub exclude: Vec<String>,
}

static OPTIONS: Mutex<Option<Options>> = Mutex::new(None);

pub fn set_options(options: Options) {
    if let Ok(mut o) = OPTIONS.lock() {
        *o = Some(options);
    }
}

pub fn options() -> Options {
    OPTIONS
        .lock()
        .ok()
        .and_then(|o| o.clone())
        .unwrap_or_else(|| Options {
            mtime: true,
            mode: "binary".into(),
            ..Default::default()
        })
}

/// A name fits a pattern with `*` and `?`; capitals do not matter.
fn glob(pattern: &[char], name: &[char]) -> bool {
    match (pattern.first(), name.first()) {
        (None, None) => true,
        (Some('*'), _) => {
            glob(&pattern[1..], name) || (!name.is_empty() && glob(pattern, &name[1..]))
        }
        (Some('?'), Some(_)) => glob(&pattern[1..], &name[1..]),
        (Some(p), Some(n)) if p == n => glob(&pattern[1..], &name[1..]),
        _ => false,
    }
}

/// The name is left out of folders being moved.
pub fn excluded(name: &str) -> bool {
    let options = options();
    let name: Vec<char> = name.to_lowercase().chars().collect();
    options.exclude.iter().any(|p| {
        let p: Vec<char> = p.to_lowercase().chars().collect();
        glob(&p, &name)
    })
}

static GRAPH_MINUTES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(5);

/// The time window of the speed graph, in minutes.
pub fn graph_minutes() -> u32 {
    GRAPH_MINUTES.load(Ordering::Relaxed).clamp(1, 720)
}

pub fn set_graph_minutes(minutes: u32) {
    GRAPH_MINUTES.store(minutes.clamp(1, 720), Ordering::Relaxed);
}

static LIMIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn limit() -> u64 {
    LIMIT.load(Ordering::Relaxed)
}

pub fn set_limit(bytes_per_second: u64) {
    LIMIT.store(bytes_per_second, Ordering::Relaxed);
}

/// Slows a transfer down to the limit: called with the bytes done of the file
/// being moved, it waits as long as the limit needs.
pub struct Pacer<'a> {
    cancel: &'a AtomicBool,
    pause: &'a AtomicBool,
    started: Instant,
    moved: u64,
    limit: u64,
    name: String,
    done: u64,
}

impl<'a> Pacer<'a> {
    pub fn new(cancel: &'a AtomicBool, pause: &'a AtomicBool) -> Self {
        Self {
            cancel,
            pause,
            started: Instant::now(),
            moved: 0,
            limit: 0,
            name: String::new(),
            done: 0,
        }
    }

    pub fn pace(&mut self, name: &str, done: u64) {
        // Paused: stand still (the time spent does not count against the limit).
        if self.pause.load(Ordering::Relaxed) {
            let since = Instant::now();
            while self.pause.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            }
            self.started += since.elapsed();
        }
        let delta = if name == self.name && done >= self.done {
            done - self.done
        } else {
            done
        };
        self.name = name.to_string();
        self.done = done;
        let limit = LIMIT.load(Ordering::Relaxed);
        if limit != self.limit {
            // A new limit counts from now.
            self.limit = limit;
            self.started = Instant::now();
            self.moved = 0;
        }
        if limit == 0 {
            return;
        }
        self.moved += delta;
        let due = Duration::from_secs_f64(self.moved as f64 / limit as f64);
        while let Some(wait) = due.checked_sub(self.started.elapsed()) {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(wait.min(Duration::from_millis(50)));
        }
    }
}

pub enum Reply {
    Listing(String, Vec<Entry>),
    Progress(String, u64, u64),
    /// A file of a transfer started or ended.
    File(FileEvent),
    /// The files are being counted before a transfer: how many so far.
    Counting(u64),
    /// All files of a transfer: (name from the top item on, size), in order.
    Total(Vec<(String, u64)>),
    /// This file is there already; the worker waits for `Connection::answer`.
    Ask(Conflict, Rules),
    Content(String, Vec<u8>),
    /// The answer to `Request::Find`: (path, is a folder, size), and whether
    /// the search stopped at the limit.
    Found(Vec<(String, bool, u64)>, bool),
    /// The answer to `Request::Inspect`: path, (bytes, files, folders), users, groups.
    Inspected(
        String,
        (u64, u64, u64),
        Vec<(String, u32)>,
        Vec<(String, u32)>,
    ),
    /// The answer to `Request::Compare`.
    Compared(Vec<sftp::Diff>),
    /// All files of a transfer are over; the other side is looked at.
    Checking,
    Checked(Check),
    Finished(String),
    Failed(String),
    Disconnected(String),
}

pub struct Connection {
    requests: Sender<Request>,
    pub replies: Receiver<Reply>,
    pub cancel: Arc<AtomicBool>,
    /// While set, a transfer waits.
    pub pause: Arc<AtomicBool>,
    /// Leaves the file being moved and goes on with the next one.
    pub skip: Arc<AtomicBool>,
    answers: Sender<Answer>,
    child: Arc<Mutex<Option<Child>>>,
    _offer: Option<Offer>,
}

fn command(session: &Session, offer: Option<&Offer>, sudo: Option<&str>) -> Result<Command> {
    let mut command = Command::new("ssh");
    let args = match sudo {
        Some(server) => ssh::sftp_sudo_args(session, server)?,
        None => ssh::sftp_args(session)?,
    };
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // There is no terminal, so passwords are asked in a window.
    match offer {
        Some(offer) => command.envs(offer.envs().iter().cloned()),
        None => command.envs(offer::window_prompts()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

type Sftp = Client<ChildStdout, ChildStdin>;

impl Look for Sftp {
    fn names(&mut self, dir: &str) -> Result<Vec<Entry>> {
        self.list(dir)
    }

    fn size(&mut self, path: &str) -> Result<Option<u64>> {
        Ok(self.stat(path)?.map(|a| a.size))
    }
}

impl Connection {
    /// `sudo`: the sudo password and the path of the remote file server (empty:
    /// find it); the files are then served by a root process. `first` are the
    /// requests to send at the start (none: list the home folder).
    pub fn open(
        session: &Session,
        offer: Option<Offer>,
        ctx: egui::Context,
        sudo: Option<(&str, &str)>,
        first: Vec<Request>,
    ) -> Result<Self> {
        if session.is_ftp() {
            return Self::open_ftp(session, offer, ctx, first);
        }
        let mut child = command(session, offer.as_ref(), sudo.map(|(_, server)| server))?
            .spawn()
            .context("cannot start `ssh`")?;
        let mut stdin = child.stdin.take().context("no stdin")?;
        if let Some((password, _)) = sudo {
            use std::io::Write;
            if password.contains(['\n', '\r']) {
                bail!("the password cannot hold a line break");
            }
            // The first line of the input is the password; `sudo` never sees it
            // on a command line.
            writeln!(stdin, "{password}").context("cannot start sudo")?;
        }
        let stdout = child.stdout.take().context("no stdout")?;
        let mut stderr = child.stderr.take().context("no stderr")?;

        let errors = Arc::new(Mutex::new(String::new()));
        let collected = errors.clone();
        let log = std::thread::spawn(move || {
            use std::io::Read;
            let mut buffer = [0u8; 1024];
            while let Ok(n @ 1..) = stderr.read(&mut buffer) {
                let mut text = collected.lock().unwrap_or_else(|e| e.into_inner());
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                // Keep only the end.
                while text.len() > 2000 {
                    text.remove(0);
                }
            }
        });

        let (requests, queue) = channel::<Request>();
        let (sender, replies) = channel::<Reply>();
        let (answers, answered) = channel::<Answer>();
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        let skip = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(Some(child)));

        let flag = cancel.clone();
        let flags = (pause.clone(), skip.clone());
        let process = child.clone();
        std::thread::spawn(move || {
            let send = |reply: Reply| {
                let _ = sender.send(reply);
                ctx.request_repaint();
            };
            let result = Client::new(stdout, stdin).and_then(|mut client| {
                for request in queue {
                    flag.store(false, Ordering::Relaxed);
                    flags.0.store(false, Ordering::Relaxed);
                    flags.1.store(false, Ordering::Relaxed);
                    match handle(
                        &mut client,
                        request,
                        &flag,
                        (&flags.0, &flags.1),
                        &answered,
                        &send,
                    ) {
                        Ok(()) => {}
                        // Replies may be half read: the connection is unusable.
                        Err(e) if client.is_broken() => return Err(e),
                        // Replies still on their way are skipped later.
                        Err(_) if flag.load(Ordering::Relaxed) => {
                            send(Reply::Failed("Cancelled".into()));
                        }
                        Err(e) => send(Reply::Failed(format!("{e:#}"))),
                    }
                }
                Ok(())
            });
            if let Err(e) = result {
                if let Some(mut child) = process.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                let _ = log.join();
                let ssh = errors.lock().unwrap_or_else(|e| e.into_inner()).clone();
                send(Reply::Disconnected(format!("{e:#}\n{}", ssh.trim())));
            }
        });

        let connection = Self {
            requests,
            replies,
            cancel,
            pause,
            skip,
            answers,
            child,
            _offer: offer,
        };
        if first.is_empty() {
            connection.send(Request::List(None))?;
        }
        for request in first {
            connection.send(request)?;
        }
        Ok(connection)
    }

    /// An FTP or FTPS connection: the same requests and replies, no `ssh`.
    fn open_ftp(
        session: &Session,
        offer: Option<Offer>,
        ctx: egui::Context,
        first: Vec<Request>,
    ) -> Result<Self> {
        let (requests, queue) = channel::<Request>();
        let (sender, replies) = channel::<Reply>();
        let (answers, answered) = channel::<Answer>();
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        let skip = Arc::new(AtomicBool::new(false));
        let password = offer.as_ref().and_then(Offer::password).map(str::to_string);
        let session = session.clone();
        let (flag, paused, skipped) = (cancel.clone(), pause.clone(), skip.clone());
        std::thread::spawn(move || {
            let send = |reply: Reply| {
                let _ = sender.send(reply);
                ctx.request_repaint();
            };
            let result = crate::files::ftp::serve(
                &session,
                password,
                queue,
                &answered,
                &flag,
                (&paused, &skipped),
                &send,
            );
            if let Err(e) = result {
                send(Reply::Disconnected(format!("{e:#}")));
            }
        });
        let connection = Self {
            requests,
            replies,
            cancel,
            pause,
            skip,
            answers,
            child: Arc::new(Mutex::new(None)),
            _offer: offer,
        };
        if first.is_empty() {
            connection.send(Request::List(None))?;
        }
        for request in first {
            connection.send(request)?;
        }
        Ok(connection)
    }

    /// The answer to `Reply::Ask`.
    pub fn answer(&self, answer: Answer) {
        let _ = self.answers.send(answer);
    }

    pub fn send(&self, request: Request) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| anyhow!("not connected"))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn handle(
    client: &mut Sftp,
    request: Request,
    cancel: &AtomicBool,
    (pause, skip): (&AtomicBool, &AtomicBool),
    answers: &Receiver<Answer>,
    send: &dyn Fn(Reply),
) -> Result<()> {
    let mut last = Instant::now();
    let mut pacer = Pacer::new(cancel, pause);
    let mut report = |name: &str, done: u64, total: u64| {
        pacer.pace(name, done);
        if last.elapsed() > Duration::from_millis(250) || done == total {
            last = Instant::now();
            send(Reply::Progress(name.to_string(), done, total));
        }
    };
    // Files that failed in a transfer, for the closing words.
    let failed = std::cell::Cell::new(0usize);
    // Files that got through, for the look at the other side.
    let whole = std::cell::RefCell::new(Vec::new());
    let mut files = |event: FileEvent| {
        if matches!(event, FileEvent::End(_, Outcome::Failed(_))) {
            failed.set(failed.get() + 1);
        }
        if let FileEvent::End(job, outcome @ (Outcome::Done | Outcome::Kept)) = &event {
            whole.borrow_mut().push((job.clone(), *outcome == Outcome::Kept));
        }
        send(Reply::File(event));
    };
    let transfer = matches!(
        request,
        Request::Download { .. } | Request::Upload { .. } | Request::Sync { .. }
    );
    let mut progress = Progress::new(cancel, &mut report);
    if transfer {
        progress.pause = Some(pause);
        progress.skip = Some(skip);
        progress.files = Some(&mut files);
    }
    let mut counted = Instant::now();
    let mut counting = |n: u64| {
        if counted.elapsed() > Duration::from_millis(100) {
            counted = Instant::now();
            send(Reply::Counting(n));
        }
    };
    let summary = |what: &str, count: usize, skipped: usize| {
        let mut text = format!("{what} {count} item(s)");
        if skipped > 0 {
            text += &format!(", skipped {skipped} link(s) or unsafe name(s)");
        }
        let failed = failed.get();
        if failed > 0 {
            text += &format!(", {failed} failed");
        }
        Reply::Finished(text)
    };

    match request {
        Request::List(path) => {
            let path = client.real_path(path.as_deref().unwrap_or("."))?;
            let mut entries = client.list(&path)?;
            // Show a link to a folder as a folder.
            for entry in &mut entries {
                if entry.attributes.is_link()
                    && let Ok(Some(target)) = client.stat(&sftp::join(&path, &entry.name))
                {
                    entry.attributes = target;
                }
            }
            entries.sort_by_key(|e| (!e.attributes.is_dir(), e.name.to_lowercase()));
            send(Reply::Listing(path, entries));
        }
        Request::Download { items, to, rules } => {
            let items: Vec<(String, String)> = items
                .into_iter()
                .filter(|(_, name)| sftp::safe_local_name(name))
                .collect();
            let mut all = Vec::new();
            for (path, name) in &items {
                client.scan_remote(path, name, &mut progress, &mut all, &mut counting, 0)?;
            }
            send(Reply::Total(all));
            let mut decide = decider(rules, cancel, answers, send);
            progress.decide = Some(&mut decide);
            let mut skipped = 0;
            for (path, name) in &items {
                skipped += client.download(path, name, &to, &mut progress)?;
            }
            send(Reply::Checking);
            send(Reply::Checked(look(whole.take(), cancel, client)));
            send(summary("Downloaded", items.len(), skipped));
        }
        Request::Upload { files, to, rules } => {
            let mut targets = Vec::new();
            let mut all = Vec::new();
            for file in &files {
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("file name is not valid text")?;
                Sftp::scan_local(file, name, &mut progress, &mut all, &mut counting, 0)?;
                targets.push((file.clone(), sftp::join(&to, name)));
            }
            send(Reply::Total(all));
            let mut decide = decider(rules, cancel, answers, send);
            progress.decide = Some(&mut decide);
            let mut skipped = 0;
            for (file, target) in &targets {
                skipped += client.upload(file, target, &mut progress)?;
            }
            send(Reply::Checking);
            send(Reply::Checked(look(whole.take(), cancel, client)));
            send(summary("Uploaded", targets.len(), skipped));
        }
        Request::Find {
            dir,
            pattern,
            recursive,
        } => {
            let mut found = Vec::new();
            let cut = client.find(&dir, &pattern, recursive, &mut progress, &mut found)?;
            send(Reply::Found(found, cut));
        }
        Request::Compare { local, remote } => {
            let diffs = client.compare(&local, &remote, &mut progress, &mut counting)?;
            send(Reply::Compared(diffs));
        }
        Request::Sync { local, remote, ops } => {
            let names = ops
                .iter()
                .filter(|o| matches!(o.kind, sftp::SyncKind::Upload | sftp::SyncKind::Download))
                .map(|o| (o.rel.clone(), o.size))
                .collect();
            send(Reply::Total(names));
            let deleted = client.sync(&local, &remote, &ops, &mut progress)?;
            send(Reply::Checking);
            send(Reply::Checked(look(whole.take(), cancel, client)));
            let mut text = summary("Synchronised", ops.len() - deleted, 0);
            if deleted > 0
                && let Reply::Finished(t) = &mut text
            {
                t.push_str(&format!(", deleted {deleted}"));
            }
            send(text);
        }
        Request::Mkdir(path) => {
            client.mkdir(&path)?;
            send(Reply::Finished("Folder created".into()));
        }
        Request::Rename(from, to) => {
            client.rename(&from, &to)?;
            send(Reply::Finished("Renamed".into()));
        }
        Request::Delete(items) => {
            for path in &items {
                client.remove_all(path, &mut progress)?;
            }
            send(summary("Deleted", items.len(), 0));
        }
        Request::Read(path) => {
            let data = client.read_file(&path, sftp::EDIT_LIMIT, &mut progress)?;
            send(Reply::Content(path, data));
        }
        Request::Write(path, data) => {
            client.write_file(&path, &data, &mut progress)?;
            send(Reply::Finished(format!("Saved {path}")));
        }
        Request::Inspect(path) => {
            let usage = client.disk_use(&path, 0)?;
            let mut names = |file: &str, progress: &mut sftp::Progress| -> Vec<(String, u32)> {
                let Ok(data) = client.read_file(file, 256 * 1024, progress) else {
                    return Vec::new();
                };
                String::from_utf8_lossy(&data)
                    .lines()
                    .filter_map(|l| {
                        let mut f = l.split(':');
                        let name = f.next()?;
                        f.next()?;
                        let id = f.next()?.parse().ok()?;
                        Some((name.to_string(), id))
                    })
                    .collect()
            };
            let users = names("/etc/passwd", &mut progress);
            let groups = names("/etc/group", &mut progress);
            send(Reply::Inspected(path, usage, users, groups));
        }
        Request::SetAttrs {
            paths,
            owner,
            mode,
            recursive,
        } => {
            for path in &paths {
                client.change_attrs(path, owner, mode, recursive, 0)?;
            }
            send(summary("Changed properties of", paths.len(), 0));
        }
    }
    Ok(())
}

/// Applies the rules to each file that is there already, and asks the user
/// when they say so. The answer may change the rules for the files after it.
pub(crate) fn decider<'a>(
    mut rules: Rules,
    cancel: &'a AtomicBool,
    answers: &'a Receiver<Answer>,
    send: &'a dyn Fn(Reply),
) -> impl FnMut(&Conflict) -> Choice + 'a {
    move |conflict| {
        if let Some(choice) = rules.choose(conflict) {
            return choice;
        }
        // An answer meant for an earlier question is not this one's.
        while answers.try_recv().is_ok() {}
        send(Reply::Ask(conflict.clone(), rules));
        loop {
            match answers.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => {
                    rules = answer.rules;
                    if answer.choice == Choice::Abort {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    return answer.choice;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if cancel.load(Ordering::Relaxed) {
                        return Choice::Abort;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    cancel.store(true, Ordering::Relaxed);
                    return Choice::Abort;
                }
            }
        }
    }
}
