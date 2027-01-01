//! FTP and FTPS (explicit, over rustls) for the two-pane file window. It
//! answers the same requests as the SFTP connection, so listing, copying
//! with the "File exists" questions, the Transfers panel and resuming work
//! the same way. Not supported: rights (SITE CHMOD is tried) and links.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use suppaftp::list::ListParser;
use suppaftp::{FtpStream, ImplFtpStream, RustlsConnector, RustlsFtpStream, TlsStream};

use crate::config::Session;
use crate::files::protocol::{
    Attributes, Choice, Conflict, Entry, FileEvent, Job, Outcome, Progress, Stop, go_on, join,
    local_stamp, parent, safe_local_name,
};
use crate::files::check::{Look, look};
use crate::files::session::{Answer, Reply, Request, decider};

/// Folders deeper than this are not followed.
const MAX_DEPTH: usize = 64;
const CHUNK: usize = 64 * 1024;

type Cache = HashMap<String, Vec<Entry>>;

struct Ftp<T: TlsStream> {
    c: ImplFtpStream<T>,
    /// Listings of folders, dropped when something in them changes.
    cache: Cache,
    broken: bool,
}

fn seconds(t: std::time::SystemTime) -> u32 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as u32)
}

/// How many bytes before the cut are compared before a copy goes on.
const TAIL: u64 = 64 * 1024;

/// The last bytes (`TAIL` at most) of the first `len` bytes of a file.
fn file_tail(path: &Path, len: u64) -> Result<Vec<u8>> {
    let size = len.min(TAIL);
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(len - size))?;
    let mut tail = vec![0u8; size as usize];
    file.read_exact(&mut tail)?;
    Ok(tail)
}

fn last(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

/// Opens the connection, logs in and serves requests until the window closes.
pub fn serve(
    session: &Session,
    password: Option<String>,
    queue: Receiver<Request>,
    answers: &Receiver<Answer>,
    cancel: &AtomicBool,
    flags: (&AtomicBool, &AtomicBool),
    send: &dyn Fn(Reply),
) -> Result<()> {
    let (host, port) = (session.host.trim(), session.port);
    let user = if session.user.trim().is_empty() {
        "anonymous".to_string()
    } else {
        session.user.trim().to_string()
    };
    let password = match password {
        Some(p) => p,
        None if user == "anonymous" => "anonymous@".to_string(),
        None => ask_password(&format!("{user}@{host}'s FTP password:"))
            .context("no password was given")?,
    };
    let address = std::net::ToSocketAddrs::to_socket_addrs(&(host, port))
        .with_context(|| format!("cannot find {host}"))?
        .next()
        .context("no address")?;
    if session.protocol == "ftps" {
        let mut ftp = RustlsFtpStream::connect_timeout(address, Duration::from_secs(20))
            .map_err(|e| anyhow!("cannot connect: {e}"))?;
        ftp = ftp
            .into_secure(RustlsConnector::from(tls_config()), host)
            .map_err(|e| anyhow!("TLS failed: {e}"))?;
        ftp.login(user.as_str(), password.as_str())
            .map_err(|e| anyhow!("login failed: {e}"))?;
        run(ftp, queue, answers, cancel, flags, send)
    } else {
        let mut ftp = FtpStream::connect_timeout(address, Duration::from_secs(20))
            .map_err(|e| anyhow!("cannot connect: {e}"))?;
        ftp.login(user.as_str(), password.as_str())
            .map_err(|e| anyhow!("login failed: {e}"))?;
        run(ftp, queue, answers, cancel, flags, send)
    }
}

#[allow(deprecated)]
fn tls_config() -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions are valid")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

/// Asks for a password in a window of its own (the same helper `ssh` uses).
fn ask_password(prompt: &str) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let out = std::process::Command::new(exe)
        .arg(prompt)
        .env(crate::offer::ASKPASS_ENV, "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim_end_matches(['\n', '\r']).to_string();
    (!text.is_empty()).then_some(text)
}

fn run<T: TlsStream>(
    mut c: ImplFtpStream<T>,
    queue: Receiver<Request>,
    answers: &Receiver<Answer>,
    cancel: &AtomicBool,
    (pause, skip): (&AtomicBool, &AtomicBool),
    send: &dyn Fn(Reply),
) -> Result<()> {
    let _ = c.transfer_type(suppaftp::types::FileType::Binary);
    let mut ftp = Ftp {
        c,
        cache: Cache::new(),
        broken: false,
    };
    for request in queue {
        cancel.store(false, Ordering::Relaxed);
        pause.store(false, Ordering::Relaxed);
        skip.store(false, Ordering::Relaxed);
        match ftp.handle(request, cancel, (pause, skip), answers, send) {
            Ok(()) => {}
            Err(e) if ftp.broken => return Err(e),
            Err(_) if cancel.load(Ordering::Relaxed) => send(Reply::Failed("Cancelled".into())),
            Err(e) => send(Reply::Failed(format!("{e:#}"))),
        }
    }
    let _ = ftp.c.quit();
    Ok(())
}

impl<T: TlsStream> Look for Ftp<T> {
    fn names(&mut self, dir: &str) -> Result<Vec<Entry>> {
        self.listing(dir)
    }

    fn size(&mut self, path: &str) -> Result<Option<u64>> {
        // A line of a listing that cannot be read is no proof that the file
        // is missing.
        let found = self.stat(path)?.context("not in the listing")?;
        Ok(Some(found.size))
    }
}

impl<T: TlsStream> Ftp<T> {
    /// Marks the connection unusable when the error is not an answer of the
    /// server (a lost connection), so the window offers to reconnect.
    fn io<R>(&mut self, result: suppaftp::FtpResult<R>) -> Result<R> {
        result.map_err(|e| {
            if matches!(e, suppaftp::FtpError::ConnectionError(_)) {
                self.broken = true;
            }
            anyhow!("{e}")
        })
    }

    /// Ends a transfer before its end: the data socket is closed already and
    /// the server has told so, with an error or not. ABOR is not sent: servers
    /// like vsftpd answer it twice, and the connection would be lost.
    fn cut(&mut self, ended: suppaftp::FtpResult<()>) -> Result<()> {
        match ended {
            Ok(()) | Err(suppaftp::FtpError::UnexpectedResponse(_)) => Ok(()),
            Err(e) => {
                self.broken = true;
                Err(e.into())
            }
        }
    }

    fn listing(&mut self, dir: &str) -> Result<Vec<Entry>> {
        if let Some(found) = self.cache.get(dir) {
            return Ok(found.clone());
        }
        let lines = self.c.list(Some(dir));
        let lines = self.io(lines)?;
        let mut entries = Vec::new();
        for line in lines {
            let Ok(file) = ListParser::parse_posix(&line).or_else(|_| ListParser::parse_dos(&line))
            else {
                continue;
            };
            let name = file.name().to_string();
            if matches!(name.as_str(), "." | "..") || name.contains('/') {
                continue;
            }
            let kind = if file.is_directory() {
                0o040755
            } else {
                0o100644
            };
            entries.push(Entry {
                name,
                attributes: Attributes {
                    size: file.size() as u64,
                    permissions: kind,
                    modified: seconds(file.modified()),
                    uid: 0,
                    gid: 0,
                },
            });
        }
        self.cache.insert(dir.to_string(), entries.clone());
        Ok(entries)
    }

    fn stat(&mut self, path: &str) -> Result<Option<Attributes>> {
        if path == "/" {
            return Ok(Some(Attributes {
                size: 0,
                permissions: 0o040755,
                modified: 0,
                uid: 0,
                gid: 0,
            }));
        }
        let name = last(path).to_string();
        Ok(self
            .listing(&parent(path))?
            .into_iter()
            .find(|e| e.name == name)
            .map(|e| e.attributes))
    }

    fn changed(&mut self, path: &str) {
        self.cache.remove(&parent(path));
        self.cache.remove(path);
    }

    /// Names in `dir` that fit `pattern`; gives `true` when it stopped at the limit.
    fn find(
        &mut self,
        dir: &str,
        pattern: &str,
        recursive: bool,
        progress: &mut Progress,
        out: &mut Vec<(String, bool, u64)>,
        depth: usize,
    ) -> Result<bool> {
        progress.check()?;
        for entry in self.listing(dir)? {
            let path = join(dir, &entry.name);
            let folder = entry.attributes.is_dir();
            if crate::files::protocol::name_matches(&entry.name, pattern) {
                if out.len() >= crate::files::protocol::FIND_LIMIT {
                    return Ok(true);
                }
                out.push((path.clone(), folder, entry.attributes.size));
            }
            if folder
                && recursive
                && depth < 16
                && self.find(&path, pattern, recursive, progress, out, depth + 1)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn remove_all(&mut self, path: &str, progress: &mut Progress, depth: usize) -> Result<()> {
        progress.check()?;
        if depth > MAX_DEPTH {
            bail!("folders are nested too deep");
        }
        let Some(attributes) = self.stat(path)? else {
            return Ok(());
        };
        if attributes.is_dir() {
            for entry in self.listing(path)? {
                self.remove_all(&join(path, &entry.name), progress, depth + 1)?;
            }
            let done = self.c.rmdir(path);
            self.io(done)?;
        } else {
            let done = self.c.rm(path);
            self.io(done)?;
        }
        self.changed(path);
        Ok(())
    }

    fn scan_remote(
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
        let mut entries = self.listing(remote)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for entry in entries {
            if crate::files::session::excluded(&entry.name) {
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

    /// A file of a transfer: told to the listener, and a failure or a skip
    /// does not end the other files (as in `Client::one_file`).
    fn one_file(
        &mut self,
        job: Job,
        progress: &mut Progress,
        run: impl FnOnce(&mut Self, &mut Progress) -> Result<()>,
    ) -> Result<()> {
        let result = run(self, progress);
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

    /// Whether the part on the server ends with the same bytes as this file
    /// has there: only then can an upload go on from it.
    fn same_tail(&mut self, file: &mut std::fs::File, part: &str, have: u64) -> Result<bool> {
        let size = have.min(TAIL);
        file.seek(SeekFrom::Start(have - size))?;
        let mut ours = vec![0u8; size as usize];
        file.read_exact(&mut ours)?;
        let done = self.c.resume_transfer((have - size) as usize);
        self.io(done)?;
        let opened = self.c.retr_as_stream(part);
        let mut stream = self.io(opened)?;
        let mut theirs = Vec::new();
        if let Err(e) = (&mut stream).take(size + 1).read_to_end(&mut theirs) {
            self.broken = true;
            return Err(e.into());
        }
        let finished = stream.finish();
        self.io(finished)?;
        Ok(ours == theirs)
    }

    fn download_file(&mut self, remote: &str, local: &Path, progress: &mut Progress) -> Result<()> {
        progress.start_file();
        let total = self.stat(remote)?.map_or(0, |a| a.size);
        let mut part = local.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        // A part that an earlier download left is gone on from.
        let mut have = match std::fs::metadata(&part) {
            Ok(m) if m.is_file() && m.len() > 0 && m.len() < total => m.len(),
            _ => 0,
        };
        // The last bytes of the part are read again: when the file on the
        // server is another one by now, it is fetched from the start.
        let tail = if have > 0 {
            file_tail(&part, have)?
        } else {
            Vec::new()
        };
        if have > 0 {
            let done = self.c.resume_transfer((have - tail.len() as u64) as usize);
            self.io(done)?;
        }
        let opened = self.c.retr_as_stream(remote);
        let mut stream = self.io(opened)?;
        if have > 0 {
            let mut theirs = vec![0u8; tail.len()];
            if stream.read_exact(&mut theirs).is_err() || theirs != tail {
                have = 0;
                let ended = stream.finish();
                self.cut(ended)?;
                let opened = self.c.retr_as_stream(remote);
                stream = self.io(opened)?;
            }
        }
        progress.event(FileEvent::Start(
            Job {
                local: local.to_path_buf(),
                remote: remote.to_string(),
                upload: false,
                size: total,
            },
            have,
        ));
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(have > 0)
            .truncate(have == 0)
            .open(&part)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut done = have;
        let result: Result<()> = loop {
            if let Err(e) = progress.check() {
                break Err(e);
            }
            let n = match stream.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => {
                    self.broken = true;
                    break Err(e.into());
                }
            };
            if let Err(e) = file.write_all(&buffer[..n]) {
                break Err(e.into());
            }
            done += n as u64;
            (progress.report)(remote, done, total.max(done));
        };
        drop(file);
        if let Err(e) = result {
            if !self.broken {
                let ended = stream.finish();
                let _ = self.cut(ended);
            }
            if std::fs::metadata(&part).is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(&part);
            }
            return Err(e);
        }
        let finished = stream.finish();
        self.io(finished)?;
        if done < total {
            bail!("the server sent {done} of {total} bytes");
        }
        // Only now does the file take the place of the one that was there.
        if local.is_file() {
            std::fs::remove_file(local)?;
        }
        std::fs::rename(&part, local)?;
        Ok(())
    }

    fn upload_file(&mut self, local: &Path, remote: &str, progress: &mut Progress) -> Result<()> {
        progress.start_file();
        let mut file = std::fs::File::open(local)
            .with_context(|| format!("cannot read {}", local.display()))?;
        let total = file.metadata()?.len();
        let part = format!("{remote}.part");
        let have = match self.stat(&part)? {
            Some(a)
                if !a.is_dir()
                    && a.size > 0
                    && a.size < total
                    && self.same_tail(&mut file, &part, a.size)? =>
            {
                a.size
            }
            Some(a) if !a.is_dir() => {
                let gone = self.c.rm(&part);
                self.io(gone)?;
                self.changed(&part);
                0
            }
            _ => 0,
        };
        progress.event(FileEvent::Start(
            Job {
                local: local.to_path_buf(),
                remote: remote.to_string(),
                upload: true,
                size: total,
            },
            have,
        ));
        file.seek(SeekFrom::Start(have))?;
        let opened = if have > 0 {
            self.c.append_with_stream(&part)
        } else {
            self.c.put_with_stream(&part)
        };
        let mut stream = self.io(opened)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut done = have;
        let result: Result<()> = loop {
            if let Err(e) = progress.check() {
                break Err(e);
            }
            let n = match file.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => break Err(e.into()),
            };
            if let Err(e) = stream.write_all(&buffer[..n]) {
                self.broken = true;
                break Err(e.into());
            }
            done += n as u64;
            (progress.report)(remote, done, total);
        };
        if let Err(e) = result {
            if !self.broken {
                let ended = stream.finish();
                let _ = self.cut(ended);
            }
            self.changed(&part);
            return Err(e);
        }
        let finished = stream.finish();
        self.io(finished)?;
        self.changed(&part);
        // The finished part takes the place of the file.
        if self.stat(remote)?.is_some() {
            let gone = self.c.rm(remote);
            self.io(gone)?;
        }
        let renamed = self.c.rename(part.as_str(), remote);
        self.io(renamed)?;
        self.changed(remote);
        Ok(())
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
                && std::fs::metadata(&local).is_ok_and(|m| m.is_file())
            {
                let conflict = Conflict {
                    name: name.to_string(),
                    target: local.display().to_string(),
                    upload: false,
                    local: local_stamp(&local),
                    remote: (attributes.size, i64::from(attributes.modified)),
                };
                match decide(&conflict) {
                    Choice::Overwrite => {}
                    Choice::Skip => {
                        progress.event(FileEvent::End(job, Outcome::Kept));
                        return Ok(0);
                    }
                    Choice::Resume => {
                        let mut part = local.clone().into_os_string();
                        part.push(".part");
                        if !Path::new(&part).exists() {
                            let _ = std::fs::rename(&local, &part);
                        }
                    }
                    Choice::Rename => {
                        let renamed = crate::files::protocol::another_name(name, |n| {
                            local_dir.join(n).symlink_metadata().is_err()
                        });
                        local = local_dir.join(renamed);
                        job.local = local.clone();
                    }
                    Choice::Abort => return Err(Stop::Cancelled.into()),
                }
            }
            self.one_file(job, progress, |ftp, progress| {
                ftp.download_file(remote, &local, progress)
            })?;
            return Ok(0);
        }
        std::fs::create_dir_all(&local)?;
        let mut skipped = 0;
        let mut entries = self.listing(remote)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for entry in entries {
            if crate::files::session::excluded(&entry.name) {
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
                    remote: (theirs.size, i64::from(theirs.modified)),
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
                        let part = format!("{remote}.part");
                        if self.stat(&part)?.is_none() {
                            let renamed = self.c.rename(&remote, &part);
                            self.io(renamed)?;
                            self.changed(&remote);
                        }
                    }
                    Choice::Rename => {
                        let dir = parent(&remote);
                        let name = last(&remote).to_string();
                        let taken: Vec<String> =
                            self.listing(&dir)?.into_iter().map(|e| e.name).collect();
                        let renamed = crate::files::protocol::another_name(&name, |c| {
                            !taken.iter().any(|t| t == c)
                        });
                        remote = join(&dir, &renamed);
                        job.remote = remote.clone();
                    }
                    Choice::Abort => return Err(Stop::Cancelled.into()),
                }
            }
            self.one_file(job, progress, |ftp, progress| {
                ftp.upload_file(local, &remote, progress)
            })?;
            return Ok(0);
        }
        if self.stat(remote)?.is_none() {
            let made = self.c.mkdir(remote);
            self.io(made)?;
            self.changed(remote);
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

    fn handle(
        &mut self,
        request: Request,
        cancel: &AtomicBool,
        (pause, skip): (&AtomicBool, &AtomicBool),
        answers: &Receiver<Answer>,
        send: &dyn Fn(Reply),
    ) -> Result<()> {
        let mut last_report = Instant::now();
        let mut pacer = crate::files::session::Pacer::new(cancel, pause);
        let mut report = |name: &str, done: u64, total: u64| {
            pacer.pace(name, done);
            if last_report.elapsed() > Duration::from_millis(100) || done == total {
                last_report = Instant::now();
                send(Reply::Progress(name.to_string(), done, total));
            }
        };
        let failed = std::cell::Cell::new(0usize);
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
        let transfer = matches!(request, Request::Download { .. } | Request::Upload { .. });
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
                text += &format!(", skipped {skipped} unsafe name(s)");
            }
            if failed.get() > 0 {
                text += &format!(", {} failed", failed.get());
            }
            Reply::Finished(text)
        };
        match request {
            Request::List(path) => {
                let path = match path {
                    Some(p) => p,
                    None => {
                        let here = self.c.pwd();
                        self.io(here)?
                    }
                };
                let mut entries = self.listing(&path)?;
                // A fresh look each time the window asks again.
                self.cache.remove(&path);
                entries.sort_by_key(|e| (!e.attributes.is_dir(), e.name.to_lowercase()));
                send(Reply::Listing(path, entries));
            }
            Request::Download { items, to, rules } => {
                let items: Vec<(String, String)> = items
                    .into_iter()
                    .filter(|(_, name)| safe_local_name(name))
                    .collect();
                let mut all = Vec::new();
                for (path, name) in &items {
                    self.scan_remote(path, name, &mut progress, &mut all, &mut counting, 0)?;
                }
                send(Reply::Total(all));
                let mut decide = decider(rules, cancel, answers, send);
                progress.decide = Some(&mut decide);
                let mut skipped = 0;
                for (path, name) in &items {
                    skipped += self.download_at(path, name, &to, &mut progress, 0)?;
                }
                send(Reply::Checking);
                send(Reply::Checked(look(whole.take(), cancel, self)));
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
                    crate::files::protocol::scan_local(
                        file,
                        name,
                        &mut progress,
                        &mut all,
                        &mut counting,
                        0,
                    )?;
                    targets.push((file.clone(), join(&to, name)));
                }
                send(Reply::Total(all));
                let mut decide = decider(rules, cancel, answers, send);
                progress.decide = Some(&mut decide);
                let mut skipped = 0;
                for (file, target) in &targets {
                    skipped += self.upload_at(file, target, &mut progress, 0)?;
                }
                send(Reply::Checking);
                self.cache.clear();
                send(Reply::Checked(look(whole.take(), cancel, self)));
                send(summary("Uploaded", targets.len(), skipped));
            }
            Request::Find {
                dir,
                pattern,
                recursive,
            } => {
                let mut found = Vec::new();
                let cut = self.find(&dir, &pattern, recursive, &mut progress, &mut found, 0)?;
                send(Reply::Found(found, cut));
            }
            Request::Compare { .. } | Request::Sync { .. } => {
                bail!("Compare and Sync work over SFTP; FTP does not have them yet");
            }
            Request::Mkdir(path) => {
                let made = self.c.mkdir(&path);
                self.io(made)?;
                self.changed(&path);
                send(Reply::Finished("Folder created".into()));
            }
            Request::Rename(from, to) => {
                let renamed = self.c.rename(&from, &to);
                self.io(renamed)?;
                self.changed(&from);
                self.changed(&to);
                send(Reply::Finished("Renamed".into()));
            }
            Request::Delete(items) => {
                for path in &items {
                    self.remove_all(path, &mut progress, 0)?;
                }
                send(summary("Deleted", items.len(), 0));
            }
            Request::Read(path) => {
                let size = self.stat(&path)?.map_or(0, |a| a.size);
                if size > crate::files::protocol::EDIT_LIMIT {
                    bail!(
                        "the file is larger than {} MB",
                        crate::files::protocol::EDIT_LIMIT / (1024 * 1024)
                    );
                }
                let got = self.c.retr_as_buffer(&path);
                let data = self.io(got)?.into_inner();
                send(Reply::Content(path, data));
            }
            Request::Write(path, data) => {
                let mut reader = std::io::Cursor::new(data);
                let put = self.c.put_file(&path, &mut reader);
                self.io(put)?;
                self.changed(&path);
                send(Reply::Finished(format!("Saved {path}")));
            }
            Request::Inspect(_) => {
                bail!("Size and owner work over SFTP only");
            }
            Request::SetAttrs { paths, mode, .. } => {
                if let Some(mode) = mode {
                    for path in &paths {
                        let done = self.c.site(format!("CHMOD {mode:o} {path}"));
                        self.io(done)?;
                    }
                }
                send(summary("Changed permissions of", paths.len(), 0));
            }
        }
        Ok(())
    }
}
