//! A small SFTP (version 3) client that talks to `ssh -s <host> sftp`,
//! so keys, `~/.ssh/config` and host key checks are the same as for shells.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const SETSTAT: u8 = 9;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

const STATUS_OK: u32 = 0;
const STATUS_EOF: u32 = 1;
const STATUS_NO_SUCH_FILE: u32 = 2;

const OPEN_READ: u32 = 0x01;
const OPEN_WRITE: u32 = 0x02;
const OPEN_CREATE: u32 = 0x08;
const OPEN_TRUNCATE: u32 = 0x10;

const CHUNK: u32 = 32 * 1024;
/// Requests in flight, which matters on links with high latency.
const READ_WINDOW: usize = 32;
const WRITE_WINDOW: usize = 16;
const MAX_PACKET: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
/// The largest file that the built-in viewer and editor open.
pub const EDIT_LIMIT: u64 = 2 * 1024 * 1024;

/// A folder for temporary files that only this user can enter.
fn private_temp_dir() -> Result<std::path::PathBuf> {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xtemir-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&dir)
        .with_context(|| format!("cannot create {}", dir.display()))?;
    Ok(dir)
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Attributes {
    pub size: u64,
    pub permissions: u32,
    pub modified: u32,
    pub uid: u32,
    pub gid: u32,
}

impl Attributes {
    pub fn is_dir(&self) -> bool {
        self.permissions & 0o170000 == 0o040000
    }
    pub fn is_link(&self) -> bool {
        self.permissions & 0o170000 == 0o120000
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub attributes: Attributes,
}

/// How many bytes at the end of a part file are read again from the other
/// side before a transfer goes on from there: they must be the same.
const RESUME_CHECK: u64 = 64 * 1024;

/// Why a transfer stopped on the user's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The whole transfer.
    Cancelled,
    /// Only the file being moved; the next one follows.
    Skipped,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Stop::Cancelled => "cancelled",
            Stop::Skipped => "skipped",
        })
    }
}

impl std::error::Error for Stop {}

/// One file of a transfer.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub local: std::path::PathBuf,
    pub remote: String,
    pub upload: bool,
    pub size: u64,
}

/// How a file of a transfer ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done,
    /// Skipped by the user; what came already is kept to go on later.
    Skipped,
    /// Left as it was: the other side has it already (a rule or an answer).
    Kept,
    /// Stopped by a cancel or a lost connection; it can go on later.
    Interrupted,
    Failed(String),
}

/// What happens to the files of a transfer.
#[derive(Clone, Debug, PartialEq)]
pub enum FileEvent {
    /// A file starts; `from` bytes of it were there already (resumed).
    Start(Job, u64),
    End(Job, Outcome),
}

/// What goes wrong with one thing inside a folder (no right to read it, gone
/// by now) is told and the rest goes on; a cancel or a lost connection ends
/// the transfer, and so does everything when nobody listens.
pub(crate) fn go_on(
    e: anyhow::Error,
    broken: bool,
    job: Job,
    progress: &mut Progress,
) -> Result<()> {
    if broken || e.is::<Stop>() || progress.files.is_none() {
        return Err(e);
    }
    progress.event(FileEvent::End(job, Outcome::Failed(format!("{e:#}"))));
    Ok(())
}

/// Counts the files under `local` in the order an upload takes them.
pub fn scan_local(
    local: &Path,
    name: &str,
    progress: &mut Progress,
    out: &mut Vec<(String, u64)>,
    counting: &mut dyn FnMut(u64),
    depth: usize,
) -> Result<()> {
    Client::<std::io::Empty, std::io::Sink>::scan_local(local, name, progress, out, counting, depth)
}

/// The most results a search gives.
pub const FIND_LIMIT: usize = 2000;

/// Whether a file name fits what was typed: a part of the name, or a pattern
/// with `*` and `?`; capitals do not matter.
pub fn name_matches(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.trim().to_lowercase();
    if pattern.is_empty() {
        return false;
    }
    if !pattern.contains(['*', '?']) {
        return name.contains(&pattern);
    }
    let (n, p): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while i < n.len() {
        if j < p.len() && (p[j] == '?' || p[j] == n[i]) {
            i += 1;
            j += 1;
        } else if j < p.len() && p[j] == '*' {
            star = Some(j);
            mark = i;
            j += 1;
        } else if let Some(s) = star {
            j = s + 1;
            mark += 1;
            i = mark;
        } else {
            return false;
        }
    }
    p[j..].iter().all(|&c| c == '*')
}

/// One file in the comparison of two folders: what each side has.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    /// Path from the compared folder on, `a/b.txt`.
    pub rel: String,
    /// Size and time here, when the file is here.
    pub local: Option<(u64, i64)>,
    pub remote: Option<(u64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKind {
    Upload,
    Download,
    DeleteLocal,
    DeleteRemote,
}

/// A step of a sync.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncOp {
    pub rel: String,
    pub kind: SyncKind,
    pub size: u64,
}

/// A file that is there already, on the side it would go to.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub name: String,
    /// Where the file would go (a path on the server, or here).
    pub target: String,
    pub upload: bool,
    /// Size and time of change (seconds) on this computer.
    pub local: (u64, i64),
    /// The same on the server.
    pub remote: (u64, i64),
}

impl Conflict {
    /// (size, time) of what is sent, and of what is there.
    pub fn source_target(&self) -> ((u64, i64), (u64, i64)) {
        if self.upload {
            (self.local, self.remote)
        } else {
            (self.remote, self.local)
        }
    }
}

/// What to do with a file that is there already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Overwrite,
    Skip,
    /// Go on from the part that is there (a cut-off copy).
    Resume,
    /// Keep both: the new one gets another name.
    Rename,
    /// End the whole transfer.
    Abort,
}

/// Size and time of change (seconds) of a file here.
pub fn local_stamp(path: &Path) -> (u64, i64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let time = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    (meta.len(), time)
}

/// `name (1).ext`, `name (2).ext`, … : the first one for which `free` is true.
pub(crate) fn another_name(name: &str, mut free: impl FnMut(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|candidate| free(candidate))
        .unwrap_or_else(|| name.to_string())
}

/// Reports bytes moved and lets the user cancel, pause or skip a file.
pub struct Progress<'a> {
    pub cancel: &'a AtomicBool,
    pub report: &'a mut dyn FnMut(&str, u64, u64),
    /// While set, the transfer waits.
    pub pause: Option<&'a AtomicBool>,
    /// Set: the file being moved is left (and kept for later).
    pub skip: Option<&'a AtomicBool>,
    /// Hears when each file starts and ends. With it, a file that fails does
    /// not stop the others; without it, the first error ends the transfer.
    pub files: Option<&'a mut dyn FnMut(FileEvent)>,
    /// Asked when a file is there already; without it, files are replaced.
    pub decide: Option<&'a mut dyn FnMut(&Conflict) -> Choice>,
}

impl<'a> Progress<'a> {
    /// Only reports bytes and hears a cancel.
    pub fn new(cancel: &'a AtomicBool, report: &'a mut dyn FnMut(&str, u64, u64)) -> Self {
        Self {
            cancel,
            report,
            pause: None,
            skip: None,
            files: None,
            decide: None,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled.into());
            }
            if self.skip.is_some_and(|s| s.load(Ordering::Relaxed)) {
                return Err(Stop::Skipped.into());
            }
            if !self.pause.is_some_and(|p| p.load(Ordering::Relaxed)) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    pub(crate) fn event(&mut self, event: FileEvent) {
        if let Some(files) = self.files.as_mut() {
            files(event);
        }
    }

    /// A new file: a skip meant for the one before is forgotten.
    pub(crate) fn start_file(&self) {
        if let Some(skip) = self.skip {
            skip.store(false, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
struct Packet(Vec<u8>);

impl Packet {
    fn u32(mut self, v: u32) -> Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn u64(mut self, v: u64) -> Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn bytes(mut self, v: &[u8]) -> Self {
        self = self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    fn str(self, v: &str) -> Self {
        self.bytes(v.as_bytes())
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() {
            bail!("truncated SFTP packet");
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    fn attributes(&mut self) -> Result<Attributes> {
        let mut a = Attributes::default();
        let flags = self.u32()?;
        if flags & 0x1 != 0 {
            a.size = self.u64()?;
        }
        if flags & 0x2 != 0 {
            a.uid = self.u32()?;
            a.gid = self.u32()?;
        }
        if flags & 0x4 != 0 {
            a.permissions = self.u32()?;
        }
        if flags & 0x8 != 0 {
            self.u32()?;
            a.modified = self.u32()?;
        }
        if flags & 0x8000_0000 != 0 {
            for _ in 0..self.u32()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Ok(a)
    }
}

/// Text mode applies to this file: always in `ascii`, by its ending in `auto`.
fn ascii_for(path: &Path) -> bool {
    let options = crate::files::session::options();
    match options.mode.as_str() {
        "ascii" => true,
        "auto" => {
            const TEXT: [&str; 22] = [
                "txt", "conf", "cfg", "ini", "log", "sh", "md", "csv", "json", "yml", "yaml",
                "xml", "html", "css", "js", "py", "rs", "toml", "c", "h", "cpp", "sql",
            ];
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| TEXT.contains(&e.to_lowercase().as_str()))
        }
        _ => false,
    }
}

/// Copies a text file changing the line ends: to CR LF, or to LF alone.
fn convert_newlines(from: &Path, to: &Path, crlf: bool) -> std::io::Result<()> {
    let mut reader = std::io::BufReader::new(std::fs::File::open(from)?);
    let mut writer = std::io::BufWriter::new(std::fs::File::create(to)?);
    let mut buffer = vec![0u8; 64 * 1024];
    let mut after_cr = false;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        for &b in &buffer[..n] {
            if crlf {
                if b == b'\n' && !after_cr {
                    writer.write_all(b"\r")?;
                }
                writer.write_all(&[b])?;
                after_cr = b == b'\r';
            } else {
                if after_cr && b != b'\n' {
                    writer.write_all(b"\r")?;
                }
                after_cr = b == b'\r';
                if !after_cr {
                    writer.write_all(&[b])?;
                }
            }
        }
    }
    if !crlf && after_cr {
        writer.write_all(b"\r")?;
    }
    writer.flush()
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".into(),
        Some((head, _)) => head.into(),
    }
}

/// A name from the server becomes a local file name only if it cannot
/// point anywhere outside the destination folder.
pub fn safe_local_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    let windows_unsafe = cfg!(windows)
        && (device
            || name.ends_with(['.', ' '])
            || name.contains([':', '*', '?', '"', '<', '>', '|']));
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
        || windows_unsafe)
}

pub struct Client<R, W> {
    reader: R,
    writer: W,
    next_id: u32,
    /// Reading or writing the connection failed: it cannot be used any more.
    broken: bool,
}

impl<R: Read, W: Write> Client<R, W> {
    pub fn new(reader: R, writer: W) -> Result<Self> {
        let mut client = Self {
            reader,
            writer,
            next_id: 0,
            broken: false,
        };
        client.write_packet(INIT, &3u32.to_be_bytes())?;
        let (kind, _) = client.read_packet()?;
        if kind != VERSION {
            bail!("the server does not speak SFTP");
        }
        Ok(client)
    }

    /// The connection failed; nothing more can be sent over it.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    fn write_packet(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        let result = self.write_raw(kind, body);
        self.broken |= result.is_err();
        result
    }

    fn write_raw(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        let mut out = Vec::with_capacity(body.len() + 5);
        out.extend((body.len() as u32 + 1).to_be_bytes());
        out.push(kind);
        out.extend_from_slice(body);
        self.writer.write_all(&out)?;
        self.writer.flush()?;
        Ok(())
    }

    fn read_packet(&mut self) -> Result<(u8, Vec<u8>)> {
        let result = self.read_raw();
        self.broken |= result.is_err();
        result
    }

    fn read_raw(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut head = [0u8; 4];
        self.reader
            .read_exact(&mut head)
            .context("connection closed")?;
        let length = u32::from_be_bytes(head) as usize;
        if length == 0 || length > MAX_PACKET {
            // Usually a login script that prints text on the server.
            bail!("unexpected data from the server");
        }
        let mut data = vec![0; length];
        self.reader.read_exact(&mut data)?;
        let kind = data.remove(0);
        Ok((kind, data))
    }

    fn send(&mut self, kind: u8, packet: Packet) -> Result<u32> {
        self.next_id = self.next_id.wrapping_add(1);
        let mut body = self.next_id.to_be_bytes().to_vec();
        body.extend(packet.0);
        self.write_packet(kind, &body)?;
        Ok(self.next_id)
    }

    /// Next reply as (kind, request id, rest).
    fn receive(&mut self) -> Result<(u8, u32, Vec<u8>)> {
        let (kind, mut data) = self.read_packet()?;
        if data.len() < 4 {
            bail!("truncated SFTP packet");
        }
        let rest = data.split_off(4);
        Ok((
            kind,
            u32::from_be_bytes(data.try_into().unwrap_or_default()),
            rest,
        ))
    }

    fn call(&mut self, kind: u8, packet: Packet) -> Result<(u8, Vec<u8>)> {
        let id = self.send(kind, packet)?;
        loop {
            // A failed transfer leaves replies queued: skip those.
            let (kind, reply_id, data) = self.receive()?;
            if reply_id == id {
                return Ok((kind, data));
            }
        }
    }

    fn status(data: &[u8]) -> Result<(u32, String)> {
        let mut r = Reader(data);
        let code = r.u32()?;
        let message = r.string().unwrap_or_default();
        Ok((code, message))
    }

    fn failure(kind: u8, data: &[u8]) -> anyhow::Error {
        match Self::status(data) {
            Ok((code, message)) if kind == STATUS => anyhow!("{message} (SFTP status {code})"),
            _ => anyhow!("unexpected SFTP reply"),
        }
    }

    fn expect_ok(&mut self, kind: u8, packet: Packet) -> Result<()> {
        let (kind, data) = self.call(kind, packet)?;
        if kind == STATUS && Self::status(&data)?.0 == STATUS_OK {
            return Ok(());
        }
        Err(Self::failure(kind, &data))
    }

    fn expect_handle(&mut self, kind: u8, packet: Packet) -> Result<Vec<u8>> {
        let (kind, data) = self.call(kind, packet)?;
        if kind == HANDLE {
            return Ok(Reader(&data).bytes()?.to_vec());
        }
        Err(Self::failure(kind, &data))
    }

    fn close(&mut self, handle: &[u8]) -> Result<()> {
        self.expect_ok(CLOSE, Packet::default().bytes(handle))
    }

    pub fn real_path(&mut self, path: &str) -> Result<String> {
        let (kind, data) = self.call(REALPATH, Packet::default().str(path))?;
        if kind == NAME {
            let mut r = Reader(&data);
            if r.u32()? >= 1 {
                return r.string();
            }
        }
        Err(Self::failure(kind, &data))
    }

    fn attributes(&mut self, request: u8, path: &str) -> Result<Option<Attributes>> {
        let (kind, data) = self.call(request, Packet::default().str(path))?;
        match kind {
            ATTRS => Ok(Some(Reader(&data).attributes()?)),
            STATUS if Self::status(&data)?.0 == STATUS_NO_SUCH_FILE => Ok(None),
            _ => Err(Self::failure(kind, &data)),
        }
    }

    /// Follows symbolic links.
    pub fn stat(&mut self, path: &str) -> Result<Option<Attributes>> {
        self.attributes(STAT, path)
    }

    #[cfg(test)]
    pub fn exists(&mut self, path: &str) -> Result<bool> {
        Ok(self.attributes(LSTAT, path)?.is_some())
    }

    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>> {
        let handle = self.expect_handle(OPENDIR, Packet::default().str(path))?;
        let mut entries = Vec::new();
        loop {
            let (kind, data) = self.call(READDIR, Packet::default().bytes(&handle))?;
            if kind == STATUS && Self::status(&data)?.0 == STATUS_EOF {
                break;
            }
            if kind != NAME {
                return Err(Self::failure(kind, &data));
            }
            let mut r = Reader(&data);
            for _ in 0..r.u32()? {
                let name = r.string()?;
                r.bytes()?; // The `ls -l` style line.
                let attributes = r.attributes()?;
                if name != "." && name != ".." {
                    entries.push(Entry { name, attributes });
                }
            }
        }
        self.close(&handle)?;
        Ok(entries)
    }

    pub fn mkdir(&mut self, path: &str) -> Result<()> {
        self.expect_ok(MKDIR, Packet::default().str(path).u32(0))
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        self.expect_ok(RENAME, Packet::default().str(from).str(to))
    }

    pub fn remove_file(&mut self, path: &str) -> Result<()> {
        self.expect_ok(REMOVE, Packet::default().str(path))
    }

    /// Only removes empty folders.
    pub fn remove_dir(&mut self, path: &str) -> Result<()> {
        self.expect_ok(RMDIR, Packet::default().str(path))
    }

    pub fn set_permissions(&mut self, path: &str, mode: u32) -> Result<()> {
        // Flag 4: only the permissions follow.
        self.expect_ok(SETSTAT, Packet::default().str(path).u32(0x4).u32(mode))
    }

    /// Sets owner and group (numeric ids) and the permissions together.
    pub fn set_attrs(
        &mut self,
        path: &str,
        owner: Option<(u32, u32)>,
        mode: Option<u32>,
    ) -> Result<()> {
        let mut flags = 0;
        if owner.is_some() {
            flags |= 0x2;
        }
        if mode.is_some() {
            flags |= 0x4;
        }
        if flags == 0 {
            return Ok(());
        }
        let mut p = Packet::default().str(path).u32(flags);
        if let Some((uid, gid)) = owner {
            p = p.u32(uid).u32(gid);
        }
        if let Some(mode) = mode {
            p = p.u32(mode);
        }
        self.expect_ok(SETSTAT, p)
    }

    /// Changes rights and owner of a path, and of everything below it when `recursive`.
    pub fn change_attrs(
        &mut self,
        path: &str,
        owner: Option<(u32, u32)>,
        mode: Option<u32>,
        recursive: bool,
        depth: usize,
    ) -> Result<()> {
        self.set_attrs(path, owner, mode)?;
        if recursive && depth < MAX_DEPTH {
            let is_dir = self.attributes(LSTAT, path)?.is_some_and(|a| a.is_dir());
            if is_dir {
                for entry in self.list(path)? {
                    if entry.name.contains('/') || entry.attributes.is_link() {
                        continue;
                    }
                    let child = join(path, &entry.name);
                    // Files keep their own execute bits.
                    let m = mode.map(|m| {
                        if entry.attributes.is_dir() {
                            m
                        } else {
                            (m & !0o111) | (entry.attributes.permissions & 0o111)
                        }
                    });
                    self.change_attrs(&child, owner, m, true, depth + 1)?;
                }
            }
        }
        Ok(())
    }

    /// Size of a file or folder: (bytes, files, folders), links not followed.
    pub fn disk_use(&mut self, path: &str, depth: usize) -> Result<(u64, u64, u64)> {
        let Some(a) = self.attributes(LSTAT, path)? else {
            return Ok((0, 0, 0));
        };
        if !a.is_dir() {
            return Ok((a.size, 1, 0));
        }
        let (mut bytes, mut files, mut dirs) = (0, 0, 1);
        if depth < MAX_DEPTH {
            for entry in self.list(path)? {
                if entry.name.contains('/') {
                    continue;
                }
                let e = &entry.attributes;
                if e.is_dir() {
                    let (b, f, d) = self.disk_use(&join(path, &entry.name), depth + 1)?;
                    bytes += b;
                    files += f;
                    dirs += d;
                } else {
                    bytes += e.size;
                    files += 1;
                }
            }
        }
        Ok((bytes, files, dirs))
    }

    /// Deletes a file, a link or a folder with everything in it.
    /// Links are removed themselves, never what they point to.
    pub fn remove_all(&mut self, path: &str, progress: &mut Progress) -> Result<()> {
        self.remove_at(path, progress, 0)
    }

    fn remove_at(&mut self, path: &str, progress: &mut Progress, depth: usize) -> Result<()> {
        progress.check()?;
        (progress.report)(path, 0, 0);
        let attributes = self
            .attributes(LSTAT, path)?
            .context("file no longer exists")?;
        if !attributes.is_dir() {
            return self.remove_file(path);
        }
        if depth > MAX_DEPTH {
            bail!("folders are nested too deeply: {path}");
        }
        for entry in self.list(path)? {
            // A name with a slash would lead out of this folder.
            if entry.name.contains('/') {
                bail!("unexpected file name from the server");
            }
            self.remove_at(&join(path, &entry.name), progress, depth + 1)?;
        }
        self.remove_dir(path)
    }

    /// Reads `length` bytes at `offset` of an open file (fewer at its end).
    fn read_at(&mut self, handle: &[u8], offset: u64, length: u64) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        while (out.len() as u64) < length {
            let at = offset + out.len() as u64;
            let want = (length - out.len() as u64).min(u64::from(CHUNK)) as u32;
            let (kind, data) =
                self.call(READ, Packet::default().bytes(handle).u64(at).u32(want))?;
            match kind {
                DATA => {
                    let bytes = Reader(&data).bytes()?;
                    if bytes.is_empty() || bytes.len() > want as usize {
                        bail!("bad data length from the server");
                    }
                    out.extend_from_slice(bytes);
                }
                STATUS if Self::status(&data)?.0 == STATUS_EOF => break,
                _ => return Err(Self::failure(kind, &data)),
            }
        }
        Ok(out)
    }

    /// Where a download into `part` goes on: its length, when the end of it
    /// is the same as that part of the remote file; else 0.
    fn download_resume_point(&mut self, handle: &[u8], part: &Path, total: u64) -> Result<u64> {
        let have = match std::fs::metadata(part) {
            Ok(meta) if meta.is_file() => meta.len(),
            _ => return Ok(0),
        };
        if have == 0 || have > total {
            return Ok(0);
        }
        let check = have.min(RESUME_CHECK);
        let theirs = self.read_at(handle, have - check, check)?;
        let mut ours = vec![0; check as usize];
        let mut file = std::fs::File::open(part)?;
        file.seek(SeekFrom::Start(have - check))?;
        file.read_exact(&mut ours)?;
        Ok(if theirs == ours { have } else { 0 })
    }

    /// Downloads a file into `local` through `local.part`. A part that a
    /// download left before is gone on from, when its end matches.
    fn download_file(&mut self, remote: &str, local: &Path, progress: &mut Progress) -> Result<()> {
        progress.start_file();
        let found = self.stat(remote)?;
        let total = found.map_or(0, |a| a.size);
        let modified = found.map_or(0, |a| a.modified);
        let handle =
            self.expect_handle(OPEN, Packet::default().str(remote).u32(OPEN_READ).u32(0))?;
        let mut part = local.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let result = self
            .download_resume_point(&handle, &part, total)
            .and_then(|start| {
                progress.event(FileEvent::Start(
                    Job {
                        local: local.to_path_buf(),
                        remote: remote.to_string(),
                        upload: false,
                        size: total,
                    },
                    start,
                ));
                self.receive_into(&handle, &part, remote, total, start, progress)
            });
        if result.is_err() {
            // The part stays, to go on from later; an empty one goes.
            if std::fs::metadata(&part).is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(&part);
            }
            if !self.broken {
                let _ = self.close(&handle);
            }
            return result;
        }
        self.close(&handle)?;
        let options = crate::files::session::options();
        let text = cfg!(windows) && ascii_for(local);
        if text {
            let mut done = part.clone().into_os_string();
            done.push(".text");
            let done = std::path::PathBuf::from(done);
            convert_newlines(&part, &done, true)?;
            std::fs::rename(&done, &part)?;
        }
        std::fs::rename(&part, local)?;
        if options.mtime
            && modified > 0
            && let Ok(file) = std::fs::OpenOptions::new().write(true).open(local)
        {
            let _ = file.set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(modified)),
            );
        }
        if options.verify && !text {
            self.verify(local, remote, total, progress)?;
        }
        Ok(())
    }

    fn receive_into(
        &mut self,
        handle: &[u8],
        part: &Path,
        name: &str,
        total: u64,
        start: u64,
        progress: &mut Progress,
    ) -> Result<()> {
        let mut file = if start > 0 {
            let file = std::fs::OpenOptions::new().write(true).open(part);
            let file = file.with_context(|| format!("cannot write {}", part.display()))?;
            file.set_len(start)?;
            file
        } else {
            std::fs::File::create(part)
                .with_context(|| format!("cannot write {}", part.display()))?
        };
        let read = |client: &mut Self, offset: u64, length: u32| {
            client.send(
                READ,
                Packet::default().bytes(handle).u64(offset).u32(length),
            )
        };
        let mut pending: HashMap<u32, (u64, u32)> = HashMap::new();
        let (mut next, mut done, mut end) = (start, start, false);
        (progress.report)(name, done, total);
        loop {
            progress.check()?;
            while !end && pending.len() < READ_WINDOW {
                let id = read(self, next, CHUNK)?;
                pending.insert(id, (next, CHUNK));
                next += u64::from(CHUNK);
            }
            if pending.is_empty() {
                return Ok(());
            }
            let (kind, id, data) = self.receive()?;
            // A reply to a transfer that was stopped before.
            let Some((offset, length)) = pending.remove(&id) else {
                continue;
            };
            match kind {
                DATA => {
                    let bytes = Reader(&data).bytes()?;
                    if bytes.is_empty() || bytes.len() > length as usize {
                        bail!("bad data length from the server");
                    }
                    file.seek(SeekFrom::Start(offset))?;
                    file.write_all(bytes)?;
                    done += bytes.len() as u64;
                    (progress.report)(name, done, total);
                    // A short read: ask for the rest of this block.
                    let got = bytes.len() as u32;
                    if got < length {
                        let rest = (offset + u64::from(got), length - got);
                        let id = read(self, rest.0, rest.1)?;
                        pending.insert(id, rest);
                    }
                }
                STATUS if Self::status(&data)?.0 == STATUS_EOF => end = true,
                _ => return Err(Self::failure(kind, &data)),
            }
        }
    }

    /// Where an upload into the remote `part` goes on: its length, when its
    /// end is the same as that part of the local file; else 0.
    fn upload_resume_point(
        &mut self,
        file: &mut std::fs::File,
        part: &str,
        total: u64,
    ) -> Result<u64> {
        let Some(attributes) = self.stat(part)? else {
            return Ok(0);
        };
        let have = attributes.size;
        if attributes.is_dir() || have == 0 || have > total {
            return Ok(0);
        }
        let check = have.min(RESUME_CHECK);
        let handle = self.expect_handle(OPEN, Packet::default().str(part).u32(OPEN_READ).u32(0))?;
        let theirs = self.read_at(&handle, have - check, check);
        self.close(&handle)?;
        let mut ours = vec![0; check as usize];
        file.seek(SeekFrom::Start(have - check))?;
        file.read_exact(&mut ours)?;
        Ok(if theirs? == ours { have } else { 0 })
    }

    /// Puts `from` in the place of `to`, which may exist; `to` keeps its
    /// rights.
    fn replace(&mut self, from: &str, to: &str) -> Result<()> {
        let old = self.stat(to)?;
        if let Some(old) = &old {
            if old.is_dir() {
                bail!("{to} is a folder");
            }
            let _ = self.set_permissions(from, old.permissions & 0o7777);
        }
        if self.rename(from, to).is_ok() {
            return Ok(());
        }
        // SFTP 3 does not rename over a file.
        if old.is_some() {
            self.remove_file(to)?;
        }
        self.rename(from, to)
    }

    /// Uploads a file. With `via_part` it goes to `remote.part` first, which
    /// is gone on from when an upload left it before, and then takes the
    /// place of `remote`; else `remote` is written in place (its rights stay).
    fn upload_file(
        &mut self,
        local: &Path,
        remote: &str,
        progress: &mut Progress,
        via_part: bool,
    ) -> Result<()> {
        // Text mode: the line ends are changed in a copy that is sent instead.
        if ascii_for(local) {
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let temp = std::env::temp_dir().join(format!("xtemir-text-{}-{n}", std::process::id()));
            convert_newlines(local, &temp, false)
                .with_context(|| format!("cannot read {}", local.display()))?;
            let result = self.upload_from(local, &temp, remote, progress, via_part);
            let _ = std::fs::remove_file(&temp);
            return result;
        }
        self.upload_from(local, local, remote, progress, via_part)
    }

    /// Sends `source` as the file `local` (they differ in text mode).
    fn upload_from(
        &mut self,
        local: &Path,
        source: &Path,
        remote: &str,
        progress: &mut Progress,
        via_part: bool,
    ) -> Result<()> {
        progress.start_file();
        let mut file = std::fs::File::open(source)
            .with_context(|| format!("cannot read {}", local.display()))?;
        let total = file.metadata()?.len();
        let part = format!("{remote}.part");
        let (target, start) = if via_part {
            let start = self.upload_resume_point(&mut file, &part, total)?;
            (part.as_str(), start)
        } else {
            (remote, 0)
        };
        let flags = if start > 0 {
            OPEN_WRITE
        } else {
            OPEN_WRITE | OPEN_CREATE | OPEN_TRUNCATE
        };
        let handle = self.expect_handle(OPEN, Packet::default().str(target).u32(flags).u32(0))?;
        progress.event(FileEvent::Start(
            Job {
                local: local.to_path_buf(),
                remote: remote.to_string(),
                upload: true,
                size: total,
            },
            start,
        ));
        let result = self.send_from(&mut file, &handle, remote, start, total, progress);
        if result.is_err() {
            if !self.broken {
                let _ = self.close(&handle);
                // A part that got nothing is no use to resume.
                if via_part && self.stat(&part).ok().flatten().is_some_and(|a| a.size == 0) {
                    let _ = self.remove_file(&part);
                }
            }
            return result;
        }
        self.close(&handle)?;
        if via_part {
            self.replace(&part, remote)?;
        }
        let options = crate::files::session::options();
        if options.mtime
            && let Ok(modified) = std::fs::metadata(local).and_then(|m| m.modified())
            && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
        {
            // A server that refuses to set the time still has the file.
            let _ = self.expect_ok(
                SETSTAT,
                Packet::default()
                    .str(remote)
                    .u32(0x8)
                    .u32(since.as_secs() as u32)
                    .u32(since.as_secs() as u32),
            );
        }
        if options.verify {
            self.verify(source, remote, total, progress)?;
        }
        Ok(())
    }

    /// Reads the remote file back and compares its SHA-256 with the local one.
    fn verify(
        &mut self,
        local: &Path,
        remote: &str,
        total: u64,
        progress: &mut Progress,
    ) -> Result<()> {
        use sha2::{Digest, Sha256};
        let mut mine = Sha256::new();
        let mut file = std::fs::File::open(local)?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            mine.update(&buffer[..n]);
        }
        let handle =
            self.expect_handle(OPEN, Packet::default().str(remote).u32(OPEN_READ).u32(0))?;
        let mut theirs = Sha256::new();
        let mut offset = 0;
        let mut outcome = Ok(());
        while offset < total {
            if let Err(e) = progress.check() {
                outcome = Err(e);
                break;
            }
            match self.read_at(&handle, offset, (1024u64 * 1024).min(total - offset)) {
                Ok(data) if !data.is_empty() => {
                    theirs.update(&data);
                    offset += data.len() as u64;
                }
                Ok(_) => break,
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            }
        }
        if !self.broken {
            let _ = self.close(&handle);
        }
        outcome?;
        if mine.finalize() != theirs.finalize() {
            bail!("the checksum of the copy is not the same as of the original");
        }
        Ok(())
    }

    fn send_from(
        &mut self,
        file: &mut std::fs::File,
        handle: &[u8],
        name: &str,
        start: u64,
        total: u64,
        progress: &mut Progress,
    ) -> Result<()> {
        file.seek(SeekFrom::Start(start))?;
        let mut buffer = vec![0; CHUNK as usize];
        let mut pending: HashMap<u32, u64> = HashMap::new();
        let (mut offset, mut done, mut end) = (start, start, false);
        (progress.report)(name, done, total);
        loop {
            progress.check()?;
            while !end && pending.len() < WRITE_WINDOW {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    end = true;
                    break;
                }
                let packet = Packet::default()
                    .bytes(handle)
                    .u64(offset)
                    .bytes(&buffer[..n]);
                pending.insert(self.send(WRITE, packet)?, n as u64);
                offset += n as u64;
            }
            if pending.is_empty() {
                return Ok(());
            }
            let (kind, id, data) = self.receive()?;
            // A reply to a transfer that was stopped before.
            let Some(length) = pending.remove(&id) else {
                continue;
            };
            if kind != STATUS || Self::status(&data)?.0 != STATUS_OK {
                return Err(Self::failure(kind, &data));
            }
            done += length;
            (progress.report)(name, done, total);
        }
    }

    /// Runs one file of a transfer. With a listener in `progress`, a file
    /// that fails or is skipped is told and the transfer goes on; a cancel or
    /// a lost connection still ends it.
    fn one_file(
        &mut self,
        job: Job,
        progress: &mut Progress,
        run: impl FnOnce(&mut Self, &mut Progress) -> Result<()>,
    ) -> Result<()> {
        let result = run(self, progress);
        if progress.files.is_none() {
            return result;
        }
        let Err(e) = result else {
            progress.event(FileEvent::End(job, Outcome::Done));
            return Ok(());
        };
        match e.downcast_ref::<Stop>() {
            Some(Stop::Skipped) => {
                progress.start_file();
                progress.event(FileEvent::End(job, Outcome::Skipped));
                Ok(())
            }
            Some(Stop::Cancelled) => {
                progress.event(FileEvent::End(job, Outcome::Interrupted));
                Err(e)
            }
            None if self.broken => {
                progress.event(FileEvent::End(job, Outcome::Interrupted));
                Err(e)
            }
            None => {
                progress.event(FileEvent::End(job, Outcome::Failed(format!("{e:#}"))));
                Ok(())
            }
        }
    }

    /// Reads a small file into memory.
    pub fn read_file(
        &mut self,
        remote: &str,
        limit: u64,
        progress: &mut Progress,
    ) -> Result<Vec<u8>> {
        let size = self.stat(remote)?.map_or(0, |a| a.size);
        if size > limit {
            bail!("the file is larger than {} MB", limit / (1024 * 1024));
        }
        let dir = private_temp_dir()?;
        let temp = dir.join("file");
        let result = self
            .download_file(remote, &temp, progress)
            .and_then(|()| std::fs::read(&temp).map_err(Into::into));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// Replaces the contents of a remote file (its rights stay as they are).
    pub fn write_file(&mut self, remote: &str, data: &[u8], progress: &mut Progress) -> Result<()> {
        let dir = private_temp_dir()?;
        let temp = dir.join("file");
        let result = std::fs::write(&temp, data)
            .map_err(anyhow::Error::from)
            .and_then(|()| self.upload_file(&temp, remote, progress, false));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// Counts the files under `remote` (a file or a folder), in the order a
    /// download takes them: (name from the top item on, size). Links are not
    /// followed.
    pub fn scan_remote(
        &mut self,
        remote: &str,
        name: &str,
        progress: &mut Progress,
        out: &mut Vec<(String, u64)>,
        counting: &mut dyn FnMut(u64),
        depth: usize,
    ) -> Result<()> {
        progress.check()?;
        if !safe_local_name(name) || depth > MAX_DEPTH {
            return Ok(());
        }
        let attributes = self.stat(remote)?.context("file no longer exists")?;
        if !attributes.is_dir() {
            out.push((name.to_string(), attributes.size));
            counting(out.len() as u64);
            return Ok(());
        }
        let mut entries = self.list(remote)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for entry in entries {
            if entry.attributes.is_link() || crate::files::session::excluded(&entry.name) {
                continue;
            }
            let inner = format!("{name}/{}", entry.name);
            let child = join(remote, &entry.name);
            let scanned = self.scan_remote(&child, &inner, progress, out, counting, depth + 1);
            // What cannot be read is told when its turn comes.
            if let Err(e) = scanned
                && (self.broken || e.is::<Stop>())
            {
                return Err(e);
            }
        }
        Ok(())
    }

    /// Downloads a file or a whole folder into `local_dir`.
    /// Returns the number of items skipped (links and unsafe names).
    pub fn download(
        &mut self,
        remote: &str,
        name: &str,
        local_dir: &Path,
        progress: &mut Progress,
    ) -> Result<usize> {
        self.download_at(remote, name, local_dir, progress, 0)
    }

    fn download_at(
        &mut self,
        remote: &str,
        name: &str,
        local_dir: &Path,
        progress: &mut Progress,
        depth: usize,
    ) -> Result<usize> {
        progress.check()?;
        if !safe_local_name(name) || depth > MAX_DEPTH {
            return Ok(1);
        }
        let mut local = local_dir.join(name);
        let attributes = self.stat(remote)?.context("file no longer exists")?;
        if !attributes.is_dir() {
            let mut job = Job {
                local: local.clone(),
                remote: remote.to_string(),
                upload: false,
                size: attributes.size,
            };
            if let Some(decide) = progress.decide.as_mut()
                && let Ok(meta) = std::fs::metadata(&local)
                && meta.is_file()
            {
                let conflict = Conflict {
                    name: name.to_string(),
                    target: local.display().to_string(),
                    upload: false,
                    local: local_stamp(&local),
                    remote: (attributes.size, attributes.modified.into()),
                };
                match decide(&conflict) {
                    Choice::Overwrite => {}
                    Choice::Skip => {
                        progress.event(FileEvent::End(job, Outcome::Kept));
                        return Ok(0);
                    }
                    Choice::Resume => {
                        // The cut-off copy becomes the part file to go on from.
                        let mut part = local.clone().into_os_string();
                        part.push(".part");
                        if !Path::new(&part).exists() {
                            let _ = std::fs::rename(&local, &part);
                        }
                    }
                    Choice::Rename => {
                        let renamed =
                            another_name(name, |n| local_dir.join(n).symlink_metadata().is_err());
                        local = local_dir.join(renamed);
                        job.local = local.clone();
                    }
                    Choice::Abort => return Err(Stop::Cancelled.into()),
                }
            }
            self.one_file(job, progress, |client, progress| {
                client.download_file(remote, &local, progress)
            })?;
            return Ok(0);
        }
        std::fs::create_dir_all(&local)?;
        let mut skipped = 0;
        let mut entries = self.list(remote)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for entry in entries {
            if crate::files::session::excluded(&entry.name) {
                continue;
            }
            // Links inside a folder could loop or lead anywhere.
            if entry.attributes.is_link() {
                skipped += 1;
                continue;
            }
            let child = join(remote, &entry.name);
            match self.download_at(&child, &entry.name, &local, progress, depth + 1) {
                Ok(n) => skipped += n,
                Err(e) => {
                    let job = Job {
                        local: local.join(&entry.name),
                        remote: child,
                        upload: false,
                        size: entry.attributes.size,
                    };
                    go_on(e, self.broken, job, progress)?;
                }
            }
        }
        Ok(skipped)
    }

    /// All files of a folder here: path from the folder on -> (size, time).
    fn walk_local(
        dir: &Path,
        rel: &str,
        out: &mut std::collections::BTreeMap<String, (u64, i64)>,
        progress: &mut Progress,
        counting: &mut dyn FnMut(u64),
        depth: usize,
    ) -> Result<()> {
        progress.check()?;
        if depth > MAX_DEPTH {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir)?.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if kind.is_symlink() || crate::files::session::excluded(&name) {
                continue;
            }
            let inner = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                Self::walk_local(&entry.path(), &inner, out, progress, counting, depth + 1)?;
            } else {
                out.insert(inner, local_stamp(&entry.path()));
                counting(out.len() as u64);
            }
        }
        Ok(())
    }

    fn walk_remote(
        &mut self,
        dir: &str,
        rel: &str,
        out: &mut std::collections::BTreeMap<String, (u64, i64)>,
        progress: &mut Progress,
        counting: &mut dyn FnMut(u64),
        depth: usize,
    ) -> Result<()> {
        progress.check()?;
        if depth > MAX_DEPTH {
            return Ok(());
        }
        for entry in self.list(dir)? {
            if entry.attributes.is_link()
                || !safe_local_name(&entry.name)
                || crate::files::session::excluded(&entry.name)
            {
                continue;
            }
            let inner = if rel.is_empty() {
                entry.name.clone()
            } else {
                format!("{rel}/{}", entry.name)
            };
            let path = join(dir, &entry.name);
            if entry.attributes.is_dir() {
                self.walk_remote(&path, &inner, out, progress, counting, depth + 1)?;
            } else {
                out.insert(
                    inner,
                    (entry.attributes.size, i64::from(entry.attributes.modified)),
                );
                counting(out.len() as u64);
            }
        }
        Ok(())
    }

    /// Names in `dir` that fit `pattern`, and in the folders under it when
    /// `recursive`. Gives `true` when it stopped at the limit.
    pub fn find(
        &mut self,
        dir: &str,
        pattern: &str,
        recursive: bool,
        progress: &mut Progress,
        out: &mut Vec<(String, bool, u64)>,
    ) -> Result<bool> {
        let mut todo = vec![(dir.to_string(), 0usize)];
        while let Some((dir, depth)) = todo.pop() {
            progress.check()?;
            let Ok(entries) = self.list(&dir) else {
                continue;
            };
            for entry in entries {
                if entry.attributes.is_link() {
                    continue;
                }
                let path = join(&dir, &entry.name);
                let folder = entry.attributes.is_dir();
                if name_matches(&entry.name, pattern) {
                    if out.len() >= FIND_LIMIT {
                        return Ok(true);
                    }
                    out.push((path.clone(), folder, entry.attributes.size));
                }
                if folder && recursive && depth < 16 {
                    todo.push((path, depth + 1));
                }
            }
        }
        Ok(false)
    }

    /// Compares a folder here with one on the server, file by file.
    pub fn compare(
        &mut self,
        local: &Path,
        remote: &str,
        progress: &mut Progress,
        counting: &mut dyn FnMut(u64),
    ) -> Result<Vec<Diff>> {
        let mut mine = std::collections::BTreeMap::new();
        Self::walk_local(local, "", &mut mine, progress, counting, 0)?;
        let mut theirs = std::collections::BTreeMap::new();
        self.walk_remote(remote, "", &mut theirs, progress, counting, 0)?;
        let mut names: Vec<&String> = mine.keys().chain(theirs.keys()).collect();
        names.sort();
        names.dedup();
        Ok(names
            .into_iter()
            .map(|rel| Diff {
                rel: rel.clone(),
                local: mine.get(rel).copied(),
                remote: theirs.get(rel).copied(),
            })
            .collect())
    }

    /// Makes `dir` and the folders above it, as far as they are missing.
    fn mkdir_p(&mut self, dir: &str) -> Result<()> {
        if dir.is_empty() || dir == "/" || self.stat(dir)?.is_some() {
            return Ok(());
        }
        self.mkdir_p(&parent(dir))?;
        self.mkdir(dir)
    }

    /// Carries out the steps of a sync, file by file.
    pub fn sync(
        &mut self,
        local: &Path,
        remote: &str,
        ops: &[SyncOp],
        progress: &mut Progress,
    ) -> Result<usize> {
        let mut deleted = 0;
        for op in ops {
            progress.check()?;
            let here = local.join(&op.rel);
            let there = join(remote, &op.rel);
            match op.kind {
                SyncKind::Upload => {
                    self.mkdir_p(&parent(&there))?;
                    self.upload_at(&here, &there, progress, 0)?;
                }
                SyncKind::Download => {
                    let dir = here.parent().unwrap_or(local).to_path_buf();
                    std::fs::create_dir_all(&dir)?;
                    let name = op.rel.rsplit('/').next().unwrap_or(&op.rel);
                    self.download_at(&there, name, &dir, progress, 0)?;
                }
                SyncKind::DeleteLocal => {
                    std::fs::remove_file(&here)?;
                    deleted += 1;
                }
                SyncKind::DeleteRemote => {
                    self.remove_file(&there)?;
                    deleted += 1;
                }
            }
        }
        Ok(deleted)
    }

    /// Counts the files under `local` like `scan_remote`, for an upload.
    pub fn scan_local(
        local: &Path,
        name: &str,
        progress: &mut Progress,
        out: &mut Vec<(String, u64)>,
        counting: &mut dyn FnMut(u64),
        depth: usize,
    ) -> Result<()> {
        progress.check()?;
        if depth > MAX_DEPTH {
            return Ok(());
        }
        if !local.is_dir() {
            out.push((
                name.to_string(),
                std::fs::metadata(local).map_or(0, |m| m.len()),
            ));
            counting(out.len() as u64);
            return Ok(());
        }
        let mut names: Vec<String> = std::fs::read_dir(local)?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !crate::files::session::excluded(n))
            .collect();
        names.sort();
        for entry in names {
            let inner = format!("{name}/{entry}");
            let child = local.join(&entry);
            let scanned = Self::scan_local(&child, &inner, progress, out, counting, depth + 1);
            if let Err(e) = scanned
                && e.is::<Stop>()
            {
                return Err(e);
            }
        }
        Ok(())
    }

    /// Uploads a file or a whole folder to the path `remote`.
    pub fn upload(&mut self, local: &Path, remote: &str, progress: &mut Progress) -> Result<usize> {
        self.upload_at(local, remote, progress, 0)
    }

    fn upload_at(
        &mut self,
        local: &Path,
        remote: &str,
        progress: &mut Progress,
        depth: usize,
    ) -> Result<usize> {
        progress.check()?;
        if depth > MAX_DEPTH {
            return Ok(1);
        }
        if !local.is_dir() {
            let mut remote = remote.to_string();
            let mut job = Job {
                local: local.to_path_buf(),
                remote: remote.clone(),
                upload: true,
                size: std::fs::metadata(local).map_or(0, |m| m.len()),
            };
            if progress.decide.is_some()
                && let Some(theirs) = self.stat(&remote)?
                && !theirs.is_dir()
            {
                let conflict = Conflict {
                    name: local
                        .file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
                    target: remote.clone(),
                    upload: true,
                    local: local_stamp(local),
                    remote: (theirs.size, theirs.modified.into()),
                };
                let choice = progress
                    .decide
                    .as_mut()
                    .map_or(Choice::Overwrite, |decide| decide(&conflict));
                match choice {
                    Choice::Overwrite => {}
                    Choice::Skip => {
                        progress.event(FileEvent::End(job, Outcome::Kept));
                        return Ok(0);
                    }
                    Choice::Resume => {
                        // The cut-off copy becomes the part file to go on from.
                        let part = format!("{remote}.part");
                        if self.stat(&part)?.is_none() {
                            self.rename(&remote, &part)?;
                        }
                    }
                    Choice::Rename => {
                        let dir = parent(&remote);
                        let name = remote.rsplit('/').next().unwrap_or_default().to_string();
                        let mut failed = None;
                        let renamed = another_name(&name, |c| match self.stat(&join(&dir, c)) {
                            Ok(found) => found.is_none(),
                            Err(e) => {
                                failed = Some(e);
                                true
                            }
                        });
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        remote = join(&dir, &renamed);
                        job.remote = remote.clone();
                    }
                    Choice::Abort => return Err(Stop::Cancelled.into()),
                }
            }
            self.one_file(job, progress, |client, progress| {
                client.upload_file(local, &remote, progress, true)
            })?;
            return Ok(0);
        }
        if self.stat(remote)?.is_none() {
            self.mkdir(remote)?;
        }
        let mut skipped = 0;
        let mut names = Vec::new();
        for entry in std::fs::read_dir(local)? {
            let entry = entry?;
            match entry.file_name().into_string() {
                Ok(name) if crate::files::session::excluded(&name) => {}
                Ok(name) if !entry.file_type()?.is_symlink() => names.push(name),
                _ => skipped += 1,
            }
        }
        names.sort();
        for name in names {
            let to = join(remote, &name);
            let from = local.join(&name);
            match self.upload_at(&from, &to, progress, depth + 1) {
                Ok(n) => skipped += n,
                Err(e) => {
                    let job = Job {
                        local: from,
                        remote: to,
                        upload: true,
                        size: 0,
                    };
                    go_on(e, self.broken, job, progress)?;
                }
            }
        }
        Ok(skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/x", "a"), "/x/a");
        assert_eq!(parent("/x/a"), "/x");
        assert_eq!(parent("/x"), "/");
        assert_eq!(parent("/"), "/");
    }

    #[test]
    fn hostile_names_are_rejected() {
        for bad in ["", ".", "..", "a/b", "..\\x", "a\nb"] {
            assert!(!safe_local_name(bad), "{bad:?}");
        }
        assert!(safe_local_name("report 2026.txt"));
        assert!(safe_local_name(".bashrc"));
    }

    #[test]
    fn truncated_packets_are_errors() {
        assert!(Reader(&[0, 0, 0, 9, 1]).bytes().is_err());
    }

    /// Runs against OpenSSH's real server when it is installed.
    #[cfg(unix)]
    #[test]
    fn against_openssh_sftp_server() {
        use std::process::{Command, Stdio};

        let server = "/usr/lib/openssh/sftp-server";
        if !Path::new(server).exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("xtemir-sftp-{}", std::process::id()));
        let (src, remote, back) = (root.join("src"), root.join("remote"), root.join("back"));
        for dir in [&src.join("tree/sub"), &remote, &back] {
            std::fs::create_dir_all(dir).unwrap();
        }
        // Larger than many request windows, with a recognisable pattern.
        let big: Vec<u8> = (0..5_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(src.join("tree/big.bin"), &big).unwrap();
        std::fs::write(src.join("tree/sub/empty"), b"").unwrap();

        let mut child = Command::new(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client =
            Client::new(child.stdout.take().unwrap(), child.stdin.take().unwrap()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = |_: &str, _: u64, _: u64| {};
        let mut progress = Progress::new(&cancel, &mut report);
        let base = remote.to_str().unwrap();
        let tree = join(base, "tree");
        client
            .upload(&src.join("tree"), &tree, &mut progress)
            .unwrap();
        assert_eq!(std::fs::read(remote.join("tree/big.bin")).unwrap(), big);

        let skipped = client
            .download(&tree, "tree", &back, &mut progress)
            .unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(std::fs::read(back.join("tree/big.bin")).unwrap(), big);
        assert_eq!(std::fs::read(back.join("tree/sub/empty")).unwrap(), b"");
        assert!(!back.join("tree/big.bin.part").exists());

        let new = join(base, "new");
        client.mkdir(&new).unwrap();
        let renamed = join(base, "renamed");
        client.rename(&new, &renamed).unwrap();
        assert!(client.exists(&renamed).unwrap());
        assert!(client.remove_dir(&tree).is_err(), "not empty");
        client.remove_dir(&renamed).unwrap();
        assert!(!client.exists(&renamed).unwrap());
        let names: Vec<String> = client
            .list(base)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["tree"]);
        assert!(client.list(&join(base, "missing")).is_err());

        // The viewer and editor: read, replace, refuse big files.
        let note = join(base, "note.txt");
        std::fs::write(remote.join("note.txt"), "one\r\ntwo\r\n").unwrap();
        assert_eq!(
            client.read_file(&note, EDIT_LIMIT, &mut progress).unwrap(),
            b"one\r\ntwo\r\n"
        );
        client
            .write_file(&note, b"changed\n", &mut progress)
            .unwrap();
        assert_eq!(
            std::fs::read(remote.join("note.txt")).unwrap(),
            b"changed\n"
        );
        assert!(
            client
                .read_file(&join(base, "tree/big.bin"), EDIT_LIMIT, &mut progress)
                .is_err()
        );
        assert!(
            std::fs::read_dir(std::env::temp_dir())
                .unwrap()
                .filter_map(Result::ok)
                .all(|e| !e
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("xtemir-{}-", std::process::id()))),
            "temporary files are removed"
        );
        std::fs::remove_file(remote.join("note.txt")).unwrap();

        let file = join(base, "tree/big.bin");
        client.set_permissions(&file, 0o600).unwrap();
        let mode = client.stat(&file).unwrap().unwrap().permissions;
        assert_eq!(mode & 0o7777, 0o600);

        // Deleting a folder takes its contents but not the targets of links.
        std::fs::create_dir_all(remote.join("doomed/sub")).unwrap();
        std::fs::write(remote.join("doomed/sub/f"), b"x").unwrap();
        std::os::unix::fs::symlink(remote.join("tree"), remote.join("doomed/link")).unwrap();
        client
            .remove_all(&join(base, "doomed"), &mut progress)
            .unwrap();
        assert!(!remote.join("doomed").exists());
        assert_eq!(std::fs::read(remote.join("tree/big.bin")).unwrap(), big);

        // A transfer that fails half way must not break the session. (Written
        // in place: an upload goes through a part file next to the target.)
        if Path::new("/dev/full").exists() {
            assert!(client.write_file("/dev/full", &big, &mut progress).is_err());
            assert_eq!(client.list(base).unwrap().len(), 1);
        }

        // Resuming: a part left by a download that was cut off is gone on
        // from, and only the rest is read.
        let resumed = |client: &mut Client<_, _>,
                       run: &dyn Fn(&mut Client<_, _>, &mut Progress)| {
            let mut starts = Vec::new();
            let mut files = |e: FileEvent| {
                if let FileEvent::Start(_, from) = e {
                    starts.push(from);
                }
            };
            let mut report = |_: &str, _: u64, _: u64| {};
            let mut progress = Progress::new(&cancel, &mut report);
            progress.files = Some(&mut files);
            run(client, &mut progress);
            starts
        };
        let file = join(base, "tree/big.bin");
        std::fs::write(back.join("big.bin.part"), &big[..1_000_000]).unwrap();
        let starts = resumed(&mut client, &|c, p| {
            c.download(&file, "big.bin", &back, p).unwrap();
        });
        assert_eq!(starts, [1_000_000]);
        assert_eq!(std::fs::read(back.join("big.bin")).unwrap(), big);
        assert!(!back.join("big.bin.part").exists());

        // A part whose end is not the same starts again from the beginning.
        let mut wrong = big[..1_000_000].to_vec();
        wrong[999_999] ^= 0xff;
        std::fs::write(back.join("big.bin.part"), &wrong).unwrap();
        let starts = resumed(&mut client, &|c, p| {
            c.download(&file, "big.bin", &back, p).unwrap();
        });
        assert_eq!(starts, [0]);
        assert_eq!(std::fs::read(back.join("big.bin")).unwrap(), big);

        // An upload goes on from the part on the server, then takes the place
        // of the file, which keeps its rights.
        let up = join(base, "up.bin");
        std::fs::write(remote.join("up.bin"), b"old").unwrap();
        client.set_permissions(&up, 0o750).unwrap();
        std::fs::write(remote.join("up.bin.part"), &big[..2_000_000]).unwrap();
        let local_big = src.join("tree/big.bin");
        let starts = resumed(&mut client, &|c, p| {
            c.upload(&local_big, &up, p).unwrap();
        });
        assert_eq!(starts, [2_000_000]);
        assert_eq!(std::fs::read(remote.join("up.bin")).unwrap(), big);
        assert!(!remote.join("up.bin.part").exists());
        assert_eq!(
            client.stat(&up).unwrap().unwrap().permissions & 0o7777,
            0o750
        );

        // With a listener, a file that fails does not stop the others.
        std::fs::create_dir_all(back.join("pair")).unwrap();
        std::fs::create_dir_all(remote.join("pair")).unwrap();
        std::fs::write(remote.join("pair/a"), b"a").unwrap();
        std::fs::write(remote.join("pair/b"), b"b").unwrap();
        // `a` cannot take the place of a folder of the same name.
        std::fs::create_dir_all(back.join("pair/a")).unwrap();
        // Nor can the folder `aa` be made where a file is: its files are
        // left out, and the rest still goes.
        std::fs::create_dir_all(remote.join("pair/aa")).unwrap();
        std::fs::write(remote.join("pair/aa/x"), b"x").unwrap();
        std::fs::write(back.join("pair/aa"), b"a file").unwrap();
        let mut ends = Vec::new();
        {
            let mut files = |e: FileEvent| {
                if let FileEvent::End(job, outcome) = e {
                    ends.push((job.remote.rsplit('/').next().unwrap().to_string(), outcome));
                }
            };
            let mut report = |_: &str, _: u64, _: u64| {};
            let mut progress = Progress::new(&cancel, &mut report);
            progress.files = Some(&mut files);
            client
                .download(&join(base, "pair"), "pair", &back, &mut progress)
                .unwrap();
        }
        ends.sort_by(|x, y| x.0.cmp(&y.0));
        assert!(
            matches!(ends[0], (ref n, Outcome::Failed(_)) if n == "a"),
            "{ends:?}"
        );
        assert!(
            matches!(ends[1], (ref n, Outcome::Failed(_)) if n == "aa"),
            "{ends:?}"
        );
        assert_eq!(ends[2], ("b".to_string(), Outcome::Done));
        assert_eq!(std::fs::read(back.join("pair/b")).unwrap(), b"b");

        // Skip leaves the file (its part is kept) and goes on.
        let skip = AtomicBool::new(false);
        let mut ends = Vec::new();
        {
            let mut files = |e: FileEvent| {
                if let FileEvent::End(_, outcome) = e {
                    ends.push(outcome);
                }
            };
            let mut report = |_: &str, done: u64, _: u64| {
                if done > 500_000 {
                    skip.store(true, Ordering::Relaxed);
                }
            };
            let mut progress = Progress::new(&cancel, &mut report);
            progress.files = Some(&mut files);
            progress.skip = Some(&skip);
            std::fs::remove_file(back.join("big.bin")).unwrap();
            client
                .download(&file, "big.bin", &back, &mut progress)
                .unwrap();
        }
        assert_eq!(ends, [Outcome::Skipped]);
        assert!(!back.join("big.bin").exists());
        assert!(back.join("big.bin.part").metadata().unwrap().len() > 0);
        assert!(client.list(base).is_ok(), "the session still works");
        std::fs::remove_file(remote.join("up.bin")).unwrap();
        std::fs::remove_dir_all(remote.join("pair")).unwrap();

        drop(client);
        child.wait().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn existing_files_are_decided_one_by_one() {
        use std::process::{Command, Stdio};

        let server = "/usr/lib/openssh/sftp-server";
        if !Path::new(server).exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("xtemir-decide-{}", std::process::id()));
        let (src, remote) = (root.join("src"), root.join("remote"));
        for dir in [&src.join("tree"), &remote.join("tree")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let data = vec![7u8; 300_000];
        for n in ["a", "b", "c", "d"] {
            std::fs::write(src.join("tree").join(n), &data).unwrap();
        }
        // a: identical, b: cut off, c: other size, d: missing.
        std::fs::write(remote.join("tree/a"), &data).unwrap();
        std::fs::write(remote.join("tree/b"), &data[..100_000]).unwrap();
        std::fs::write(remote.join("tree/c"), b"other").unwrap();

        let mut child = Command::new(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client =
            Client::new(child.stdout.take().unwrap(), child.stdin.take().unwrap()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = |_: &str, _: u64, _: u64| {};
        let mut progress = Progress::new(&cancel, &mut report);
        let mut starts = Vec::new();
        let mut asked = Vec::new();
        let mut files = |e: FileEvent| match e {
            FileEvent::Start(job, from) => starts.push((job.remote, from)),
            FileEvent::End(job, Outcome::Kept) => starts.push((job.remote, u64::MAX)),
            _ => {}
        };
        let mut decide = |c: &Conflict| {
            asked.push(c.name.clone());
            let (source, target) = c.source_target();
            if source.0 == target.0 {
                Choice::Skip
            } else if c.name == "b" {
                Choice::Resume
            } else {
                Choice::Overwrite
            }
        };
        progress.files = Some(&mut files);
        progress.decide = Some(&mut decide);
        let base = remote.to_str().unwrap();
        client
            .upload(&src.join("tree"), &join(base, "tree"), &mut progress)
            .unwrap();
        let names: Vec<_> = starts
            .iter()
            .map(|(r, f)| (r.rsplit('/').next().unwrap().to_string(), *f))
            .collect();
        assert_eq!(
            names,
            [
                ("a".to_string(), u64::MAX),
                ("b".to_string(), 100_000),
                ("c".to_string(), 0),
                ("d".to_string(), 0)
            ]
        );
        // Only the files that were there are asked about, in order.
        assert_eq!(asked, ["a", "b", "c"]);
        for n in ["a", "b", "c", "d"] {
            assert_eq!(std::fs::read(remote.join("tree").join(n)).unwrap(), data);
        }

        let mut names = Vec::new();
        let mut report = |_: &str, _: u64, _: u64| {};
        let mut progress = Progress::new(&cancel, &mut report);
        Client::<std::process::ChildStdout, std::process::ChildStdin>::scan_local(
            &src.join("tree"),
            "tree",
            &mut progress,
            &mut names,
            &mut |_| {},
            0,
        )
        .unwrap();
        assert_eq!(names.len(), 4);
        assert_eq!(names[0], ("tree/a".to_string(), 300_000));

        assert_eq!(another_name("a.txt", |n| n != "a.txt"), "a (1).txt");
        assert_eq!(another_name("noext", |_| true), "noext (1)");

        drop(client);
        child.wait().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_are_matched_by_part_or_pattern() {
        assert!(name_matches("Report-2026.PDF", "report"));
        assert!(name_matches("report.pdf", "*.pdf"));
        assert!(name_matches("a1b.txt", "a?b.*"));
        assert!(!name_matches("report.pdf", "*.txt"));
        assert!(!name_matches("x", ""));
    }
}
