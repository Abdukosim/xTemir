//! Backup & Restore: the whole profile in one file, by hand or on a schedule.
//!
//! A backup is a zip with two entries: `manifest.json`, which can be read
//! without a password (date, type, counts), and the contents, an inner zip that
//! is encrypted like the sessions file. A restore never deletes: what it
//! replaces is moved to an `xtemir-backup-<time>` folder first, and only the
//! configuration folder is written to.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{Duration, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::config::Store;
use crate::settings::Settings;
use crate::vault::{Envelope, Vault};

pub const EXT: &str = "xtbackup";
/// The schedule's memory, in the configuration folder.
pub const STATE: &str = "backup-state.json";
const MANIFEST: &str = "manifest.json";
const PLAIN: &str = "contents.zip";
const SEALED: &str = "contents.json";
/// More than this is refused: everything is held in memory.
const LIMIT: u64 = 512 * 1024 * 1024;
const TIME: &str = "%Y-%m-%d %H:%M:%S";

const THEME_DIRS: &[&str] = &["themes", "lang", "icons", "fonts"];
const THEME_FILES: &[&str] = &[
    "tabs_theme.toml",
    "sessions_theme.toml",
    "status_theme.toml",
];
const LOG_FILES: &[&str] = &["audit.log", "transfer-history.json", "interrupted.json"];

/// What goes into a backup, or comes out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parts {
    pub sessions: bool,
    pub passwords: bool,
    pub plugins: bool,
    pub keys: bool,
    pub settings: bool,
    pub servers: bool,
    pub themes: bool,
    pub logs: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            sessions: true,
            passwords: true,
            plugins: true,
            keys: false,
            settings: true,
            servers: true,
            themes: true,
            logs: false,
        }
    }
}

impl Parts {
    pub fn any(self) -> bool {
        self.sessions
            || self.passwords
            || self.plugins
            || self.keys
            || self.settings
            || self.servers
            || self.themes
            || self.logs
    }

    /// Only what both have.
    pub fn and(self, o: Self) -> Self {
        Self {
            sessions: self.sessions && o.sessions,
            passwords: self.passwords && o.passwords,
            plugins: self.plugins && o.plugins,
            keys: self.keys && o.keys,
            settings: self.settings && o.settings,
            servers: self.servers && o.servers,
            themes: self.themes && o.themes,
            logs: self.logs && o.logs,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Start,
    #[default]
    Daily,
    Weekly,
}

/// Settings > General > Backup & Restore.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub auto: bool,
    pub every: Every,
    /// Time of day, `HH:MM`.
    pub at: String,
    /// How many automatic copies are kept.
    pub keep: u32,
    /// Empty: `backups` in the default configuration folder.
    pub folder: String,
    /// A password of its own instead of the master password.
    pub separate: bool,
    pub parts: Parts,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            auto: false,
            every: Every::Daily,
            at: "18:00".into(),
            keep: 10,
            folder: String::new(),
            separate: false,
            parts: Parts::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Auto,
    Manual,
    BeforeRestore,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::BeforeRestore => "before-restore",
        }
    }
}

/// The part of a backup that is readable without its password.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    xtemir_backup: u32,
    /// Local time, see `TIME`.
    pub time: String,
    pub kind: Kind,
    pub hosts: usize,
    pub plugins: usize,
    pub parts: Parts,
    pub encrypted: bool,
}

impl Manifest {
    /// The date and time without the seconds.
    pub fn when(&self) -> &str {
        self.time.get(..16).unwrap_or(&self.time)
    }
}

/// A backup in the list.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub manifest: Manifest,
}

/// What the schedule remembers between runs. Kept apart from the settings, so
/// that Cancel or a restore does not change it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_auto: String,
    /// Why the last backup failed; empty when it worked.
    pub error: String,
    /// What a restore did, shown after the restart.
    pub restored: String,
}

impl State {
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join(STATE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        crate::config::write_atomic(&dir.join(STATE), &serde_json::to_string_pretty(self)?)
    }
}

pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

pub fn stamp(time: NaiveDateTime) -> String {
    time.format(TIME).to_string()
}

/// `HH:MM` as a time of day.
pub fn parse_at(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// Whether a daily or weekly backup should be made now. One that was missed
/// while xTemir was closed is due at once. (`Every::Start` is not asked here.)
pub fn due(every: Every, at: &str, last_auto: &str, now: NaiveDateTime) -> bool {
    let Ok(last) = NaiveDateTime::parse_from_str(last_auto, TIME) else {
        return true;
    };
    // The clock was set back: do not wait for the old date.
    if last > now {
        return true;
    }
    let at = parse_at(at).unwrap_or_default();
    match every {
        Every::Start => false,
        Every::Daily => {
            let today = now.date().and_time(at);
            let slot = if now >= today {
                today
            } else {
                today - Duration::days(1)
            };
            last < slot
        }
        Every::Weekly => now >= last.date().and_time(at) + Duration::days(7),
    }
}

/// How the contents are encrypted.
pub enum Lock {
    /// The key of the master password.
    Vault(Vault),
    Password(Zeroizing<String>),
}

/// Everything a backup is made from, so that it can run on its own thread.
pub struct Source {
    pub store: Store,
    pub settings: Settings,
    /// The configuration folder.
    pub dir: PathBuf,
    pub log_dir: PathBuf,
    pub parts: Parts,
}

#[derive(Serialize, Deserialize)]
struct Servers {
    proxies: Vec<crate::settings::Proxy>,
    gateways: Vec<crate::settings::Gateway>,
}

/// An SSH key in the backup and the path the sessions know it by.
#[derive(Serialize, Deserialize)]
struct KeyFile {
    path: String,
    entry: String,
}

/// The private key files the sessions use, that exist here.
pub fn key_files(store: &Store) -> Vec<String> {
    let used: BTreeSet<&String> = store.sessions.iter().map(|s| &s.identity_file).collect();
    used.into_iter()
        .filter(|p| !p.is_empty() && Path::new(p).is_file())
        .cloned()
        .collect()
}

struct Packer {
    zip: zip::ZipWriter<Cursor<Vec<u8>>>,
    total: u64,
}

impl Packer {
    fn new() -> Self {
        Self {
            zip: zip::ZipWriter::new(Cursor::new(Vec::new())),
            total: 0,
        }
    }

    fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.total += data.len() as u64;
        if self.total > LIMIT {
            bail!("the backup is too large; leave out the logs");
        }
        self.zip
            .start_file(name, zip::write::SimpleFileOptions::default())?;
        self.zip.write_all(data)?;
        Ok(())
    }

    fn file(&mut self, name: &str, path: &Path) -> Result<()> {
        let size = fs::metadata(path)
            .with_context(|| format!("cannot read {}", path.display()))?
            .len();
        if self.total + size > LIMIT {
            bail!("the backup is too large; leave out the logs");
        }
        let data = Zeroizing::new(
            fs::read(path).with_context(|| format!("cannot read {}", path.display()))?,
        );
        self.add(name, &data)
    }

    /// A folder, under `name` in the archive.
    fn tree(&mut self, name: &str, dir: &Path) -> Result<()> {
        for rel in tree_files(dir) {
            self.file(&format!("{name}/{}", slashes(&rel)), &dir.join(&rel))?;
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>> {
        Ok(self.zip.finish()?.into_inner())
    }
}

fn slashes(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every file below `dir`, relative to it. Links are not followed; backups are
/// left out (the backup folder may lie anywhere).
fn tree_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(root.join(rel))
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let rel = rel.join(&name);
            match entry.file_type() {
                Ok(t) if t.is_dir() && !name.to_string_lossy().starts_with("xtemir-backup-") => {
                    walk(root, &rel, out);
                }
                Ok(t) if t.is_file() && rel.extension().is_none_or(|e| e != EXT) => out.push(rel),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, Path::new(""), &mut out);
    out
}

fn file_name(path: &str, otherwise: &str) -> String {
    // A path of the other operating system has other separators.
    path.rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty() && !matches!(*n, "." | ".."))
        .unwrap_or(otherwise)
        .to_string()
}

fn pack(src: &Source, parts: Parts, encrypted: bool) -> Result<Vec<u8>> {
    let mut zip = Packer::new();
    if parts.sessions || (parts.passwords && encrypted) {
        let mut store = src.store.clone();
        if !parts.sessions {
            store = Store {
                keepass_password: store.keepass_password,
                ..Default::default()
            };
        }
        // The password of the separate lock must not be behind that lock only,
        // and the one of the database only together with the database.
        store.backup_password.clear();
        if !encrypted || !parts.passwords {
            store.keepass_password.clear();
        }
        zip.add(
            "sessions.json",
            &Zeroizing::new(serde_json::to_vec(&store)?),
        )?;
    }
    if parts.settings {
        let mut settings = src.settings.clone();
        settings.proxies.clear();
        settings.gateways.clear();
        zip.add("settings.json", &serde_json::to_vec(&settings)?)?;
    }
    if parts.servers {
        let servers = Servers {
            proxies: src.settings.proxies.clone(),
            gateways: src.settings.gateways.clone(),
        };
        zip.add("servers.json", &serde_json::to_vec(&servers)?)?;
    }
    if parts.passwords {
        let db = src.settings.keepass_database.trim();
        zip.file(
            &format!("keepass/{}", file_name(db, "passwords.kdbx")),
            Path::new(db),
        )?;
        let key = src.settings.keepass_key_file.trim();
        // The key file opens the database: never next to it in the open.
        if encrypted && !key.is_empty() {
            zip.file(
                &format!("keepass-key/{}", file_name(key, "keepass.keyx")),
                Path::new(key),
            )?;
        }
    }
    if parts.keys {
        let mut list = Vec::new();
        for (i, path) in key_files(&src.store).into_iter().enumerate() {
            let entry = format!("keys/{i}/{}", file_name(&path, "key"));
            zip.file(&entry, Path::new(&path))?;
            let public = format!("{path}.pub");
            if Path::new(&public).is_file() {
                zip.file(&format!("{entry}.pub"), Path::new(&public))?;
            }
            list.push(KeyFile { path, entry });
        }
        zip.add("keys.json", &serde_json::to_vec(&list)?)?;
    }
    let mut dirs: Vec<(&str, PathBuf)> = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    if parts.plugins {
        dirs.push(("plugins", src.dir.join("plugins")));
    }
    if parts.themes {
        dirs.extend(THEME_DIRS.iter().map(|d| (*d, src.dir.join(d))));
        files.extend(THEME_FILES);
    }
    if parts.logs {
        dirs.push(("logs", src.log_dir.clone()));
        files.extend(LOG_FILES);
    }
    for (name, dir) in dirs {
        zip.tree(&format!("files/{name}"), &dir)?;
    }
    for name in files {
        let path = src.dir.join(name);
        if path.is_file() {
            zip.file(&format!("files/{name}"), &path)?;
        }
    }
    zip.finish()
}

fn count_plugins(dir: &Path) -> usize {
    fs::read_dir(dir.join("plugins"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("plugin.toml").is_file())
        .count()
}

/// Makes a backup in `folder`. Without a lock the file is not encrypted, and
/// then the SSH keys and the KeePass key file are left out.
pub fn make(
    src: &Source,
    lock: Option<&Lock>,
    kind: Kind,
    folder: &Path,
    time: NaiveDateTime,
) -> Result<Entry> {
    let mut parts = src.parts;
    parts.passwords &= !src.settings.keepass_database.trim().is_empty();
    parts.keys &= lock.is_some();
    if !parts.any() {
        bail!("Choose what to back up.");
    }
    let inner = Zeroizing::new(pack(src, parts, lock.is_some())?);
    let manifest = Manifest {
        xtemir_backup: 1,
        time: stamp(time),
        kind,
        hosts: if parts.sessions {
            src.store.sessions.len()
        } else {
            0
        },
        plugins: if parts.plugins {
            count_plugins(&src.dir)
        } else {
            0
        },
        parts,
        encrypted: lock.is_some(),
    };
    let sealed = match lock {
        Some(Lock::Vault(vault)) => Some(vault.encrypt(&inner)?),
        Some(Lock::Password(password)) => Some(Vault::create(password)?.encrypt(&inner)?),
        None => None,
    };
    let mut outer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    outer.start_file(MANIFEST, options)?;
    outer.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    match sealed {
        Some(sealed) => {
            outer.start_file(SEALED, options)?;
            outer.write_all(&serde_json::to_vec(&sealed)?)?;
        }
        None => {
            outer.start_file(PLAIN, options)?;
            outer.write_all(&inner)?;
        }
    }
    let bytes = outer.finish()?.into_inner();

    fs::create_dir_all(folder)
        .with_context(|| format!("cannot open the backup folder {}", folder.display()))?;
    let base = format!(
        "xTemir_{}_{}",
        time.format("%Y-%m-%d_%H-%M-%S"),
        kind.word()
    );
    let mut path = folder.join(format!("{base}.{EXT}"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = folder.join(format!("{base}-{n}.{EXT}"));
    }
    // The file gets its name only when it is whole.
    let part = path.with_extension("part");
    let written = write_private(&part, &bytes).and_then(|()| {
        if fs::read(&part)? != bytes {
            bail!("the backup could not be read back");
        }
        Ok(fs::rename(&part, &path)?)
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&part);
        return Err(e.context(format!("cannot write {}", path.display())));
    }
    Ok(Entry {
        path,
        size: bytes.len() as u64,
        manifest,
    })
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(path)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    Ok(())
}

fn unpack(name: &str, archive: &mut zip::ZipArchive<impl Read + std::io::Seek>) -> Result<Vec<u8>> {
    let file = archive
        .by_name(name)
        .context("the backup file is damaged")?;
    let mut data = Vec::new();
    // Base64 in the sealed form takes a third more.
    file.take(LIMIT * 2).read_to_end(&mut data)?;
    Ok(data)
}

fn outer(path: &Path) -> Result<zip::ZipArchive<fs::File>> {
    let file = fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    zip::ZipArchive::new(file).context("this is not a xTemir backup")
}

pub fn inspect(path: &Path) -> Result<Entry> {
    let size = fs::metadata(path)
        .with_context(|| format!("cannot read {}", path.display()))?
        .len();
    let text = unpack(MANIFEST, &mut outer(path)?).context("this is not a xTemir backup")?;
    let manifest: Manifest =
        serde_json::from_slice(&text).context("this is not a xTemir backup")?;
    if manifest.xtemir_backup != 1 {
        bail!("this backup is from a newer xTemir");
    }
    Ok(Entry {
        path: path.to_path_buf(),
        size,
        manifest,
    })
}

/// The backups in `folder`, the newest first.
pub fn list(folder: &Path) -> Vec<Entry> {
    let mut out: Vec<Entry> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXT))
        .filter_map(|p| inspect(&p).ok())
        .collect();
    out.sort_by(|a, b| (&b.manifest.time, &b.path).cmp(&(&a.manifest.time, &a.path)));
    out
}

/// Deletes the oldest automatic backups over `keep`. Those made by hand or
/// before a restore stay.
pub fn prune(folder: &Path, keep: u32) {
    let autos = list(folder)
        .into_iter()
        .filter(|e| e.manifest.kind == Kind::Auto);
    for old in autos.skip(keep.max(1) as usize) {
        let _ = fs::remove_file(old.path);
    }
}

/// An opened backup.
pub struct Content {
    pub manifest: Manifest,
    files: BTreeMap<String, Zeroizing<Vec<u8>>>,
}

pub fn open(path: &Path, password: &str) -> Result<Content> {
    let manifest = inspect(path)?.manifest;
    let mut archive = outer(path)?;
    let inner = Zeroizing::new(if manifest.encrypted {
        let envelope: Envelope = serde_json::from_slice(&unpack(SEALED, &mut archive)?)
            .context("the backup file is damaged")?;
        Vault::open(&envelope, password)
            .map_err(|_| anyhow::anyhow!("wrong password, or the file is damaged"))?
            .1
    } else {
        unpack(PLAIN, &mut archive)?
    });
    let mut archive =
        zip::ZipArchive::new(Cursor::new(&inner[..])).context("the backup file is damaged")?;
    let names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            let file = archive.by_index(i).ok()?;
            file.name().ok().map(|n| n.into_owned())
        })
        .collect();
    let mut files = BTreeMap::new();
    let mut total = 0;
    for name in names {
        let data = Zeroizing::new(unpack(&name, &mut archive)?);
        total += data.len() as u64;
        if total > LIMIT * 2 {
            bail!("the file is too large");
        }
        files.insert(name, data);
    }
    Ok(Content { manifest, files })
}

/// What a restore did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub sessions: usize,
    pub files: usize,
    /// Where the replaced files are now.
    pub aside: Option<PathBuf>,
    /// The database in the backup was not used: another one is in use.
    pub database_kept: bool,
}

/// Writes restored files below `dir`; replaced ones go to the aside folder.
struct Writer<'a> {
    dir: &'a Path,
    aside: PathBuf,
    replace: bool,
    done: Restored,
}

impl Writer<'_> {
    fn set_aside(&mut self, rel: &Path) -> Result<()> {
        let from = self.dir.join(rel);
        let to = self.aside.join(rel);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        // A rename also works on a program that is running (a plugin).
        fs::rename(&from, &to).with_context(|| format!("cannot move {} away", from.display()))?;
        self.done.aside = Some(self.aside.clone());
        Ok(())
    }

    fn write(&mut self, rel: &Path, data: &[u8]) -> Result<()> {
        let to = self.dir.join(rel);
        if to.exists() {
            if !self.replace || fs::read(&to).is_ok_and(|now| now == data) {
                return Ok(());
            }
            self.set_aside(rel)?;
        }
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        write_private(&to, data).with_context(|| format!("cannot write {}", to.display()))?;
        #[cfg(unix)]
        if rel.starts_with("plugins") {
            // The program of a plugin must be able to start.
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&to, fs::Permissions::from_mode(0o700));
        }
        self.done.files += 1;
        Ok(())
    }
}

/// A name from the archive as a path that stays inside the folder.
fn safe(rel: &str) -> Option<PathBuf> {
    let path = Path::new(rel);
    (!rel.is_empty()
        && !rel.contains(['\\', ':'])
        && path.components().all(|c| matches!(c, Component::Normal(_))))
    .then(|| path.to_path_buf())
}

fn free_name(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let mut rel = PathBuf::from(name);
    let mut n = 1;
    while dir.join(&rel).exists() && fs::read(dir.join(&rel)).is_ok_and(|now| now != data) {
        n += 1;
        rel = PathBuf::from(format!("{n}-{name}"));
    }
    rel
}

impl Content {
    fn json<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        self.files
            .get(name)
            .map(|d| serde_json::from_slice(d).context("the backup file is damaged"))
            .transpose()
    }

    /// The only file below `prefix`: its name and data.
    fn single(&self, prefix: &str) -> Option<(String, &[u8])> {
        self.files.iter().find_map(|(name, data)| {
            let rest = name.strip_prefix(prefix)?;
            safe(rest).filter(|p| p.components().count() == 1)?;
            Some((rest.to_string(), &data[..]))
        })
    }

    /// Puts the chosen parts into the configuration folder `dir`, `store` and
    /// `settings`. With `replace` they become what the backup holds; otherwise
    /// only what is missing is added. `store` and `settings` change only when
    /// everything worked.
    pub fn restore(
        &self,
        parts: Parts,
        replace: bool,
        dir: &Path,
        store: &mut Store,
        settings: &mut Settings,
    ) -> Result<Restored> {
        let parts = parts.and(self.manifest.parts);
        if !parts.any() {
            bail!("Choose what to restore.");
        }
        let mut aside = dir.join(format!("xtemir-backup-{}", crate::relocate::now()));
        let mut n = 1;
        while aside.exists() {
            n += 1;
            aside = dir.join(format!("xtemir-backup-{}-{n}", crate::relocate::now()));
        }
        let old_store: Option<Store> = self.json("sessions.json")?;
        let old_settings: Option<Settings> = self.json("settings.json")?;
        let servers: Option<Servers> = self.json("servers.json")?;
        let (mut st, mut se) = (store.clone(), settings.clone());
        let mut w = Writer {
            dir,
            aside,
            replace,
            done: Restored::default(),
        };

        // Files first: they are what can fail.
        let protocols = |dir: &Path| -> BTreeSet<String> {
            let (found, _) = crate::plugin::load(&dir.join("plugins"));
            found.into_iter().map(|p| p.manifest.protocol).collect()
        };
        let had = protocols(dir);
        let mut wanted = BTreeSet::new();
        for (name, data) in &self.files {
            let Some(rel) = name.strip_prefix("files/").and_then(safe) else {
                continue;
            };
            let top = rel.iter().next().unwrap_or_default().to_string_lossy();
            let nested = rel.components().count() > 1;
            let chosen = match (&*top, nested) {
                ("plugins", true) => parts.plugins,
                ("logs", true) => parts.logs,
                (d, true) => parts.themes && THEME_DIRS.contains(&d),
                (f, false) if THEME_FILES.contains(&f) => parts.themes,
                (f, false) => parts.logs && LOG_FILES.contains(&f),
            };
            if chosen {
                w.write(&rel, data)?;
                wanted.insert(rel);
            }
        }
        if replace {
            // What the backup does not have is moved away, not deleted.
            let mut dirs = Vec::new();
            if parts.plugins {
                dirs.push("plugins");
            }
            if parts.themes {
                dirs.extend(THEME_DIRS);
            }
            for top in dirs {
                for rel in tree_files(&dir.join(top)) {
                    let rel = Path::new(top).join(rel);
                    if !wanted.contains(&rel) {
                        w.set_aside(&rel)?;
                    }
                }
            }
        }

        if parts.passwords
            && let Some((name, data)) = self.single("keepass/")
        {
            let current = PathBuf::from(se.keepass_database.trim());
            if !replace && current.is_file() {
                w.done.database_kept = fs::read(&current).is_ok_and(|now| now != data);
            } else {
                // A database outside the configuration folder is never touched.
                let rel = match current.strip_prefix(dir) {
                    Ok(rel) if replace && !rel.as_os_str().is_empty() => rel.to_path_buf(),
                    _ if replace => PathBuf::from(&name),
                    _ => free_name(dir, &name, data),
                };
                w.write(&rel, data)?;
                se.keepass_database = dir.join(&rel).display().to_string();
                se.keepass_key_file.clear();
                if let Some((name, data)) = self.single("keepass-key/") {
                    let rel =
                        Path::new("keepass").join(free_name(&dir.join("keepass"), &name, data));
                    w.write(&rel, data)?;
                    se.keepass_key_file = dir.join(&rel).display().to_string();
                }
                st.keepass_password = old_store
                    .as_ref()
                    .map(|s| s.keepass_password.clone())
                    .unwrap_or_default();
            }
        }

        if parts.settings
            && let Some(old) = &old_settings
        {
            if replace {
                se = Settings {
                    proxies: std::mem::take(&mut se.proxies),
                    gateways: std::mem::take(&mut se.gateways),
                    keepass_database: std::mem::take(&mut se.keepass_database),
                    keepass_key_file: std::mem::take(&mut se.keepass_key_file),
                    // Where the backups are belongs to this computer.
                    backup: se.backup.clone(),
                    master_offered: true,
                    ..old.clone()
                };
            } else {
                for snippet in &old.snippets {
                    if !se
                        .snippets
                        .iter()
                        .any(|s| s.name == snippet.name && s.scope == snippet.scope)
                    {
                        se.snippets.push(snippet.clone());
                    }
                }
            }
        }
        if parts.plugins
            && !(replace && parts.settings)
            && let Some(old) = &old_settings
        {
            // A plugin that came back is on, if it was on.
            for p in protocols(dir).difference(&had) {
                if old.plugins_enabled.contains(p) && !se.plugins_enabled.contains(p) {
                    se.plugins_enabled.push(p.clone());
                }
            }
        }

        // Sessions, groups, proxies and gateways go through the checks of Import.
        let mut theirs = Settings::default();
        if parts.servers
            && let Some(servers) = servers
        {
            theirs.proxies = servers.proxies;
            theirs.gateways = servers.gateways;
            if replace {
                se.proxies.clear();
                se.gateways.clear();
            }
        }
        let mut old = match old_store {
            Some(old) if parts.sessions => old,
            _ => Store::default(),
        };
        if parts.sessions {
            if replace {
                st.sessions.clear();
                st.folders.clear();
                st.icons.clear();
                st.group_styles.clear();
                // Import takes equal sessions for one; here both come back.
                for mut s in std::mem::take(&mut old.sessions) {
                    s.proxy_command.clear();
                    if s.check().is_ok() {
                        st.sessions.push(s);
                    }
                }
                w.done.sessions = st.sessions.len();
            }
            for (folder, style) in &old.group_styles {
                st.group_styles
                    .entry(folder.clone())
                    .or_insert_with(|| style.clone());
            }
        }
        let merged = crate::backup::merge(
            &mut st,
            &mut se,
            crate::backup::Backup {
                settings: theirs,
                store: old,
                config: true,
                keepass: None,
                key_file: None,
            },
            false,
        );
        w.done.sessions += merged.sessions;

        if parts.keys
            && let Some(list) = self.json::<Vec<KeyFile>>("keys.json")?
        {
            for key in list {
                // The key is where the sessions look for it: nothing to do.
                let used = st.sessions.iter().any(|s| s.identity_file == key.path);
                if !used || Path::new(&key.path).is_file() {
                    continue;
                }
                let Some(data) = self.files.get(&key.entry) else {
                    continue;
                };
                let name = file_name(&key.path, "key");
                if safe(&name).is_none() {
                    continue;
                }
                let rel = Path::new("keys").join(free_name(&dir.join("keys"), &name, data));
                w.write(&rel, data)?;
                if let Some(public) = self.files.get(&format!("{}.pub", key.entry)) {
                    let public_rel = PathBuf::from(format!("{}.pub", rel.display()));
                    w.write(&public_rel, public)?;
                }
                let new = dir.join(&rel).display().to_string();
                for s in &mut st.sessions {
                    if s.identity_file == key.path {
                        s.identity_file = new.clone();
                    }
                }
            }
        }
        *store = st;
        *settings = se;
        Ok(w.done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Session;
    use crate::settings::{Proxy, Snippet};

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtemir-snap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, TIME).unwrap()
    }

    fn session(name: &str) -> Session {
        Session {
            name: name.into(),
            host: "10.0.0.5".into(),
            user: "root".into(),
            ..Default::default()
        }
    }

    fn all() -> Parts {
        Parts {
            keys: true,
            logs: true,
            ..Parts::default()
        }
    }

    /// A profile with something in every part.
    fn profile(root: &Path) -> Source {
        let dir = root.join("config");
        for (rel, text) in [
            ("plugins/x/plugin.toml", "P"),
            ("plugins/x/x.exe", "EXE"),
            ("themes/t.toml", "T"),
            ("tabs_theme.toml", "TT"),
            ("logs/a.log", "L"),
            ("audit.log", "A"),
            ("passwords.kdbx", "DB"),
            ("resume.docx", "mine"),
        ] {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::write(root.join("id_rsa"), "KEY").unwrap();
        fs::write(root.join("db.keyx"), "KEYX").unwrap();
        let mut web = session("web");
        web.identity_file = root.join("id_rsa").display().to_string();
        Source {
            store: Store {
                sessions: vec![web, session("db")],
                folders: vec!["Office".into()],
                keepass_password: "db-secret".into(),
                backup_password: "own-secret".into(),
                ..Default::default()
            },
            settings: Settings {
                scheme: "Nord".into(),
                keepass_database: dir.join("passwords.kdbx").display().to_string(),
                keepass_key_file: root.join("db.keyx").display().to_string(),
                proxies: vec![Proxy {
                    name: "corp".into(),
                    host: "proxy.example".into(),
                    ..Default::default()
                }],
                snippets: vec![Snippet {
                    name: "disk".into(),
                    text: "df -h".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            log_dir: dir.join("logs"),
            dir,
            parts: all(),
        }
    }

    fn password(text: &str) -> Lock {
        Lock::Password(Zeroizing::new(text.into()))
    }

    #[test]
    fn everything_comes_back_on_an_empty_computer() {
        let root = tmp("full");
        let src = profile(&root);
        let out = root.join("out");
        let entry = make(
            &src,
            Some(&password("long enough")),
            Kind::Manual,
            &out,
            at("2027-01-01 18:00:05"),
        )
        .unwrap();
        assert_eq!(entry.manifest.when(), "2027-01-01 18:00");
        assert_eq!((entry.manifest.hosts, entry.manifest.plugins), (2, 1));
        assert!(open(&entry.path, "wrong").is_err());
        // Nothing but the manifest can be read without the password.
        let raw = unpack(SEALED, &mut outer(&entry.path).unwrap()).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("10.0.0.5"));

        let content = open(&entry.path, "long enough").unwrap();
        let new = root.join("new");
        fs::remove_file(root.join("id_rsa")).unwrap();
        let (mut store, mut settings) = (Store::default(), Settings::default());
        let done = content
            .restore(all(), true, &new, &mut store, &mut settings)
            .unwrap();
        assert_eq!(done.sessions, 2);
        assert_eq!(done.aside, None);
        let text = |rel: &str| fs::read_to_string(new.join(rel)).unwrap();
        assert_eq!(text("plugins/x/x.exe"), "EXE");
        assert_eq!(text("themes/t.toml"), "T");
        assert_eq!(text("tabs_theme.toml"), "TT");
        assert_eq!(text("logs/a.log"), "L");
        assert_eq!(text("audit.log"), "A");
        assert_eq!(text("passwords.kdbx"), "DB");
        assert!(!new.join("resume.docx").exists());
        assert_eq!(settings.scheme, "Nord");
        assert_eq!(settings.proxies.len(), 1);
        assert_eq!(settings.snippets.len(), 1);
        assert_eq!(
            Path::new(&settings.keepass_database),
            new.join("passwords.kdbx")
        );
        assert_eq!(
            fs::read_to_string(&settings.keepass_key_file).unwrap(),
            "KEYX"
        );
        assert_eq!(store.folders, ["Office"]);
        assert_eq!(store.keepass_password, "db-secret");
        assert_eq!(store.backup_password, "");
        // The key was gone: it is in the configuration folder now.
        let key = Path::new(&store.sessions[0].identity_file);
        assert!(key.starts_with(&new));
        assert_eq!(fs::read_to_string(key).unwrap(), "KEY");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn without_a_password_no_secrets_are_written() {
        let root = tmp("plain");
        let src = profile(&root);
        let entry = make(&src, None, Kind::Auto, &root.join("out"), now()).unwrap();
        assert!(!entry.manifest.encrypted && !entry.manifest.parts.keys);
        let content = open(&entry.path, "").unwrap();
        assert!(!content.files.keys().any(|n| n.starts_with("key")));
        assert!(content.single("keepass-key/").is_none());
        let all: Vec<u8> = content.files.values().flat_map(|d| d.to_vec()).collect();
        let all = String::from_utf8_lossy(&all);
        assert!(!all.contains("db-secret") && !all.contains("own-secret"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_backup_with_the_master_key_opens_with_the_master_password() {
        let root = tmp("vault");
        let src = profile(&root);
        let lock = Lock::Vault(Vault::create("master pass").unwrap());
        let entry = make(&src, Some(&lock), Kind::Auto, &root.join("out"), now()).unwrap();
        assert!(open(&entry.path, "other pass").is_err());
        assert!(open(&entry.path, "master pass").is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adding_keeps_what_is_there() {
        let root = tmp("add");
        let src = profile(&root);
        let entry = make(&src, None, Kind::Manual, &root.join("out"), now()).unwrap();
        let content = open(&entry.path, "").unwrap();
        fs::write(src.dir.join("plugins/x/plugin.toml"), "newer").unwrap();
        fs::remove_file(src.dir.join("themes/t.toml")).unwrap();
        fs::write(src.dir.join("passwords.kdbx"), "newer db").unwrap();
        let mut store = Store {
            sessions: vec![src.store.sessions[0].clone(), session("own")],
            ..Default::default()
        };
        let mut settings = Settings {
            scheme: "Mine".into(),
            keepass_database: src.settings.keepass_database.clone(),
            ..Default::default()
        };
        let done = content
            .restore(all(), false, &src.dir, &mut store, &mut settings)
            .unwrap();
        assert_eq!((done.sessions, done.aside), (1, None));
        assert!(done.database_kept);
        let names: Vec<_> = store.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["web", "own", "db"]);
        assert_eq!(settings.scheme, "Mine");
        assert_eq!(settings.proxies.len(), 1);
        let text = |rel: &str| fs::read_to_string(src.dir.join(rel)).unwrap();
        assert_eq!(text("plugins/x/plugin.toml"), "newer");
        assert_eq!(text("themes/t.toml"), "T");
        assert_eq!(text("passwords.kdbx"), "newer db");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replacing_moves_the_old_files_aside() {
        let root = tmp("replace");
        let src = profile(&root);
        let entry = make(&src, None, Kind::Manual, &root.join("out"), now()).unwrap();
        let content = open(&entry.path, "").unwrap();
        fs::write(src.dir.join("plugins/x/plugin.toml"), "newer").unwrap();
        fs::create_dir_all(src.dir.join("plugins/extra")).unwrap();
        fs::write(src.dir.join("plugins/extra/plugin.toml"), "E").unwrap();
        fs::write(src.dir.join("themes/mine.toml"), "M").unwrap();
        let mut store = Store {
            sessions: vec![session("own")],
            keepass_password: "stays".into(),
            ..Default::default()
        };
        let mut settings = Settings {
            scheme: "Mine".into(),
            backup: BackupSettings {
                folder: "/my/backups".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        // Themes and passwords are not chosen: they stay as they are.
        let parts = Parts {
            themes: false,
            passwords: false,
            ..all()
        };
        let done = content
            .restore(parts, true, &src.dir, &mut store, &mut settings)
            .unwrap();
        let names: Vec<_> = store.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["web", "db"]);
        assert_eq!(store.keepass_password, "stays");
        assert_eq!(settings.scheme, "Nord");
        assert_eq!(settings.backup.folder, "/my/backups");
        assert_eq!(settings.keepass_database, "");
        let text = |path: PathBuf| fs::read_to_string(path).unwrap();
        assert_eq!(text(src.dir.join("plugins/x/plugin.toml")), "P");
        assert!(!src.dir.join("plugins/extra/plugin.toml").exists());
        assert!(src.dir.join("themes/mine.toml").exists());
        assert!(src.dir.join("resume.docx").exists());
        let aside = done.aside.unwrap();
        assert_eq!(text(aside.join("plugins/x/plugin.toml")), "newer");
        assert_eq!(text(aside.join("plugins/extra/plugin.toml")), "E");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_database_elsewhere_is_not_overwritten() {
        let root = tmp("db");
        let src = profile(&root);
        let entry = make(&src, None, Kind::Manual, &root.join("out"), now()).unwrap();
        let shared = root.join("shared.kdbx");
        fs::write(&shared, "shared").unwrap();
        let mut settings = Settings {
            keepass_database: shared.display().to_string(),
            ..Default::default()
        };
        let new = root.join("new");
        open(&entry.path, "")
            .unwrap()
            .restore(all(), true, &new, &mut Store::default(), &mut settings)
            .unwrap();
        assert_eq!(fs::read_to_string(&shared).unwrap(), "shared");
        assert_eq!(
            Path::new(&settings.keepass_database),
            new.join("passwords.kdbx")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn names_in_a_backup_stay_inside_the_folder() {
        for bad in [
            "../x",
            "/etc/x",
            "a/../../x",
            "C:\\x",
            "a\\..\\x",
            "C:x",
            "",
        ] {
            assert!(safe(bad).is_none(), "{bad}");
        }
        assert!(safe("plugins/x/y.exe").is_some());
        assert_eq!(file_name("C:\\Users\\a\\id_rsa", "key"), "id_rsa");
        assert_eq!(file_name("/home/a/..", "key"), "key");
    }

    #[test]
    fn only_old_automatic_copies_are_pruned() {
        let root = tmp("prune");
        let mut src = profile(&root);
        src.parts = Parts {
            passwords: false,
            ..Parts::default()
        };
        let out = root.join("out");
        for (day, kind) in [
            (1, Kind::Manual),
            (2, Kind::Auto),
            (3, Kind::BeforeRestore),
            (4, Kind::Auto),
            (5, Kind::Auto),
        ] {
            make(
                &src,
                None,
                kind,
                &out,
                at(&format!("2027-01-0{day} 18:00:00")),
            )
            .unwrap();
        }
        fs::write(out.join("holiday.jpg"), "mine").unwrap();
        fs::write(out.join("other.xtbackup"), "not a backup").unwrap();
        prune(&out, 2);
        let days: Vec<_> = list(&out)
            .iter()
            .map(|e| e.manifest.time[8..10].to_string())
            .collect();
        assert_eq!(days, ["05", "04", "03", "01"]);
        assert!(out.join("holiday.jpg").exists() && out.join("other.xtbackup").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_schedule() {
        let daily = |last: &str, now: &str| due(Every::Daily, "18:00", last, at(now));
        assert!(daily("", "2027-01-01 09:00:00"));
        assert!(!daily("2027-01-01 18:00:03", "2027-01-02 17:59:00"));
        assert!(daily("2027-01-01 18:00:03", "2027-01-02 18:00:00"));
        // Closed at 18:00: made at the next start.
        assert!(daily("2027-01-01 18:00:03", "2027-01-03 09:00:00"));
        assert!(!daily("2027-01-03 09:00:00", "2027-01-03 10:00:00"));
        assert!(daily("2027-01-03 09:00:00", "2027-01-03 18:00:00"));
        // The clock was wrong once.
        assert!(daily("2030-01-01 00:00:00", "2027-01-03 10:00:00"));
        let weekly = |last: &str, now: &str| due(Every::Weekly, "18:00", last, at(now));
        assert!(!weekly("2027-01-01 18:00:03", "2027-01-08 17:59:00"));
        assert!(weekly("2027-01-01 18:00:03", "2027-01-08 18:00:00"));
        assert!(!due(
            Every::Start,
            "18:00",
            "2027-01-01 18:00:03",
            at("2027-02-01 18:00:00")
        ));
        assert!(parse_at("25:00").is_none() && parse_at("07:30").is_some());
    }
}
